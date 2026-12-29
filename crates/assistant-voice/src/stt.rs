//! Speech-to-text through the `whisper-cli` helper.

use std::path::{Path, PathBuf};
use std::process::Command;

use thiserror::Error;

use crate::wav;

#[derive(Debug, Error)]
pub enum SttError {
    #[error("whisper-cli not found at {0}")]
    NotFound(PathBuf),
    #[error("whisper-cli failed: {0}")]
    Run(String),
    #[error("no speech detected")]
    NoSpeech,
}

const DEFAULT_EN_PROMPT: &str = "English assistant commands: set a timer for 5 minutes, wake me up at 6 am, wake me up in 40 minutes, write a note to buy bread, read last note, list notes, search notes, what time is it, what date is it, what date will be tomorrow, what date was yesterday, in a week, in a month, what time will it be in 2 hours, cancel timer, timers.";

pub struct WhisperStt {
    bin: PathBuf,
    model: PathBuf,
    lang: String,
    threads: usize,
    prompt: Option<String>,
}

impl WhisperStt {
    pub fn new(bin: impl Into<PathBuf>, model: impl Into<PathBuf>) -> Self {
        let threads = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4)
            .clamp(1, 8);
        Self {
            bin: bin.into(),
            model: model.into(),
            lang: "auto".into(),
            threads,
            prompt: Some(DEFAULT_EN_PROMPT.to_string()),
        }
    }

    pub fn with_lang(mut self, lang: impl Into<String>) -> Self {
        self.lang = lang.into();
        self
    }

    pub fn with_threads(mut self, threads: usize) -> Self {
        self.threads = threads.max(1);
        self
    }

    pub fn with_prompt(mut self, prompt: impl Into<String>) -> Self {
        self.prompt = Some(prompt.into());
        self
    }

    fn run(&self, wav: &Path, ctx: u32) -> Result<String, SttError> {
        let mut cmd = Command::new(&self.bin);
        cmd.arg("-m")
            .arg(&self.model)
            .arg("-f")
            .arg(wav)
            .arg("-l")
            .arg(&self.lang)
            .arg("-t")
            .arg(self.threads.to_string())
            .arg("-nt");
        if ctx > 0 {
            cmd.arg("-c").arg(ctx.to_string());
        }
        if self.lang.starts_with("en") {
            if let Some(prompt) = &self.prompt {
                if !prompt.trim().is_empty() {
                    cmd.arg("--prompt").arg(prompt);
                }
            }
        }
        let out = cmd
            .output()
            .map_err(|e| SttError::Run(format!("{}: {e}", self.bin.display())))?;
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
            return Err(SttError::Run(if err.is_empty() {
                format!("whisper-cli exited with {}", out.status)
            } else {
                err
            }));
        }
        Ok(clean_stdout(&String::from_utf8_lossy(&out.stdout)))
    }

    pub fn transcribe(&self, wav: &Path) -> Result<String, SttError> {
        if !self.bin.exists() {
            return Err(SttError::NotFound(self.bin.clone()));
        }
        let ctx = wav::audio_ctx_for(wav).unwrap_or(0);
        let mut text = self.run(wav, ctx)?;
        if text.trim().is_empty() {
            let padded = std::env::temp_dir().join(format!(
                "sailfish-assistant-stt-{}-{}.wav",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_nanos())
                    .unwrap_or(0)
            ));
            if matches!(wav::pad_to_min_duration(wav, &padded, 1.2), Ok(true)) {
                let retry = self.run(&padded, ctx);
                let _ = std::fs::remove_file(&padded);
                text = retry?;
            }
        }
        if text.trim().is_empty() {
            text = self.run(wav, 0)?;
        }
        if is_no_speech(&text) {
            return Err(SttError::NoSpeech);
        }
        Ok(text)
    }
}

fn clean_stdout(raw: &str) -> String {
    let joined = raw
        .lines()
        .filter(|line| {
            let line = line.trim_start();
            !line.is_empty()
                && !line.starts_with("whisper_")
                && !line.starts_with("main:")
                && !line.starts_with("system_info:")
        })
        .map(str::trim)
        .collect::<Vec<_>>()
        .join(" ");
    strip_non_speech_markers(&joined)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn strip_non_speech_markers(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find(['[', '(']) {
        out.push_str(&rest[..start]);
        let open = rest[start..].chars().next().unwrap();
        let close = if open == '[' { ']' } else { ')' };
        let after = &rest[start + open.len_utf8()..];
        let Some(end) = after.find(close) else {
            out.push_str(&rest[start..]);
            return out;
        };
        let inner = &after[..end];
        if is_non_speech_marker(inner) {
            out.push(' ');
        } else {
            out.push(open);
            out.push_str(inner);
            out.push(close);
        }
        rest = &after[end + close.len_utf8()..];
    }
    out.push_str(rest);
    out
}

fn is_non_speech_marker(inner: &str) -> bool {
    let normalized: String = inner
        .chars()
        .filter(|ch| ch.is_alphanumeric())
        .map(|ch| ch.to_ascii_lowercase())
        .collect();
    normalized.contains("audio")
        || matches!(
            normalized.as_str(),
            "nospeech"
                | "silence"
                | "music"
                | "laughter"
                | "inaudible"
                | "applause"
                | "noise"
                | "noises"
                | "crosstalk"
                | "static"
                | "beep"
                | "beeping"
                | "clicking"
        )
}

pub fn is_no_speech(text: &str) -> bool {
    let t = text.trim();
    if t.is_empty() {
        return true;
    }
    const BARE: &[&str] = &[
        "no speech",
        "nospeech",
        "no audio",
        "[blank_audio]",
        "(blank_audio)",
    ];
    if BARE.iter().any(|b| t.eq_ignore_ascii_case(b)) {
        return true;
    }
    let mut outside = String::new();
    let mut depth = 0u32;
    let mut bracket = 0u32;
    for ch in t.chars() {
        match ch {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            '[' => bracket += 1,
            ']' => bracket = bracket.saturating_sub(1),
            _ if depth == 0 && bracket == 0 => outside.push(ch),
            _ => {}
        }
    }
    outside.trim().is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_empty_and_silence_markers() {
        assert!(is_no_speech(""));
        assert!(is_no_speech("[BLANK_AUDIO]"));
        assert!(is_no_speech("(music)"));
        assert!(!is_no_speech("поставь таймер на 5 секунд"));
    }

    #[test]
    fn cleans_whisper_diagnostics() {
        let raw = "whisper_init_from_file: loading\nmain: processing\n таймер на пять секунд\n";
        assert_eq!(clean_stdout(raw), "таймер на пять секунд");
    }

    #[test]
    fn strips_non_speech_markers_from_command_text() {
        assert_eq!(
            clean_stdout("write a note. [no audio] [BLANK_AUDIO]\n"),
            "write a note."
        );
        assert_eq!(clean_stdout("[BLANK_AUDIO]"), "");
        assert_eq!(clean_stdout("buy milk (2 bottles)"), "buy milk (2 bottles)");
    }
}
