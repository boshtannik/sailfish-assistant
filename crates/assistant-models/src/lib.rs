//! Curated catalog of downloadable on-device models.
//!
//! Models are never bundled in the RPM. The UI shows this list; tapping a
//! model downloads it with the system `curl` into the app's own data
//! directory. Files already present in the shared `harbour-opencode` model
//! directory are reused read-only, so the user does not download the same
//! model twice.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

const CURL: &str = "/usr/bin/curl";
const POLL: Duration = Duration::from_millis(200);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Assistant,
    Stt,
    Tts,
}

impl Kind {
    pub const ALL: [Kind; 3] = [Kind::Assistant, Kind::Stt, Kind::Tts];

    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Assistant => "assistant",
            Kind::Stt => "stt",
            Kind::Tts => "tts",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Kind::Assistant => "Assistant model",
            Kind::Stt => "Speech recognition",
            Kind::Tts => "Speech synthesis",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RemoteFile {
    pub name: &'static str,
    pub url: &'static str,
}

/// A file already present in another app's shared model directory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SharedCopy {
    /// Directory under `<shared_root>/`, e.g. `bartowski/Qwen2.5...-GGUF`.
    pub dir: &'static str,
    /// Name of the main file inside that directory, when it differs.
    pub filename: Option<&'static str>,
}

#[derive(Debug, Clone, Copy)]
pub struct ModelSpec {
    pub id: &'static str,
    pub kind: Kind,
    pub name: &'static str,
    pub description: &'static str,
    pub approx_size: &'static str,
    pub approx_bytes: u64,
    pub license: &'static str,
    pub recommended: bool,
    pub files: &'static [RemoteFile],
    pub shared: &'static [SharedCopy],
}

impl ModelSpec {
    pub fn main_file(&self) -> &'static RemoteFile {
        &self.files[0]
    }

    /// Where this model lives in our own model directory.
    pub fn own_dir(&self, models_root: &Path) -> PathBuf {
        models_root.join(self.id)
    }
}

#[derive(Debug, Clone)]
pub struct Location {
    pub dir: PathBuf,
    pub files: Vec<PathBuf>,
    /// `true` when downloaded by this app; `false` when reused from a shared
    /// directory owned by another app (read-only, never delete it).
    pub owned: bool,
}

impl Location {
    pub fn main_file(&self) -> &Path {
        &self.files[0]
    }
}

pub const DEFAULT_ASSISTANT_MODEL: &str = "qwen2.5-0.5b-instruct";
pub const DEFAULT_STT_MODEL: &str = "whisper-small";
pub const DEFAULT_TTS_MODEL: &str = "ru-piper-ruslan-medium";

const QWEN_0_5B: ModelSpec = ModelSpec {
    id: "qwen2.5-0.5b-instruct",
    kind: Kind::Assistant,
    name: "Qwen2.5 0.5B Instruct",
    description: "Fast and light. Good for short commands; simple timers and notes also work without a model.",
    approx_size: "398 MB",
    approx_bytes: 397_808_192,
    license: "Apache-2.0",
    recommended: false,
    files: &[RemoteFile {
        name: "Qwen2.5-0.5B-Instruct-Q4_K_M.gguf",
        url: "https://huggingface.co/bartowski/Qwen2.5-0.5B-Instruct-GGUF/resolve/41ba88dbac95fed2528c92514c131d73eb5a174b/Qwen2.5-0.5B-Instruct-Q4_K_M.gguf",
    }],
    shared: &[
        SharedCopy {
            dir: "bartowski/Qwen2.5-0.5B-Instruct-GGUF",
            filename: None,
        },
        SharedCopy {
            dir: "lmstudio-community/Qwen2.5-0.5B-Instruct-GGUF",
            filename: None,
        },
    ],
};

const QWEN_1_5B: ModelSpec = ModelSpec {
    id: "qwen2.5-1.5b-instruct",
    kind: Kind::Assistant,
    name: "Qwen2.5 1.5B Instruct",
    description: "Smarter conversation and better tool use. Recommended if you have about 1 GB free.",
    approx_size: "986 MB",
    approx_bytes: 986_048_736,
    license: "Apache-2.0",
    recommended: true,
    files: &[RemoteFile {
        name: "Qwen2.5-1.5B-Instruct.Q4_K_M.gguf",
        url: "https://huggingface.co/MaziyarPanahi/Qwen2.5-1.5B-Instruct-GGUF/resolve/f67db4478e8de736c5b4f05eac67a9a84f1376a3/Qwen2.5-1.5B-Instruct.Q4_K_M.gguf",
    }],
    shared: &[SharedCopy {
        dir: "MaziyarPanahi/Qwen2.5-1.5B-Instruct-GGUF",
        filename: None,
    }],
};

const WHISPER_SMALL: ModelSpec = ModelSpec {
    id: "whisper-small",
    kind: Kind::Stt,
    name: "Whisper Small (multilingual)",
    description: "Recommended speech recognition. Good Russian and English accuracy.",
    approx_size: "264 MB",
    approx_bytes: 264_464_624,
    license: "MIT",
    recommended: true,
    files: &[RemoteFile {
        name: "ggml-small.bin",
        url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-small.bin",
    }],
    shared: &[SharedCopy {
        dir: "multilang_whisper_futo_multilingual244",
        filename: Some("voice-input-multilingual-244.bin"),
    }],
};

const WHISPER_SMALL_Q5: ModelSpec = ModelSpec {
    id: "whisper-small-q5_1",
    kind: Kind::Stt,
    name: "Whisper Small Q5",
    description: "Compact quantized version of Small. Slightly faster download and less disk.",
    approx_size: "190 MB",
    approx_bytes: 190_085_487,
    license: "MIT",
    recommended: false,
    files: &[RemoteFile {
        name: "ggml-small-q5_1.bin",
        url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-small-q5_1.bin",
    }],
    shared: &[],
};

const WHISPER_TINY_Q5: ModelSpec = ModelSpec {
    id: "whisper-tiny-q5_1",
    kind: Kind::Stt,
    name: "Whisper Tiny Q5",
    description: "Fastest and smallest recognition model. Lower accuracy for long phrases.",
    approx_size: "32 MB",
    approx_bytes: 32_152_673,
    license: "MIT",
    recommended: false,
    files: &[RemoteFile {
        name: "ggml-tiny-q5_1.bin",
        url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-tiny-q5_1.bin",
    }],
    shared: &[],
};

const PIPER_RU_RUSLAN: ModelSpec = ModelSpec {
    id: "ru-piper-ruslan-medium",
    kind: Kind::Tts,
    name: "Russian voice · Ruslan",
    description: "Clear Russian male voice for spoken answers.",
    approx_size: "63 MB",
    approx_bytes: 63_201_294,
    license: "See Piper voice card (ru_RU-ruslan-medium)",
    recommended: true,
    files: &[
        RemoteFile {
            name: "ru_RU-ruslan-medium.onnx",
            url: "https://huggingface.co/rhasspy/piper-voices/resolve/a5400b9af996fd43eab8da0801c320629828f62a/ru/ru_RU/ruslan/medium/ru_RU-ruslan-medium.onnx",
        },
        RemoteFile {
            name: "ru_RU-ruslan-medium.onnx.json",
            url: "https://huggingface.co/rhasspy/piper-voices/resolve/a5400b9af996fd43eab8da0801c320629828f62a/ru/ru_RU/ruslan/medium/ru_RU-ruslan-medium.onnx.json",
        },
    ],
    shared: &[SharedCopy {
        dir: "ru_piper_ruslan_medium",
        filename: None,
    }],
};

const PIPER_RU_IRINA: ModelSpec = ModelSpec {
    id: "ru-piper-irina-medium",
    kind: Kind::Tts,
    name: "Russian voice · Irina",
    description: "Russian female voice for spoken answers.",
    approx_size: "63 MB",
    approx_bytes: 63_201_294,
    license: "See Piper voice card (ru_RU-irina-medium)",
    recommended: false,
    files: &[
        RemoteFile {
            name: "ru_RU-irina-medium.onnx",
            url: "https://huggingface.co/rhasspy/piper-voices/resolve/b9110752e0ab85cfcf6fc4606b9a08df4c5c1c25/ru/ru_RU/irina/medium/ru_RU-irina-medium.onnx",
        },
        RemoteFile {
            name: "ru_RU-irina-medium.onnx.json",
            url: "https://huggingface.co/rhasspy/piper-voices/resolve/b9110752e0ab85cfcf6fc4606b9a08df4c5c1c25/ru/ru_RU/irina/medium/ru_RU-irina-medium.onnx.json",
        },
    ],
    shared: &[],
};

const PIPER_EN_LESSAC: ModelSpec = ModelSpec {
    id: "en-piper-lessac-medium",
    kind: Kind::Tts,
    name: "English voice · Lessac",
    description: "English voice for spoken answers.",
    approx_size: "63 MB",
    approx_bytes: 63_201_294,
    license: "See Piper voice card (en_US-lessac-medium)",
    recommended: false,
    files: &[
        RemoteFile {
            name: "en_US-lessac-medium.onnx",
            url: "https://huggingface.co/rhasspy/piper-voices/resolve/b9110752e0ab85cfcf6fc4606b9a08df4c5c1c25/en/en_US/lessac/medium/en_US-lessac-medium.onnx",
        },
        RemoteFile {
            name: "en_US-lessac-medium.onnx.json",
            url: "https://huggingface.co/rhasspy/piper-voices/resolve/b9110752e0ab85cfcf6fc4606b9a08df4c5c1c25/en/en_US/lessac/medium/en_US-lessac-medium.onnx.json",
        },
    ],
    shared: &[],
};

pub const CATALOG: &[ModelSpec] = &[
    QWEN_0_5B,
    QWEN_1_5B,
    WHISPER_SMALL,
    WHISPER_SMALL_Q5,
    WHISPER_TINY_Q5,
    PIPER_RU_RUSLAN,
    PIPER_RU_IRINA,
    PIPER_EN_LESSAC,
];

pub fn by_id(id: &str) -> Option<&'static ModelSpec> {
    CATALOG.iter().find(|model| model.id == id)
}

pub fn by_kind(kind: Kind) -> impl Iterator<Item = &'static ModelSpec> {
    CATALOG.iter().filter(move |model| model.kind == kind)
}

/// Find a model in our own model directory or in the read-only shared one.
pub fn locate(spec: &ModelSpec, models_root: &Path, shared_root: &Path) -> Option<Location> {
    let own = spec.own_dir(models_root);
    let own_files: Vec<PathBuf> = spec.files.iter().map(|file| own.join(file.name)).collect();
    if own_files.iter().all(|path| path.is_file()) {
        return Some(Location {
            dir: own,
            files: own_files,
            owned: true,
        });
    }

    for shared in spec.shared {
        let dir = shared_root.join(shared.dir);
        let mut files = Vec::new();
        let mut complete = true;
        for (index, file) in spec.files.iter().enumerate() {
            let filename = if index == 0 {
                shared.filename.unwrap_or(file.name)
            } else {
                file.name
            };
            let path = dir.join(filename);
            if !path.is_file() {
                complete = false;
                break;
            }
            files.push(path);
        }
        if complete && !files.is_empty() {
            return Some(Location {
                dir,
                files,
                owned: false,
            });
        }
    }
    None
}

/// Delete a model downloaded by this app. Never touches shared read-only files.
pub fn delete_owned(spec: &ModelSpec, models_root: &Path) -> Result<(), String> {
    let dir = spec.own_dir(models_root);
    if !dir.exists() {
        return Ok(());
    }
    if dir.parent() != Some(models_root) {
        return Err("invalid model directory".to_string());
    }
    std::fs::remove_dir_all(&dir).map_err(|error| format!("{}: {error}", dir.display()))
}

/// Total bytes currently on disk for a model.
pub fn location_size(location: &Location) -> u64 {
    location
        .files
        .iter()
        .filter_map(|path| std::fs::metadata(path).ok())
        .map(|meta| meta.len())
        .sum()
}

/// Download all missing files of a model synchronously, reporting progress.
/// The call is intended to run on a background thread. `cancel` stops curl and
/// removes partial files.
pub fn download(
    spec: &ModelSpec,
    models_root: &Path,
    cancel: &AtomicBool,
    mut on_progress: impl FnMut(u64, u64),
) -> Result<Location, String> {
    if !Path::new(CURL).exists() {
        return Err(format!("{CURL} not found"));
    }
    let dir = spec.own_dir(models_root);
    std::fs::create_dir_all(&dir).map_err(|error| format!("{}: {error}", dir.display()))?;

    let total: u64 = spec.approx_bytes.max(1);
    let mut finished_bytes: u64 = 0;
    let mut paths = Vec::new();

    for file in spec.files {
        let target = dir.join(file.name);
        if target.is_file() {
            let len = std::fs::metadata(&target).map(|m| m.len()).unwrap_or(0);
            finished_bytes = finished_bytes.saturating_add(len);
            paths.push(target);
            continue;
        }
        if cancel.load(Ordering::Relaxed) {
            return Err("cancelled".to_string());
        }

        let part = target.with_file_name(format!("{}.part", file.name));
        let headers = target.with_file_name(format!("{}.headers", file.name));
        let _ = std::fs::remove_file(&part);
        let _ = std::fs::remove_file(&headers);

        let mut child = Command::new(CURL)
            .args([
                "-L",
                "--fail",
                "--silent",
                "--show-error",
                "--retry",
                "3",
                "--connect-timeout",
                "20",
                "--speed-limit",
                "1024",
                "--speed-time",
                "60",
                "-D",
            ])
            .arg(&headers)
            .arg("-o")
            .arg(&part)
            .arg(file.url)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| format!("{CURL}: {error}"))?;

        let mut server_total = spec.approx_bytes;
        loop {
            if cancel.load(Ordering::Relaxed) {
                let _ = child.kill();
                let _ = child.wait();
                let _ = std::fs::remove_file(&part);
                let _ = std::fs::remove_file(&headers);
                return Err("cancelled".to_string());
            }
            if let Ok(headers_text) = std::fs::read_to_string(&headers) {
                let announced = parse_content_length(&headers_text);
                if announced > 0 {
                    // For multi-file voices the JSON is tiny; keep using the
                    // catalog hint for the overall bar when we have several files.
                    if spec.files.len() == 1 {
                        server_total = announced;
                    }
                }
            }
            let part_len = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
            let done = finished_bytes.saturating_add(part_len);
            on_progress(
                done.min(total.max(part_len)),
                total.max(part_len).max(server_total),
            );
            match child.try_wait() {
                Ok(Some(status)) => {
                    if !status.success() {
                        let stderr = child
                            .stderr
                            .take()
                            .map(|mut pipe| {
                                let mut text = String::new();
                                use std::io::Read;
                                let _ = pipe.read_to_string(&mut text);
                                text
                            })
                            .unwrap_or_default();
                        let _ = std::fs::remove_file(&part);
                        let _ = std::fs::remove_file(&headers);
                        return Err(format!("{}: {}", file.name, stderr.trim()));
                    }
                    break;
                }
                Ok(None) => std::thread::sleep(POLL),
                Err(error) => {
                    let _ = std::fs::remove_file(&part);
                    let _ = std::fs::remove_file(&headers);
                    return Err(format!("{}: {error}", file.name));
                }
            }
        }
        let _ = std::fs::remove_file(&headers);
        let len = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
        if len == 0 {
            let _ = std::fs::remove_file(&part);
            return Err(format!("{}: empty download", file.name));
        }
        std::fs::rename(&part, &target)
            .map_err(|error| format!("{}: {error}", target.display()))?;
        finished_bytes = finished_bytes.saturating_add(len);
        paths.push(target);
    }

    on_progress(finished_bytes.max(1), finished_bytes.max(1));
    Ok(Location {
        dir,
        files: paths,
        owned: true,
    })
}

fn parse_content_length(headers: &str) -> u64 {
    let mut length = 0;
    for line in headers.lines() {
        if line.starts_with("HTTP/") {
            length = 0;
            continue;
        }
        if let Some((name, value)) = line.split_once(':') {
            if name.trim().eq_ignore_ascii_case("content-length") {
                length = value.trim().parse().unwrap_or(0);
            }
        }
    }
    length
}

pub fn human_size(bytes: u64) -> String {
    const MB: f64 = 1_000_000.0;
    if bytes >= 1_000_000_000 {
        format!("{:.1} GB", bytes as f64 / 1_000_000_000.0)
    } else if bytes >= 1_000_000 {
        format!("{:.0} MB", bytes as f64 / MB)
    } else if bytes >= 1_000 {
        format!("{:.0} KB", bytes as f64 / 1_000.0)
    } else {
        format!("{bytes} B")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_ids_unique_and_urls_pinned() {
        let mut ids = std::collections::HashSet::new();
        for model in CATALOG {
            assert!(ids.insert(model.id), "duplicate id {}", model.id);
            assert!(!model.files.is_empty());
            assert!(model.approx_bytes > 0);
            for file in model.files {
                assert!(
                    !file.url.contains("/resolve/main/"),
                    "unpinned URL in {}",
                    model.id
                );
                assert!(!file.name.contains('/'));
            }
        }
        for kind in Kind::ALL {
            assert!(by_kind(kind).next().is_some());
        }
    }

    #[test]
    fn locate_prefers_owned_and_falls_back_to_shared() {
        let tmp = tempfile::tempdir().unwrap();
        let own = tmp.path().join("own");
        let shared = tmp.path().join("shared");
        let spec = by_id("qwen2.5-0.5b-instruct").unwrap();
        assert!(locate(spec, &own, &shared).is_none());

        let shared_dir = shared.join("bartowski/Qwen2.5-0.5B-Instruct-GGUF");
        std::fs::create_dir_all(&shared_dir).unwrap();
        std::fs::write(
            shared_dir.join("Qwen2.5-0.5B-Instruct-Q4_K_M.gguf"),
            b"model",
        )
        .unwrap();
        let found = locate(spec, &own, &shared).unwrap();
        assert!(!found.owned);
        assert_eq!(
            found.main_file(),
            shared_dir.join("Qwen2.5-0.5B-Instruct-Q4_K_M.gguf")
        );

        let own_dir = own.join(spec.id);
        std::fs::create_dir_all(&own_dir).unwrap();
        std::fs::write(own_dir.join("Qwen2.5-0.5B-Instruct-Q4_K_M.gguf"), b"model").unwrap();
        let found = locate(spec, &own, &shared).unwrap();
        assert!(found.owned);
        assert_eq!(found.dir, own_dir);
    }

    #[test]
    fn locate_reuses_multi_file_shared_voice() {
        let tmp = tempfile::tempdir().unwrap();
        let own = tmp.path().join("own");
        let shared = tmp.path().join("shared");
        let spec = by_id("ru-piper-ruslan-medium").unwrap();
        let dir = shared.join("ru_piper_ruslan_medium");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("ru_RU-ruslan-medium.onnx"), b"onnx").unwrap();
        std::fs::write(dir.join("ru_RU-ruslan-medium.onnx.json"), b"{}").unwrap();
        let found = locate(spec, &own, &shared).unwrap();
        assert!(!found.owned);
        assert_eq!(found.files.len(), 2);
        assert_eq!(found.files[1], dir.join("ru_RU-ruslan-medium.onnx.json"));
    }

    #[test]
    fn delete_owned_leaves_shared_untouched() {
        let tmp = tempfile::tempdir().unwrap();
        let own = tmp.path().join("own");
        let spec = by_id("whisper-small").unwrap();
        delete_owned(spec, &own).unwrap();
        let dir = own.join(spec.id);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("ggml-small.bin"), b"x").unwrap();
        delete_owned(spec, &own).unwrap();
        assert!(!dir.exists());
    }
}
