//! Push-to-talk recording through PulseAudio `parec`.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

const PAREC: &str = "/usr/bin/parec";
const TARGET_RATE: u32 = 16_000;
const CHANNELS: u16 = 1;
const BITS: u16 = 16;
const MIN_BYTES: u64 = (TARGET_RATE as u64) * 2 / 10;

#[derive(Default)]
pub struct Recorder {
    child: Option<Child>,
    raw: PathBuf,
}

impl Recorder {
    pub fn is_recording(&self) -> bool {
        self.child.is_some()
    }

    pub fn start(&mut self, raw: impl Into<PathBuf>) -> Result<(), String> {
        if self.is_recording() {
            return Ok(());
        }
        if !Path::new(PAREC).exists() {
            return Err(format!("{PAREC} not found"));
        }
        let raw = raw.into();
        if let Some(dir) = raw.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let _ = std::fs::remove_file(&raw);
        let file = std::fs::File::create(&raw).map_err(|e| format!("{}: {e}", raw.display()))?;
        let child = Command::new(PAREC)
            .args([
                "--format=s16le",
                "--rate=16000",
                "--channels=1",
                "--latency-msec=50",
            ])
            .stdout(Stdio::from(file))
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("{PAREC}: {e}"))?;
        log::info!("rec: started ({TARGET_RATE} Hz) → {}", raw.display());
        self.raw = raw;
        self.child = Some(child);
        Ok(())
    }

    pub fn stop(&mut self, out: impl AsRef<Path>) -> Result<PathBuf, String> {
        if self.child.is_none() {
            return Err("not recording".to_string());
        }
        self.kill();
        let out = out.as_ref().to_path_buf();
        let pcm = std::fs::read(&self.raw).map_err(|e| format!("{}: {e}", self.raw.display()))?;
        let _ = std::fs::remove_file(&self.raw);
        if (pcm.len() as u64) < MIN_BYTES {
            return Err("Recording is too short. Hold the microphone and speak.".to_string());
        }
        if let Some(dir) = out.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let mut file =
            std::fs::File::create(&out).map_err(|e| format!("{}: {e}", out.display()))?;
        file.write_all(&wav_header(pcm.len() as u32))
            .and_then(|()| file.write_all(&pcm))
            .map_err(|e| e.to_string())?;
        let secs = pcm.len() as f32 / (TARGET_RATE as f32 * 2.0);
        log::info!("rec: stopped, {secs:.2} s → {}", out.display());
        Ok(out)
    }

    pub fn cancel(&mut self) {
        if self.child.is_some() {
            self.kill();
            let _ = std::fs::remove_file(&self.raw);
            log::info!("rec: cancelled");
        }
    }

    fn kill(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        self.cancel();
    }
}

/// RIFF header for raw PCM 16 kHz mono s16le.
pub fn wav_header(data_len: u32) -> Vec<u8> {
    let byte_rate = TARGET_RATE * CHANNELS as u32 * (BITS as u32 / 8);
    let block_align = CHANNELS * (BITS / 8);
    let mut h = Vec::with_capacity(44);
    h.extend_from_slice(b"RIFF");
    h.extend_from_slice(&(36 + data_len).to_le_bytes());
    h.extend_from_slice(b"WAVEfmt ");
    h.extend_from_slice(&16u32.to_le_bytes());
    h.extend_from_slice(&1u16.to_le_bytes());
    h.extend_from_slice(&CHANNELS.to_le_bytes());
    h.extend_from_slice(&TARGET_RATE.to_le_bytes());
    h.extend_from_slice(&byte_rate.to_le_bytes());
    h.extend_from_slice(&block_align.to_le_bytes());
    h.extend_from_slice(&BITS.to_le_bytes());
    h.extend_from_slice(b"data");
    h.extend_from_slice(&data_len.to_le_bytes());
    h
}
