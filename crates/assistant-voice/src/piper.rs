//! Text-to-speech through the `piper` helper.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use thiserror::Error;

#[derive(Debug, Error)]
pub enum TtsError {
    #[error("piper not found at {0}")]
    NotFound(PathBuf),
    #[error("piper failed: {0}")]
    Run(String),
}

pub struct PiperTts {
    home: PathBuf,
    model: PathBuf,
    config: PathBuf,
}

impl PiperTts {
    pub fn new(
        home: impl Into<PathBuf>,
        model: impl Into<PathBuf>,
        config: impl Into<PathBuf>,
    ) -> Self {
        Self {
            home: home.into(),
            model: model.into(),
            config: config.into(),
        }
    }

    fn run_once(&self, text: &str, out_path: &Path) -> Result<(), TtsError> {
        let bin = self.home.join("piper");
        if !bin.exists() {
            return Err(TtsError::NotFound(bin));
        }
        let mut cmd = Command::new(&bin);
        cmd.current_dir(&self.home);
        cmd.env("LD_LIBRARY_PATH", &self.home);
        let espeak_data = self.home.join("espeak-ng-data");
        if espeak_data.is_dir() {
            cmd.env("ESPEAK_DATA_PATH", &self.home);
            cmd.arg("--espeak_data").arg(&espeak_data);
        }
        cmd.arg("-m")
            .arg(&self.model)
            .arg("-c")
            .arg(&self.config)
            .arg("-f")
            .arg(out_path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = cmd
            .spawn()
            .map_err(|e| TtsError::Run(format!("{}: {e}", bin.display())))?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(text.as_bytes())
                .map_err(|e| TtsError::Run(e.to_string()))?;
        }
        let output = child
            .wait_with_output()
            .map_err(|e| TtsError::Run(e.to_string()))?;
        if !output.status.success() {
            let err = String::from_utf8_lossy(&output.stderr).trim().to_string();
            return Err(TtsError::Run(if err.is_empty() {
                format!("piper exited with {}", output.status)
            } else {
                err
            }));
        }
        if !out_path.exists() {
            return Err(TtsError::Run("piper wrote no audio".to_string()));
        }
        Ok(())
    }

    pub fn synthesize(&self, text: &str, out_path: &Path) -> Result<PathBuf, TtsError> {
        let mut first_error = None;
        for attempt in 0..2 {
            if attempt > 0 {
                std::thread::sleep(Duration::from_millis(250));
            }
            let _ = std::fs::remove_file(out_path);
            match self.run_once(text, out_path) {
                Ok(()) => return Ok(out_path.to_path_buf()),
                Err(error) => {
                    let message = error.to_string();
                    if attempt == 0
                        && (message.contains("error while loading shared libraries")
                            || message.contains("cannot open shared object file"))
                    {
                        first_error = Some(error);
                        continue;
                    }
                    return Err(error);
                }
            }
        }
        Err(first_error.unwrap_or_else(|| TtsError::Run("piper failed".to_string())))
    }
}
