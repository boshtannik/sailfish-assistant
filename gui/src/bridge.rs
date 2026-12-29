//! Rust ↔ QML bridge for Sailfish Assistant.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use anyhow::{anyhow, bail, Context, Result};
use assistant_capabilities::{
    jolla_notes_db_path, HostCapabilities, NotesStore, TimedBackend, TimerStore,
};
use assistant_contract::{
    host_architecture, inspect_package, InstallRegistry, InstalledPackage, Runtime,
};
use assistant_core::{AutoConfirm, Core, Model, PluginRegistry, TranscriptItem};
use assistant_llm::{OpenAiLocalConfig, OpenAiLocalModel};
use assistant_native::{NativePlugin, NativePluginConfig};
use assistant_plugins::{NotesPlugin, TimersPlugin};
use assistant_wasm::{WasmPlugin, WasmPluginConfig};
use qmetaobject::*;
use serde::{Deserialize, Serialize};
use serde_json::json;

#[cfg(feature = "embedded-llama")]
use assistant_llm::{EmbeddedLlamaConfig, EmbeddedLlamaModel};

use crate::dev_model::DevModel;

const APP_DATA_DIR: &str = ".local/share/sailfish-assistant";
const CONFIG_FILE: &str = "gui-config.json";
const PACKAGES_FILE: &str = "packages.json";
const MODELS_DIR: &str = "models";
const TIMED_APP_ID: &str = "sailfish_assistant";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct ModelConfig {
    #[serde(default)]
    server_url: String,
    #[serde(default)]
    model_name: String,
    #[serde(default)]
    gguf_path: String,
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

    model_config: qt_property!(QString; NOTIFY model_config_changed),
    model_config_changed: qt_signal!(),

    embedded_supported: qt_property!(bool; NOTIFY embedded_supported_changed),
    embedded_supported_changed: qt_signal!(),

    app_version: qt_property!(QString; NOTIFY app_version_changed),
    app_version_changed: qt_signal!(),

    core: Option<Core>,
    model: Option<Box<dyn Model>>,
    config: ModelConfig,
    home_dir: PathBuf,
    state_dir: PathBuf,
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
            let _ = fs::create_dir_all(&self.state_dir);
            self.config = load_config(&self.state_dir.join(CONFIG_FILE));
            log::info!("bridge.init: state dir {}", self.state_dir.display());
            log::info!("bridge.init: versions");
            self.app_version = QString::from(env!("CARGO_PKG_VERSION"));
            self.app_version_changed();
            self.embedded_supported = cfg!(feature = "embedded-llama");
            self.embedded_supported_changed();

            log::info!("bridge.init: building core");
            match self.build_core() {
                Ok(core) => self.core = Some(core),
                Err(error) => {
                    log::warn!("bridge: core init failed: {error:#}");
                    self.set_error(&format!("Backend error: {error:#}"));
                    self.core = Some(Core::new(PluginRegistry::new()));
                }
            }
            log::info!("bridge.init: core ready");
            self.publish_config();
            log::info!("bridge.init: config published");
            self.rebuild_model();
            log::info!("bridge.init: model ready");
            self.refresh_messages();
            log::info!("bridge.init: done");
        }
    ),

    send_message: qt_method!(
        pub fn send_message(&mut self, text: QString) {
            let text = text.to_string();
            let text = text.trim();
            if text.is_empty() {
                return;
            }
            self.set_error("");
            let result: Result<(), String> = match (self.core.as_mut(), self.model.as_mut()) {
                (Some(core), Some(model)) => {
                    let mut confirmation = AutoConfirm::new(false);
                    core.handle_user_message(model.as_mut(), text, &mut confirmation)
                        .map(|_| ())
                        .map_err(|error| error.to_string())
                }
                _ => Err("assistant backend is not initialized".to_string()),
            };
            if let Err(error) = result {
                self.set_error(&error);
            }
            self.refresh_messages();
        }
    ),

    clear_chat: qt_method!(
        pub fn clear_chat(&mut self) {
            let result: Result<(), String> = match self.core.as_mut() {
                Some(core) => core.clear_history().map_err(|error| error.to_string()),
                None => Ok(()),
            };
            match result {
                Ok(()) => self.set_error(""),
                Err(error) => self.set_error(&error),
            }
            self.refresh_messages();
        }
    ),

    set_model_config: qt_method!(
        pub fn set_model_config(
            &mut self,
            url: QString,
            model_name: QString,
            gguf_path: QString,
        ) -> QString {
            let url = url.to_string().trim().to_string();
            let model_name = model_name.to_string().trim().to_string();
            let gguf_path = gguf_path.to_string().trim().to_string();

            if url.is_empty() != model_name.is_empty() {
                return QString::from("Enter both server URL and model name, or leave both empty.");
            }
            if !gguf_path.is_empty() && !cfg!(feature = "embedded-llama") {
                return QString::from("Embedded llama.cpp is not compiled into this build.");
            }
            if !gguf_path.is_empty() && !Path::new(&gguf_path).is_file() {
                return QString::from("GGUF model file was not found.");
            }
            if !url.is_empty() {
                let mut candidate = OpenAiLocalConfig::new(model_name.clone());
                candidate.base_url = url.clone();
                if let Err(error) = OpenAiLocalModel::new(candidate) {
                    return QString::from(format!("Invalid server configuration: {error}"));
                }
            }

            self.config = ModelConfig {
                server_url: url,
                model_name,
                gguf_path,
            };
            if let Err(error) = save_config(&self.state_dir.join(CONFIG_FILE), &self.config) {
                return QString::from(format!("Could not save settings: {error}"));
            }
            self.publish_config();
            self.rebuild_model();
            QString::from("ok")
        }
    ),

    clear_error: qt_method!(
        pub fn clear_error(&mut self) {
            self.set_error("");
        }
    ),
}

impl AppBridge {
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
        log::info!("bridge: notes opened");
        let capabilities = Arc::new(Mutex::new(HostCapabilities::from_parts(
            timers_store.clone(),
            notes_store.clone(),
        )));
        let mut registry = PluginRegistry::new();
        log::info!("bridge: registering timers plugin");
        registry
            .register_with_all_permissions(Box::new(TimersPlugin::from_store(timers_store)))
            .map_err(|error| anyhow!("registering timers plugin: {error}"))?;
        log::info!("bridge: registering notes plugin");
        registry
            .register_with_all_permissions(Box::new(NotesPlugin::from_store(notes_store)))
            .map_err(|error| anyhow!("registering notes plugin: {error}"))?;
        log::info!("bridge: builtins registered");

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

        log::info!("bridge: loading persisted core");
        let core = Core::new(registry)
            .with_persistence(&self.state_dir)
            .map_err(|error| anyhow!("loading persisted state: {error}"))?;
        log::info!("bridge: core built");
        Ok(core)
    }

    fn rebuild_model(&mut self) {
        let server_url = self.config.server_url.trim().to_string();
        let model_name = self.config.model_name.trim().to_string();
        if !server_url.is_empty() && !model_name.is_empty() {
            let mut config = OpenAiLocalConfig::new(model_name.clone());
            config.base_url = server_url.clone();
            match OpenAiLocalModel::new(config) {
                Ok(llm) => {
                    self.model = Some(Box::new(llm));
                    self.set_model_status(&format!("Server: {model_name} @ {server_url}"));
                    return;
                }
                Err(error) => {
                    self.model = Some(Box::new(DevModel));
                    self.set_model_status(&format!("Server error: {error} — using dev commands"));
                    return;
                }
            }
        }

        if let Some(path) = self.resolve_embedded_model() {
            #[cfg(feature = "embedded-llama")]
            {
                let mut config = EmbeddedLlamaConfig::new(&path);
                config.n_ctx = 2048;
                config.max_tokens = 128;
                config.n_threads = std::thread::available_parallelism()
                    .ok()
                    .map(|threads| threads.get().min(4) as i32);
                match EmbeddedLlamaModel::new(config) {
                    Ok(llm) => {
                        self.model = Some(Box::new(llm));
                        self.set_model_status(&format!("Embedded: {}", path.display()));
                        return;
                    }
                    Err(error) => {
                        log::warn!("bridge: embedded model failed: {error}");
                        self.set_model_status(&format!(
                            "Embedded model error: {error} — using dev commands"
                        ));
                        self.model = Some(Box::new(DevModel));
                        return;
                    }
                }
            }
            #[cfg(not(feature = "embedded-llama"))]
            {
                let _ = path;
            }
        }

        self.model = Some(Box::new(DevModel));
        self.set_model_status(
            "Dev model · timer 300 Tea · note new Buy milk · notes · help timers",
        );
    }

    fn resolve_embedded_model(&self) -> Option<PathBuf> {
        if !cfg!(feature = "embedded-llama") {
            return None;
        }
        let configured = self.config.gguf_path.trim();
        if !configured.is_empty() {
            let path = PathBuf::from(configured);
            return path.is_file().then_some(path);
        }
        let dir = self.state_dir.join(MODELS_DIR);
        let mut models: Vec<PathBuf> = fs::read_dir(&dir)
            .ok()?
            .filter_map(|entry| entry.ok().map(|entry| entry.path()))
            .filter(|path| {
                path.is_file() && path.extension().and_then(|ext| ext.to_str()) == Some("gguf")
            })
            .collect();
        models.sort();
        models.into_iter().next()
    }

    fn refresh_messages(&mut self) {
        let mut messages = Vec::new();
        if let Some(core) = &self.core {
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
        }
        let value = QString::from(serde_json::to_string(&messages).unwrap_or_else(|_| "[]".into()));
        if self.messages != value {
            self.messages = value;
            self.messages_changed();
        }
    }

    fn publish_config(&mut self) {
        let value =
            QString::from(serde_json::to_string(&self.config).unwrap_or_else(|_| "{}".into()));
        if self.model_config != value {
            self.model_config = value;
            self.model_config_changed();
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

fn load_config(path: &Path) -> ModelConfig {
    fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn save_config(path: &Path, config: &ModelConfig) -> Result<()> {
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
