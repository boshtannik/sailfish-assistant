//! Rust ↔ QML bridge for Sailfish Assistant.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use anyhow::{anyhow, bail, Context, Result};
use assistant_capabilities::{
    jolla_notes_db_path, HostCapabilities, NotesStore, TimedBackend, TimerStore,
};
use assistant_contract::{
    host_architecture, inspect_package, InstallRegistry, InstalledPackage, Runtime,
};
use assistant_core::{AutoConfirm, Core, Model, PluginRegistry, TranscriptItem};
use assistant_llm::{CandleConfig, CandleModel};
use assistant_models::{self as models, Kind, ModelSpec};
use assistant_native::{NativePlugin, NativePluginConfig};
use assistant_plugins::{NotesPlugin, TimersPlugin};
use assistant_voice::{PiperTts, Recorder, WhisperStt};
use assistant_wasm::{WasmPlugin, WasmPluginConfig};
use qmetaobject::*;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::dev_model::{DevModel, IntentModel};

const APP_DATA_DIR: &str = ".local/share/sailfish-assistant";
const CONFIG_FILE: &str = "gui-config.json";
const PACKAGES_FILE: &str = "packages.json";
const MODELS_DIR: &str = "models";
const TIMED_APP_ID: &str = "sailfish_assistant";
const LIBEXEC_DEFAULT: &str = "/usr/libexec/harbour-sailfish-assistant";

fn default_auto_speak() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Config {
    #[serde(default)]
    assistant_model: String,
    #[serde(default)]
    stt_model: String,
    #[serde(default)]
    tts_model: String,
    #[serde(default = "default_auto_speak")]
    auto_speak: bool,
    #[serde(default = "default_stt_lang")]
    stt_lang: String,
}

fn default_stt_lang() -> String {
    "en".to_string()
}

impl Default for Config {
    fn default() -> Self {
        Self {
            assistant_model: String::new(),
            stt_model: String::new(),
            tts_model: String::new(),
            auto_speak: default_auto_speak(),
            stt_lang: default_stt_lang(),
        }
    }
}

struct DownloadEntry {
    active: bool,
    done: u64,
    total: u64,
    error: Option<String>,
    cancel: Arc<AtomicBool>,
}

#[derive(Default)]
struct RuntimeState {
    pending_chat: Option<Result<String, String>>,
    pending_stt: Option<Result<String, String>>,
    pending_tts: Option<Result<String, String>>,
    downloads: HashMap<String, DownloadEntry>,
    completed_downloads: Vec<String>,
    tts_generation: u64,
}

#[derive(Default, QObject)]
pub struct AppBridge {
    base: qt_base_class!(trait QObject),

    messages: qt_property!(QString; NOTIFY messages_changed),
    messages_changed: qt_signal!(),

    error: qt_property!(QString; NOTIFY error_changed),
    error_changed: qt_signal!(),

    model_status: qt_property!(QString; NOTIFY model_status_changed),
    model_status_changed: qt_signal!(),

    models_json: qt_property!(QString; NOTIFY models_json_changed),
    models_json_changed: qt_signal!(),

    extensions_json: qt_property!(QString; NOTIFY extensions_json_changed),
    extensions_json_changed: qt_signal!(),

    app_version: qt_property!(QString; NOTIFY app_version_changed),
    app_version_changed: qt_signal!(),

    busy: qt_property!(bool; NOTIFY busy_changed),
    busy_changed: qt_signal!(),

    listening: qt_property!(bool; NOTIFY listening_changed),
    listening_changed: qt_signal!(),

    transcribing: qt_property!(bool; NOTIFY transcribing_changed),
    transcribing_changed: qt_signal!(),

    tts_file: qt_property!(QString; NOTIFY tts_file_changed),
    tts_file_changed: qt_signal!(),

    auto_speak: qt_property!(bool; NOTIFY auto_speak_changed),
    auto_speak_changed: qt_signal!(),

    stt_lang: qt_property!(QString; NOTIFY stt_lang_changed),
    stt_lang_changed: qt_signal!(),

    core: Option<Arc<Mutex<Core>>>,
    model: Option<Arc<Mutex<Box<dyn Model + Send>>>>,
    config: Config,
    home_dir: PathBuf,
    state_dir: PathBuf,
    models_root: PathBuf,
    shared_models_roots: Vec<PathBuf>,
    cache_dir: PathBuf,
    libexec_dir: PathBuf,
    runtime: Arc<Mutex<RuntimeState>>,
    recorder: Recorder,
    initialized: bool,

    init: qt_method!(
        pub fn init(&mut self) {
            if self.initialized {
                return;
            }
            self.initialized = true;
            self.home_dir = std::env::var_os("HOME")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("/home/defaultuser"));
            self.state_dir = self.home_dir.join(APP_DATA_DIR);
            self.models_root = self.state_dir.join(MODELS_DIR);
            self.shared_models_roots = vec![
                self.home_dir.join(".local/share/harbour-opencode/models"),
                self.home_dir.join(".local/share/harbour-translate/models"),
            ];
            self.cache_dir = self.home_dir.join(".cache/harbour-sailfish-assistant");
            self.libexec_dir = std::env::var_os("SA_LIBEXEC")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from(LIBEXEC_DEFAULT));
            let _ = fs::create_dir_all(&self.state_dir);
            let _ = fs::create_dir_all(&self.models_root);
            let _ = fs::create_dir_all(&self.cache_dir.join("tts"));
            self.app_version = QString::from(env!("CARGO_PKG_VERSION"));
            self.app_version_changed();

            self.config = load_config(&self.state_dir.join(CONFIG_FILE));
            let mut config_changed = self.fill_missing_selections();
            if self.config.stt_lang.trim().is_empty() {
                self.config.stt_lang = default_stt_lang();
                config_changed = true;
            }
            if config_changed {
                self.save_config_now();
            }
            log::info!(
                "bridge.init: selected models assistant={} stt={} tts={}",
                self.config.assistant_model,
                self.config.stt_model,
                self.config.tts_model
            );
            self.auto_speak = self.config.auto_speak;
            self.auto_speak_changed();
            self.stt_lang = QString::from(if self.config.stt_lang.is_empty() {
                "en"
            } else {
                self.config.stt_lang.as_str()
            });
            self.stt_lang_changed();

            log::info!("bridge.init: state dir {}", self.state_dir.display());
            match self.build_core() {
                Ok(core) => self.core = Some(Arc::new(Mutex::new(core))),
                Err(error) => {
                    log::warn!("bridge: core init failed: {error:#}");
                    self.set_error(&format!("Backend error: {error:#}"));
                    self.core = Some(Arc::new(Mutex::new(Core::new(PluginRegistry::new()))));
                }
            }
            self.rebuild_model();
            self.refresh_messages();
            self.refresh_models();
            self.refresh_extensions();
            log::info!("bridge.init: done");
        }
    ),

    send_message: qt_method!(
        pub fn send_message(&mut self, text: QString) {
            self.send_message_text(text.to_string());
        }
    ),

    clear_chat: qt_method!(
        pub fn clear_chat(&mut self) {
            if self.busy {
                return;
            }
            let result: Result<(), String> = match &self.core {
                Some(core) => core
                    .lock()
                    .map_err(|_| "backend lock poisoned".to_string())
                    .and_then(|mut core| core.clear_history().map_err(|error| error.to_string())),
                None => Ok(()),
            };
            match result {
                Ok(()) => self.set_error(""),
                Err(error) => self.set_error(&error),
            }
            self.refresh_messages();
        }
    ),

    clear_error: qt_method!(
        pub fn clear_error(&mut self) {
            self.set_error("");
        }
    ),

    start_recording: qt_method!(
        pub fn start_recording(&mut self) {
            if self.busy || self.transcribing || self.recorder.is_recording() {
                return;
            }
            self.stop_speech();
            self.set_error("");
            match self.recorder.start(self.cache_dir.join("rec.raw")) {
                Ok(()) => {
                    self.listening = true;
                    self.listening_changed();
                }
                Err(error) => self.set_error(&error),
            }
        }
    ),

    stop_recording: qt_method!(
        pub fn stop_recording(&mut self) {
            if !self.recorder.is_recording() {
                if self.listening {
                    self.listening = false;
                    self.listening_changed();
                }
                return;
            }
            self.listening = false;
            self.listening_changed();
            let wav = self.cache_dir.join("rec.wav");
            let wav = match self.recorder.stop(&wav) {
                Ok(path) => path,
                Err(error) => {
                    self.set_error(&error);
                    return;
                }
            };
            let Some(spec) = models::by_id(&self.config.stt_model) else {
                let _ = fs::remove_file(&wav);
                self.set_error("Download a speech recognition model in Models first.");
                return;
            };
            let Some(location) = models::locate(spec, &self.models_root, &self.shared_models_roots)
            else {
                let _ = fs::remove_file(&wav);
                self.set_error("Download a speech recognition model in Models first.");
                return;
            };
            let bin = self.libexec_dir.join("whisper-cli");
            let model_path = location.main_file().to_path_buf();
            let lang = if self.config.stt_lang.trim().is_empty() {
                "auto".to_string()
            } else {
                self.config.stt_lang.trim().to_string()
            };
            self.transcribing = true;
            self.listening = false;
            self.transcribing_changed();
            self.set_error("");
            log::info!("voice: transcribing with whisper (lang={lang})");
            let runtime = self.runtime.clone();
            std::thread::spawn(move || {
                let stt = WhisperStt::new(&bin, &model_path).with_lang(lang);
                let result = stt.transcribe(&wav).map_err(|error| match error {
                    assistant_voice::stt::SttError::NoSpeech => {
                        "I didn't catch any speech. Try again.".to_string()
                    }
                    other => other.to_string(),
                });
                let _ = fs::remove_file(&wav);
                if let Ok(mut runtime) = runtime.lock() {
                    runtime.pending_stt = Some(result);
                }
            });
        }
    ),

    speak_text: qt_method!(
        pub fn speak_text(&mut self, text: QString) {
            self.start_tts(&text.to_string(), true);
        }
    ),

    stop_speech: qt_method!(
        pub fn stop_speech(&mut self) {
            if let Ok(mut runtime) = self.runtime.lock() {
                runtime.tts_generation = runtime.tts_generation.wrapping_add(1);
                runtime.pending_tts = None;
            }
        }
    ),

    set_stt_lang: qt_method!(
        pub fn set_stt_lang(&mut self, lang: QString) {
            let lang = lang.to_string();
            let lang = lang.trim();
            let value = if lang.is_empty() || lang == "auto" {
                default_stt_lang()
            } else {
                lang.to_string()
            };
            if self.config.stt_lang == value {
                return;
            }
            self.config.stt_lang = value;
            self.stt_lang = QString::from(if self.config.stt_lang.is_empty() {
                "en"
            } else {
                self.config.stt_lang.as_str()
            });
            self.stt_lang_changed();
            self.save_config_now();
        }
    ),

    set_auto_speak: qt_method!(
        pub fn set_auto_speak(&mut self, enabled: bool) {
            if self.config.auto_speak == enabled {
                return;
            }
            self.config.auto_speak = enabled;
            self.auto_speak = enabled;
            self.auto_speak_changed();
            self.save_config_now();
        }
    ),

    download_model: qt_method!(
        pub fn download_model(&mut self, id: QString) {
            let id = id.to_string();
            let Some(spec) = models::by_id(&id) else {
                self.set_error("Unknown model.");
                return;
            };
            if models::locate(spec, &self.models_root, &self.shared_models_roots).is_some() {
                self.select_model(id.into());
                return;
            }
            let cancel = Arc::new(AtomicBool::new(false));
            {
                let Ok(mut runtime) = self.runtime.lock() else {
                    return;
                };
                if runtime
                    .downloads
                    .get(&id)
                    .map(|entry| entry.active)
                    .unwrap_or(false)
                {
                    return;
                }
                runtime.downloads.insert(
                    id.clone(),
                    DownloadEntry {
                        active: true,
                        done: 0,
                        total: spec.approx_bytes,
                        error: None,
                        cancel: cancel.clone(),
                    },
                );
            }
            self.set_error("");
            self.refresh_models();
            let runtime = self.runtime.clone();
            let models_root = self.models_root.clone();
            std::thread::spawn(move || {
                let result =
                    models::download(spec, &models_root, cancel.as_ref(), |done, total| {
                        if let Ok(mut runtime) = runtime.lock() {
                            if let Some(entry) = runtime.downloads.get_mut(spec.id) {
                                entry.done = done;
                                entry.total = total;
                            }
                        }
                    });
                if let Ok(mut runtime) = runtime.lock() {
                    match result {
                        Ok(_) => {
                            runtime.downloads.remove(spec.id);
                            runtime.completed_downloads.push(spec.id.to_string());
                        }
                        Err(error) if error == "cancelled" => {
                            runtime.downloads.remove(spec.id);
                        }
                        Err(error) => {
                            if let Some(entry) = runtime.downloads.get_mut(spec.id) {
                                entry.active = false;
                                entry.error = Some(error);
                            }
                        }
                    }
                }
            });
        }
    ),

    cancel_download: qt_method!(
        pub fn cancel_download(&mut self, id: QString) {
            let id = id.to_string();
            if let Ok(runtime) = self.runtime.lock() {
                if let Some(entry) = runtime.downloads.get(&id) {
                    entry.cancel.store(true, Ordering::Relaxed);
                }
            }
        }
    ),

    select_model: qt_method!(
        pub fn select_model(&mut self, id: QString) {
            let id = id.to_string();
            let Some(spec) = models::by_id(&id) else {
                self.set_error("Unknown model.");
                return;
            };
            if models::locate(spec, &self.models_root, &self.shared_models_roots).is_none() {
                self.set_error("Download this model first.");
                return;
            }
            let mut reload = false;
            match spec.kind {
                Kind::Assistant => {
                    self.config.assistant_model = id;
                    reload = true;
                }
                Kind::Stt => self.config.stt_model = id,
                Kind::Tts => self.config.tts_model = id,
            }
            self.save_config_now();
            if reload {
                self.rebuild_model();
            }
            self.set_error("");
            self.refresh_models();
        }
    ),

    delete_model: qt_method!(
        pub fn delete_model(&mut self, id: QString) {
            let id = id.to_string();
            let Some(spec) = models::by_id(&id) else {
                return;
            };
            if let Some(location) =
                models::locate(spec, &self.models_root, &self.shared_models_roots)
            {
                if !location.owned {
                    self.set_error("This model is shared by another app and is read-only.");
                    return;
                }
            }
            if let Err(error) = models::delete_owned(spec, &self.models_root) {
                self.set_error(&error);
                return;
            }
            let selected = match spec.kind {
                Kind::Assistant => &self.config.assistant_model == spec.id,
                Kind::Stt => &self.config.stt_model == spec.id,
                Kind::Tts => &self.config.tts_model == spec.id,
            };
            if selected {
                match spec.kind {
                    Kind::Assistant => self.config.assistant_model.clear(),
                    Kind::Stt => self.config.stt_model.clear(),
                    Kind::Tts => self.config.tts_model.clear(),
                }
                self.fill_missing_selection(spec.kind);
                self.save_config_now();
                if spec.kind == Kind::Assistant {
                    self.rebuild_model();
                }
            }
            self.refresh_models();
        }
    ),

    poll: qt_method!(
        pub fn poll(&mut self) {
            let (pending_chat, pending_stt, pending_tts, completed) = {
                let Ok(mut runtime) = self.runtime.lock() else {
                    return;
                };
                (
                    runtime.pending_chat.take(),
                    runtime.pending_stt.take(),
                    runtime.pending_tts.take(),
                    std::mem::take(&mut runtime.completed_downloads),
                )
            };

            if let Some(result) = pending_chat {
                if self.busy {
                    self.busy = false;
                    self.busy_changed();
                }
                match result {
                    Ok(reply) => {
                        self.set_error("");
                        if self.auto_speak && !reply.trim().is_empty() {
                            self.start_tts(&reply, false);
                        }
                    }
                    Err(error) => self.set_error(&error),
                }
                self.refresh_messages();
            }

            if let Some(result) = pending_stt {
                if self.transcribing {
                    self.transcribing = false;
                    self.transcribing_changed();
                }
                match result {
                    Ok(text) => {
                        let text = text.trim().to_string();
                        log::info!("voice: STT ok ({} chars)", text.chars().count());
                        if text.is_empty() {
                            self.set_error("I didn't catch any speech. Try again.");
                        } else {
                            self.send_message_text(text);
                        }
                    }
                    Err(error) => {
                        log::warn!("voice: STT failed: {error}");
                        self.set_error(&error);
                    }
                }
            }

            if let Some(result) = pending_tts {
                match result {
                    Ok(path) => {
                        self.tts_file = QString::from(path);
                        self.tts_file_changed();
                        self.set_error("");
                    }
                    Err(error) => self.set_error(&error),
                }
            }

            if !completed.is_empty() {
                let mut reload_model = false;
                for id in completed {
                    let Some(spec) = models::by_id(&id) else {
                        continue;
                    };
                    if models::locate(spec, &self.models_root, &self.shared_models_roots).is_none()
                    {
                        continue;
                    }
                    match spec.kind {
                        Kind::Assistant => {
                            self.config.assistant_model = id;
                            reload_model = true;
                        }
                        Kind::Stt => self.config.stt_model = id,
                        Kind::Tts => self.config.tts_model = id,
                    }
                }
                self.save_config_now();
                if reload_model {
                    self.rebuild_model();
                }
            }

            self.refresh_models();
        }
    ),
}

impl AppBridge {
    fn save_config_now(&self) {
        if let Err(error) = save_config(&self.state_dir.join(CONFIG_FILE), &self.config) {
            log::warn!("bridge: could not save config: {error}");
        }
    }

    fn fill_missing_selections(&mut self) -> bool {
        let mut changed = false;
        for kind in Kind::ALL {
            changed |= self.fill_missing_selection(kind);
        }
        changed
    }

    /// Pick a sensible default only when the current choice is empty or no
    /// longer present on disk. Preferences made by the user are preserved.
    fn fill_missing_selection(&mut self, kind: Kind) -> bool {
        let current = match kind {
            Kind::Assistant => self.config.assistant_model.clone(),
            Kind::Stt => self.config.stt_model.clone(),
            Kind::Tts => self.config.tts_model.clone(),
        };
        if !current.is_empty() {
            if let Some(spec) = models::by_id(&current) {
                if spec.kind == kind
                    && models::locate(spec, &self.models_root, &self.shared_models_roots).is_some()
                {
                    return false;
                }
            }
        }
        let mut chosen = String::new();
        if kind == Kind::Tts {
            for spec in models::CATALOG
                .iter()
                .filter(|spec| spec.kind == kind && spec.lang == "en")
            {
                if models::locate(spec, &self.models_root, &self.shared_models_roots).is_some() {
                    chosen = spec.id.to_string();
                    break;
                }
            }
        }
        if chosen.is_empty() {
            for spec in models::CATALOG.iter().filter(|spec| spec.kind == kind) {
                if models::locate(spec, &self.models_root, &self.shared_models_roots).is_some() {
                    chosen = spec.id.to_string();
                    break;
                }
            }
        }
        if chosen == current {
            return false;
        }
        match kind {
            Kind::Assistant => self.config.assistant_model = chosen,
            Kind::Stt => self.config.stt_model = chosen,
            Kind::Tts => self.config.tts_model = chosen,
        }
        true
    }

    fn build_core(&self) -> Result<Core> {
        let notes_db = jolla_notes_db_path(&self.home_dir);
        log::info!("bridge: opening timers backend");
        let timers_store = Arc::new(Mutex::new(TimerStore::with_backend(Box::new(
            TimedBackend::new(TIMED_APP_ID.to_string()),
        ))));
        log::info!("bridge: opening Jolla Notes {}", notes_db.display());
        let notes_store = Arc::new(Mutex::new(
            NotesStore::open(&notes_db)
                .with_context(|| format!("opening {}", notes_db.display()))?,
        ));
        let capabilities = Arc::new(Mutex::new(HostCapabilities::from_parts(
            timers_store.clone(),
            notes_store.clone(),
        )));
        let mut registry = PluginRegistry::new();
        registry
            .register_with_all_permissions(Box::new(TimersPlugin::from_store(timers_store)))
            .map_err(|error| anyhow!("registering timers plugin: {error}"))?;
        registry
            .register_with_all_permissions(Box::new(NotesPlugin::from_store(notes_store)))
            .map_err(|error| anyhow!("registering notes plugin: {error}"))?;

        let packages_path = self.state_dir.join(PACKAGES_FILE);
        if let Ok(installed_registry) = InstallRegistry::load(&packages_path) {
            for installed in installed_registry.packages {
                if let Err(error) =
                    load_installed_package(&mut registry, &installed, capabilities.clone())
                {
                    log::warn!(
                        "bridge: skipping installed package `{}`: {error:#}",
                        installed.id
                    );
                }
            }
        }

        let core = Core::new(registry)
            .with_persistence(&self.state_dir)
            .map_err(|error| anyhow!("loading persisted state: {error}"))?;
        Ok(core)
    }

    fn rebuild_model(&mut self) {
        let mut inner: Box<dyn Model + Send> = Box::new(DevModel);
        let mut status =
            "Offline commands ready — download an assistant model for free-form requests"
                .to_string();
        if let Some(spec) = models::by_id(&self.config.assistant_model) {
            if let Some(location) =
                models::locate(spec, &self.models_root, &self.shared_models_roots)
            {
                let mut config = CandleConfig::new(location.main_file());
                config.n_ctx = 4096;
                config.max_tokens = 64;
                match CandleModel::new(config) {
                    Ok(model) => {
                        inner = Box::new(model);
                        status = format!("On-device: {}", spec.name);
                    }
                    Err(error) => {
                        log::warn!("bridge: model load failed: {error}");
                        status = format!("Model unavailable: {error} — offline commands ready");
                        self.set_error(&format!("Could not load {}: {error}", spec.name));
                    }
                }
            }
        }
        log::info!("bridge: model ready: {status}");
        self.model = Some(Arc::new(Mutex::new(IntentModel::wrap(inner))));
        self.set_model_status(&status);
    }

    fn send_message_text(&mut self, text: String) {
        let text = text.trim().to_string();
        if text.is_empty() || self.busy {
            return;
        }
        let Some(core) = self.core.clone() else {
            self.set_error("assistant backend is not initialized");
            return;
        };
        let Some(model) = self.model.clone() else {
            self.set_error("assistant backend is not initialized");
            return;
        };
        self.set_error("");
        self.busy = true;
        self.busy_changed();
        let runtime = self.runtime.clone();
        std::thread::spawn(move || {
            let started = Instant::now();
            log::info!("bridge: model turn started");
            let result = match (core.lock(), model.lock()) {
                (Ok(mut core), Ok(mut model)) => {
                    let mut confirmation = AutoConfirm::new(false);
                    let model_ref: &mut dyn Model = model.as_mut();
                    core.handle_user_message(model_ref, &text, &mut confirmation)
                        .map_err(|error| error.to_string())
                }
                _ => Err("assistant backend lock failed".to_string()),
            };
            log::info!(
                "bridge: model turn finished in {} ms",
                started.elapsed().as_millis()
            );
            if let Ok(mut runtime) = runtime.lock() {
                runtime.pending_chat = Some(result);
            }
        });
    }

    fn voice_for_language(&self, lang: &str) -> Option<&'static ModelSpec> {
        if let Some(spec) = models::by_id(&self.config.tts_model) {
            if spec.kind == Kind::Tts
                && spec.lang == lang
                && models::locate(spec, &self.models_root, &self.shared_models_roots).is_some()
            {
                return Some(spec);
            }
        }
        models::CATALOG.iter().find(|spec| {
            spec.kind == Kind::Tts
                && spec.lang == lang
                && models::locate(spec, &self.models_root, &self.shared_models_roots).is_some()
        })
    }

    fn start_tts(&mut self, text: &str, explicit: bool) {
        let text = text.trim().to_string();
        if text.is_empty() {
            return;
        }
        let lang = models::detect_language(&text);
        let Some(spec) = self.voice_for_language(lang) else {
            log::info!("voice: no TTS voice available for language {lang}");
            if explicit {
                let name = models::language_name(lang);
                let label = if name.is_empty() { lang } else { name };
                self.set_error(&format!(
                    "No {label} voice downloaded. Open Models & voice to download one."
                ));
            }
            return;
        };
        let Some(location) = models::locate(spec, &self.models_root, &self.shared_models_roots)
        else {
            return;
        };
        if location.files.len() < 2 {
            if explicit {
                self.set_error("Voice model is incomplete — download it again in Models.");
            }
            return;
        }
        let generation = match self.runtime.lock() {
            Ok(mut runtime) => {
                runtime.tts_generation = runtime.tts_generation.wrapping_add(1);
                runtime.tts_generation
            }
            Err(_) => return,
        };
        let home = self.libexec_dir.join("piper");
        let model_path = location.files[0].clone();
        let config_path = location.files[1].clone();
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let out = self
            .cache_dir
            .join("tts")
            .join(format!("tts-{}-{stamp}.wav", std::process::id()));
        let runtime = self.runtime.clone();
        std::thread::spawn(move || {
            let tts = PiperTts::new(home, model_path, config_path);
            let result = tts
                .synthesize(&text, &out)
                .map(|path| path.display().to_string())
                .map_err(|error| error.to_string());
            if let Ok(mut runtime) = runtime.lock() {
                if runtime.tts_generation == generation {
                    runtime.pending_tts = Some(result);
                } else if let Ok(path) = result {
                    let _ = fs::remove_file(path);
                }
            }
        });
    }

    fn refresh_messages(&mut self) {
        let mut messages = Vec::new();
        if let Some(core) = &self.core {
            if let Ok(core) = core.try_lock() {
                for item in core.transcript() {
                    match item {
                        TranscriptItem::User(text) => {
                            messages.push(json!({"role": "user", "text": text}));
                        }
                        TranscriptItem::Assistant(text) => {
                            messages.push(json!({"role": "assistant", "text": text}));
                        }
                        TranscriptItem::ToolCall { .. } | TranscriptItem::ToolResult { .. } => {}
                    }
                }
            } else {
                return; // keep the previous list while a background turn runs
            }
        }
        let value = QString::from(serde_json::to_string(&messages).unwrap_or_else(|_| "[]".into()));
        if self.messages != value {
            self.messages = value;
            self.messages_changed();
        }
    }

    fn refresh_extensions(&mut self) {
        let mut list = Vec::new();
        if let Some(core) = &self.core {
            if let Ok(core) = core.lock() {
                for metadata in core.registry().package_metadata_list() {
                    let manifest = &metadata.manifest;
                    let tools: Vec<serde_json::Value> = metadata
                        .tools
                        .iter()
                        .map(|tool| {
                            json!({
                                "name": tool.name,
                                "description": tool.description,
                            })
                        })
                        .collect();
                    log::info!(
                        "bridge: extension loaded: {} ({}, {} tools)",
                        manifest.id,
                        manifest.runtime.as_str(),
                        tools.len()
                    );
                    list.push(json!({
                        "id": manifest.id,
                        "name": manifest.name,
                        "version": manifest.version,
                        "description": manifest.description,
                        "runtime": manifest.runtime.as_str(),
                        "permissions": manifest.permissions,
                        "tools": tools,
                    }));
                }
            }
        }
        let value = QString::from(serde_json::to_string(&list).unwrap_or_else(|_| "[]".into()));
        if self.extensions_json != value {
            self.extensions_json = value;
            self.extensions_json_changed();
        }
    }

    fn refresh_models(&mut self) {
        let downloads: HashMap<String, (bool, u64, u64, Option<String>)> = {
            let Ok(runtime) = self.runtime.lock() else {
                return;
            };
            runtime
                .downloads
                .iter()
                .map(|(id, entry)| {
                    (
                        id.clone(),
                        (entry.active, entry.done, entry.total, entry.error.clone()),
                    )
                })
                .collect()
        };
        let mut list = Vec::new();
        for spec in models::CATALOG {
            let location = models::locate(spec, &self.models_root, &self.shared_models_roots);
            let downloaded = location.is_some();
            let owned = location.as_ref().map(|loc| loc.owned).unwrap_or(false);
            let actual_size = location
                .as_ref()
                .map(models::location_size)
                .filter(|size| *size > 0);
            let selected = match spec.kind {
                Kind::Assistant => self.config.assistant_model == spec.id,
                Kind::Stt => self.config.stt_model == spec.id,
                Kind::Tts => self.config.tts_model == spec.id,
            };
            let dl = downloads.get(spec.id);
            let downloading = dl.map(|entry| entry.0).unwrap_or(false);
            let progress = dl
                .filter(|entry| entry.0)
                .map(|entry| {
                    if entry.2 > 0 {
                        ((entry.1.min(entry.2) * 100) / entry.2) as u64
                    } else {
                        0
                    }
                })
                .unwrap_or(0);
            let error = dl.and_then(|entry| entry.3.clone());
            list.push(json!({
                "id": spec.id,
                "kind": spec.kind.as_str(),
                "kind_title": spec.kind.title(),
                "lang": spec.lang,
                "lang_name": models::language_name(spec.lang),
                "name": spec.name,
                "description": spec.description,
                "size": actual_size.map(models::human_size).unwrap_or_else(|| spec.approx_size.to_string()),
                "recommended": spec.recommended,
                "downloaded": downloaded,
                "owned": owned,
                "shared": downloaded && !owned,
                "selected": selected,
                "downloading": downloading,
                "progress": progress,
                "error": error,
            }));
        }
        let value = QString::from(serde_json::to_string(&list).unwrap_or_else(|_| "[]".into()));
        if self.models_json != value {
            self.models_json = value;
            self.models_json_changed();
        }
    }

    fn set_error(&mut self, message: &str) {
        let value = QString::from(message);
        if self.error != value {
            self.error = value;
            self.error_changed();
        }
    }

    fn set_model_status(&mut self, message: &str) {
        let value = QString::from(message);
        if self.model_status != value {
            self.model_status = value;
            self.model_status_changed();
        }
    }
}

fn load_config(path: &Path) -> Config {
    fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn save_config(path: &Path, config: &Config) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let bytes = serde_json::to_vec_pretty(config)?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, bytes)?;
    fs::rename(&tmp, path)?;
    Ok(())
}

fn load_installed_package(
    registry: &mut PluginRegistry,
    installed: &InstalledPackage,
    capabilities: Arc<Mutex<HostCapabilities>>,
) -> Result<()> {
    let inspection = inspect_package(&installed.path, host_architecture(), None)?;
    let manifest = &inspection.metadata.manifest;
    if manifest.id != installed.id {
        bail!(
            "recorded package id `{}` does not match `{}`",
            installed.id,
            manifest.id
        );
    }
    if inspection.package_hash != installed.package_hash {
        bail!("package hash changed; reinstall with --install-package");
    }
    if !inspection.lint_ok {
        bail!("stored package failed mcp-lint validation");
    }
    if !inspection.architecture_supported {
        bail!(
            "package no longer supports host architecture `{}`",
            inspection.host_arch
        );
    }
    let granted: Vec<String> = installed
        .granted_permissions
        .iter()
        .filter(|permission| manifest.permissions.contains(*permission))
        .cloned()
        .collect();
    let plugin = plugin_for_package(&inspection.metadata, &installed.path, capabilities)?;
    registry
        .register(plugin, granted)
        .map_err(|error| anyhow!("registering stored plugin `{}`: {error}", installed.id))?;
    Ok(())
}

fn plugin_for_package(
    metadata: &assistant_contract::PackageMetadata,
    package_dir: &Path,
    capabilities: Arc<Mutex<HostCapabilities>>,
) -> Result<Box<dyn assistant_contract::Plugin>> {
    match metadata.manifest.runtime {
        Runtime::Wasm => Ok(Box::new(WasmPlugin::from_package_dir_with_capabilities(
            metadata,
            package_dir,
            capabilities,
            WasmPluginConfig::default(),
        )?)),
        Runtime::Native => Ok(Box::new(NativePlugin::from_package_dir(
            metadata,
            package_dir,
            host_architecture(),
            NativePluginConfig::default(),
        )?)),
    }
}
