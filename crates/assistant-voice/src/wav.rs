//! Small WAV helpers for whisper.cpp.

use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WavInfo {
    pub sample_rate: u32,
    pub channels: u16,
    pub samples: u32,
}

pub fn info(path: impl AsRef<Path>) -> std::io::Result<WavInfo> {
    let mut f = File::open(path)?;
    let mut header = [0u8; 12];
    f.read_exact(&mut header)?;
    if &header[0..4] != b"RIFF" || &header[8..12] != b"WAVE" {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "not a RIFF/WAVE file",
        ));
    }
    let mut sample_rate = 0u32;
    let mut channels = 0u16;
    let mut bits = 0u16;
    let mut data_len: Option<u32> = None;
    loop {
        let mut chunk = [0u8; 8];
        if f.read_exact(&mut chunk).is_err() {
            break;
        }
        let id = [chunk[0], chunk[1], chunk[2], chunk[3]];
        let size = u32::from_le_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]);
        match &id {
            b"fmt " => {
                let mut fmt = vec![0u8; size as usize];
                f.read_exact(&mut fmt)?;
                if fmt.len() >= 16 {
                    channels = u16::from_le_bytes([fmt[2], fmt[3]]);
                    sample_rate = u32::from_le_bytes([fmt[4], fmt[5], fmt[6], fmt[7]]);
                    bits = u16::from_le_bytes([fmt[14], fmt[15]]);
                }
                if size % 2 == 1 {
                    let _ = f.seek(SeekFrom::Current(1));
                }
            }
            b"data" => {
                data_len = Some(size);
                break;
            }
            _ => {
                let skip = size as i64 + (size % 2) as i64;
                if f.seek(SeekFrom::Current(skip)).is_err() {
                    break;
                }
            }
        }
    }
    let data_len = data_len.unwrap_or(0) as u64;
    let bytes_per_frame = (channels.max(1) as u64) * (bits.max(8) as u64 / 8);
    let samples = (data_len / bytes_per_frame.max(1)) as u32;
    Ok(WavInfo {
        sample_rate,
        channels,
        samples,
    })
}

pub fn audio_ctx(samples: u32) -> u32 {
    (samples / 320 + 32).clamp(272, 1500)
}

pub fn audio_ctx_for(path: impl AsRef<Path>) -> std::io::Result<u32> {
    Ok(audio_ctx(info(path)?.samples))
}

/// Append silence to a WAV copy, updating the RIFF/data lengths.
pub fn pad_to_min_duration(
    src: impl AsRef<Path>,
    dst: impl AsRef<Path>,
    min_seconds: f64,
) -> std::io::Result<bool> {
    let bytes = fs::read(src)?;
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "not a RIFF/WAVE file",
        ));
    }
    let mut sample_rate = 0u32;
    let mut channels = 0u16;
    let mut bits = 0u16;
    let mut data_pos = None;
    let mut data_len = 0usize;
    let mut pos = 12usize;
    while pos + 8 <= bytes.len() {
        let id = &bytes[pos..pos + 4];
        let size = u32::from_le_bytes([
            bytes[pos + 4],
            bytes[pos + 5],
            bytes[pos + 6],
            bytes[pos + 7],
        ]) as usize;
        let body = pos + 8;
        match id {
            b"fmt " => {
                if size >= 16 && body + 16 <= bytes.len() {
                    channels = u16::from_le_bytes([bytes[body + 2], bytes[body + 3]]);
                    sample_rate = u32::from_le_bytes([
                        bytes[body + 4],
                        bytes[body + 5],
                        bytes[body + 6],
                        bytes[body + 7],
                    ]);
                    bits = u16::from_le_bytes([bytes[body + 14], bytes[body + 15]]);
                }
            }
            b"data" => {
                let available = bytes.len().saturating_sub(body);
                data_pos = Some(pos);
                data_len = size.min(available);
                break;
            }
            _ => {}
        }
        pos = body + size + (size % 2);
    }
    let data_pos = data_pos.ok_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::InvalidData, "WAV has no data chunk")
    })?;
    if sample_rate == 0 || channels == 0 || bits == 0 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "WAV has no valid fmt chunk",
        ));
    }
    let bytes_per_frame = channels as usize * (bits as usize / 8).max(1);
    let want_samples = (min_seconds.max(0.0) * sample_rate as f64).ceil() as usize;
    let want_bytes = want_samples * bytes_per_frame;
    let data_body = data_pos + 8;
    if data_len >= want_bytes {
        return Ok(false);
    }
    let mut pad_bytes = want_bytes - data_len;
    if pad_bytes % 2 == 1 {
        pad_bytes += 1;
    }
    let new_data_len = data_len + pad_bytes;
    let insert_at = (data_body + data_len + (data_len % 2)).min(bytes.len());
    let mut out = Vec::with_capacity(bytes.len() + pad_bytes);
    out.extend_from_slice(&bytes[..insert_at]);
    out.extend(std::iter::repeat_n(0u8, pad_bytes));
    out.extend_from_slice(&bytes[insert_at..]);
    out[data_pos + 4..data_pos + 8].copy_from_slice(&(new_data_len as u32).to_le_bytes());
    let riff_len = (out.len() - 8) as u32;
    out[4..8].copy_from_slice(&riff_len.to_le_bytes());
    fs::write(dst, out)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wav_bytes(samples: u32) -> Vec<u8> {
        let data_len = samples * 2;
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
        bytes.extend_from_slice(b"WAVEfmt ");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&16_000u32.to_le_bytes());
        bytes.extend_from_slice(&32_000u32.to_le_bytes());
        bytes.extend_from_slice(&2u16.to_le_bytes());
        bytes.extend_from_slice(&16u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&data_len.to_le_bytes());
        bytes.extend(std::iter::repeat_n(0u8, data_len as usize));
        bytes
    }

    #[test]
    fn ctx_bounds_and_wav_parse() {
        assert_eq!(audio_ctx(24_000), 272);
        assert_eq!(audio_ctx(160_000), 532);
        assert_eq!(audio_ctx(480_000), 1500);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.wav");
        std::fs::write(&path, wav_bytes(8_000)).unwrap();
        let got = info(&path).unwrap();
        assert_eq!(got.sample_rate, 16_000);
        assert_eq!(got.channels, 1);
        assert_eq!(got.samples, 8_000);
    }

    #[test]
    fn pads_short_wavs() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("short.wav");
        let dst = dir.path().join("padded.wav");
        std::fs::write(&src, wav_bytes(8_000)).unwrap();
        assert!(pad_to_min_duration(&src, &dst, 1.2).unwrap());
        assert_eq!(info(&dst).unwrap().samples, 19_200);
    }
}
