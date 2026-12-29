//! Local voice pipeline helpers for Sailfish Assistant.
//!
//! * recording: `parec` → raw PCM → WAV (16 kHz mono s16le)
//! * speech recognition: `whisper-cli` (patched with `--audio-ctx`)
//! * speech synthesis: `piper`
//!
//! All heavy models are downloaded by the app's model manager; the helper
//! binaries are installed by the RPM.

pub mod piper;
pub mod recorder;
pub mod stt;
pub mod wav;

pub use piper::PiperTts;
pub use recorder::Recorder;
pub use stt::WhisperStt;
