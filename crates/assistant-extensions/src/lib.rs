//! Shared English command-rule parser and extension action runtime.
//!
//! The host compiles declarative rules from the built-in extension and optional
//! external extension packages, matches user text in one pass, validates the
//! bound arguments, and invokes either a built-in host action or an optional
//! WASM extension action binary. No LLM or MCP tool-calling prompt is involved.

mod rules;
mod wasm;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use assistant_capabilities::{
    EmptyArgs, NotesAppendArgs, NotesCreateArgs, NotesGetArgs, NotesListArgs, NotesSearchArgs,
    NotesStore, TimerCreateArgs, TimerIdArgs, TimerStore,
};
use assistant_contract::{parse_tool_args, ErrorCode, ToolError, ToolResult};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::rules::{compile_commands, find_match, render_arguments, render_reply, RulePack};
use crate::wasm::WasmExtension;

struct BuiltinPackage {
    id: &'static str,
    manifest: &'static str,
    commands: &'static str,
}

const BUILTIN_PACKAGES: &[BuiltinPackage] = &[
    BuiltinPackage {
        id: "timers",
        manifest: include_str!("../rules/timers.extension.toml"),
        commands: include_str!("../rules/timers.commands.en.toml"),
    },
    BuiltinPackage {
        id: "notes",
        manifest: include_str!("../rules/notes.extension.toml"),
        commands: include_str!("../rules/notes.commands.en.toml"),
    },
    BuiltinPackage {
        id: "time",
        manifest: include_str!("../rules/time.extension.toml"),
        commands: include_str!("../rules/time.commands.en.toml"),
    },
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtensionManifest {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_runtime")]
    pub runtime: String,
    #[serde(default)]
    pub entry: Option<String>,
    #[serde(default)]
    pub actions: Vec<String>,
    #[serde(default)]
    pub permissions: Vec<String>,
}

fn default_runtime() -> String {
    "rules".to_string()
}

#[derive(Debug, Clone, Serialize)]
pub struct CommandSummary {
    pub name: String,
    pub action: String,
    pub patterns: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ExtensionSummary {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub runtime: String,
    pub actions: Vec<String>,
    pub permissions: Vec<String>,
    pub commands: Vec<CommandSummary>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ChatItem {
    User(String),
    Assistant(String),
    ToolCall { name: String, arguments: Value },
    ToolResult { name: String, result: ToolResult },
}

#[derive(Debug, Clone)]
pub struct ActionTrace {
    pub name: String,
    pub arguments: Value,
    pub result: ToolResult,
}

#[derive(Debug, Clone)]
pub struct TurnResult {
    pub reply: String,
    pub trace: Option<ActionTrace>,
}

struct LoadedExtension {
    manifest: ExtensionManifest,
    rules: Vec<rules::CompiledRule>,
    wasm: Option<WasmExtension>,
    dir: Option<PathBuf>,
    error: Option<String>,
}

pub struct ExtensionRuntime {
    timers: Arc<Mutex<TimerStore>>,
    notes: Arc<Mutex<NotesStore>>,
    extensions_dir: PathBuf,
    rules: Vec<rules::CompiledRule>,
    extensions: Vec<LoadedExtension>,
    action_owners: BTreeMap<String, String>,
}

impl ExtensionRuntime {
    pub fn load(
        timers: Arc<Mutex<TimerStore>>,
        notes: Arc<Mutex<NotesStore>>,
        extensions_dir: &Path,
    ) -> Self {
        let _ = fs::create_dir_all(extensions_dir);
        seed_builtin_extensions(extensions_dir);
        let mut runtime = Self {
            timers,
            notes,
            extensions_dir: extensions_dir.to_path_buf(),
            rules: Vec::new(),
            extensions: Vec::new(),
            action_owners: BTreeMap::new(),
        };
        runtime.reload();
        runtime
    }

    pub fn reload(&mut self) {
        self.rules.clear();
        self.extensions.clear();
        self.action_owners.clear();
        self.load_external();
    }

    fn load_external(&mut self) {
        let Ok(entries) = fs::read_dir(&self.extensions_dir) else {
            return;
        };
        let mut paths: Vec<PathBuf> = entries
            .filter_map(|entry| entry.ok().map(|item| item.path()))
            .filter(|path| path.is_dir())
            .collect();
        paths.sort();
        for dir in paths {
            if let Err(error) = self.add_extension_dir(&dir) {
                self.push_error_extension(&dir, error);
            }
        }
    }

    fn add_extension_dir(&mut self, dir: &Path) -> Result<(), String> {
        let (manifest, compiled, wasm) = read_extension_dir(dir)?;
        if self
            .extensions
            .iter()
            .any(|ext| ext.manifest.id == manifest.id)
        {
            return Err(format!("duplicate extension id `{}`", manifest.id));
        }
        for command in &compiled {
            if !is_known_action(&manifest, &command.action) {
                return Err(format!(
                    "command `{}` references unknown action `{}`",
                    command.command, command.action
                ));
            }
        }
        for action in &manifest.actions {
            if action.starts_with("system_") || is_builtin_action(action) {
                return Err(format!(
                    "extension action `{action}` conflicts with a built-in action"
                ));
            }
            if self.action_owners.contains_key(action) {
                return Err(format!(
                    "action `{action}` is already provided by another extension"
                ));
            }
        }
        for action in &manifest.actions {
            self.action_owners
                .insert(action.clone(), manifest.id.clone());
        }
        self.rules.extend(compiled.clone());
        self.extensions.push(LoadedExtension {
            manifest,
            rules: compiled,
            wasm,
            dir: Some(dir.to_path_buf()),
            error: None,
        });
        Ok(())
    }

    fn push_error_extension(&mut self, dir: &Path, error: String) {
        eprintln!("extension load error in {}: {error}", dir.display());
        let id = dir
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("unknown")
            .to_string();
        self.extensions.push(LoadedExtension {
            manifest: ExtensionManifest {
                id,
                name: "Invalid extension".to_string(),
                version: String::new(),
                description: String::new(),
                runtime: "invalid".to_string(),
                entry: None,
                actions: Vec::new(),
                permissions: Vec::new(),
            },
            rules: Vec::new(),
            wasm: None,
            dir: Some(dir.to_path_buf()),
            error: Some(error),
        });
    }

    pub fn install_source(&mut self, source: &str, temp_root: &Path) -> Result<String, String> {
        let source = source.trim();
        if source.is_empty() {
            return Err("empty extension path or URL".to_string());
        }
        if source.starts_with("http://") || source.starts_with("https://") {
            let _ = fs::create_dir_all(temp_root);
            let stamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|value| value.as_nanos())
                .unwrap_or(0);
            let file = temp_root.join(format!("download-{}-{stamp}.bin", std::process::id()));
            let output = Command::new("curl")
                .args([
                    "-fsSL",
                    "--max-time",
                    "120",
                    "--connect-timeout",
                    "20",
                    "-o",
                ])
                .arg(&file)
                .arg(source)
                .output()
                .map_err(|error| format!("could not run curl: {error}"))?;
            if !output.status.success() {
                let stderr = String::from_utf8_lossy(&output.stderr);
                let _ = fs::remove_file(&file);
                return Err(format!("download failed: {}", stderr.trim()));
            }
            let result = self.install_archive_file(&file, temp_root);
            let _ = fs::remove_file(&file);
            return result;
        }
        let path = Path::new(source.strip_prefix("file://").unwrap_or(source));
        if path.is_dir() {
            self.install_dir(path)
        } else if path.is_file() {
            self.install_archive_file(path, temp_root)
        } else {
            Err(format!("extension source not found: {}", path.display()))
        }
    }

    fn install_archive_file(&mut self, archive: &Path, temp_root: &Path) -> Result<String, String> {
        let bytes = fs::read(archive).map_err(|error| format!("read archive: {error}"))?;
        let _ = fs::create_dir_all(temp_root);
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|value| value.as_nanos())
            .unwrap_or(0);
        let staging = temp_root.join(format!("extract-{}-{stamp}", std::process::id()));
        let _ = fs::remove_dir_all(&staging);
        fs::create_dir_all(&staging).map_err(|error| format!("create temp dir: {error}"))?;
        let result = if bytes.starts_with(b"PK") {
            let output = Command::new("unzip")
                .args(["-q", "-o"])
                .arg(archive)
                .arg("-d")
                .arg(&staging)
                .output()
                .map_err(|error| format!("could not run unzip: {error}"))?;
            if output.status.success() {
                Ok(())
            } else {
                Err(format!(
                    "unzip failed: {}",
                    String::from_utf8_lossy(&output.stderr).trim()
                ))
            }
        } else if bytes.starts_with(&[0x1f, 0x8b]) {
            let output = Command::new("tar")
                .args(["-xzf"])
                .arg(archive)
                .arg("-C")
                .arg(&staging)
                .output()
                .map_err(|error| format!("could not run tar: {error}"))?;
            if output.status.success() {
                Ok(())
            } else {
                Err(format!(
                    "tar failed: {}",
                    String::from_utf8_lossy(&output.stderr).trim()
                ))
            }
        } else {
            Err("unsupported archive format (expected .zip or .tar.gz)".to_string())
        };
        let final_result = result.and_then(|_| {
            let root = find_package_root(&staging)?;
            self.install_dir(&root)
        });
        let _ = fs::remove_dir_all(&staging);
        final_result
    }

    fn install_dir(&mut self, source: &Path) -> Result<String, String> {
        let (manifest, _compiled, _wasm) = read_extension_dir(source)?;
        let target = self.extensions_dir.join(&manifest.id);
        if target.exists() {
            return Err(format!(
                "extension `{}` is already installed; delete it first",
                manifest.id
            ));
        }
        let staging = self.extensions_dir.join(format!(
            ".installing-{}-{}",
            manifest.id,
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|value| value.as_nanos())
                .unwrap_or(0)
        ));
        let _ = fs::remove_dir_all(&staging);
        copy_dir_all(source, &staging).map_err(|error| format!("copy extension files: {error}"))?;
        if let Err(error) = fs::rename(&staging, &target) {
            let _ = fs::remove_dir_all(&staging);
            return Err(format!("install extension: {error}"));
        }
        self.reload();
        Ok(manifest.id)
    }

    pub fn remove_extension(&mut self, id: &str) -> Result<String, String> {
        let dir = self
            .extensions
            .iter()
            .find(|ext| ext.manifest.id == id)
            .and_then(|ext| ext.dir.clone())
            .ok_or_else(|| format!("extension `{id}` is not loaded"))?;
        let root = fs::canonicalize(&self.extensions_dir)
            .map_err(|error| format!("extensions directory: {error}"))?;
        let canonical =
            fs::canonicalize(&dir).map_err(|error| format!("extension path: {error}"))?;
        if !canonical.starts_with(&root) {
            return Err("refusing to remove extension outside extensions directory".to_string());
        }
        fs::remove_dir_all(&canonical).map_err(|error| format!("remove extension: {error}"))?;
        self.reload();
        Ok(id.to_string())
    }

    pub fn summaries(&self) -> Vec<ExtensionSummary> {
        self.extensions
            .iter()
            .map(|ext| ExtensionSummary {
                id: ext.manifest.id.clone(),
                name: ext.manifest.name.clone(),
                version: ext.manifest.version.clone(),
                description: ext.manifest.description.clone(),
                runtime: ext.manifest.runtime.clone(),
                actions: {
                    let mut actions: BTreeSet<String> =
                        ext.manifest.actions.iter().cloned().collect();
                    for rule in &ext.rules {
                        actions.insert(rule.action.clone());
                    }
                    actions.into_iter().collect()
                },
                permissions: ext.manifest.permissions.clone(),
                commands: ext
                    .rules
                    .iter()
                    .map(|rule| CommandSummary {
                        name: rule.command.clone(),
                        action: rule.action.clone(),
                        patterns: rule.patterns.iter().map(|p| p.source.clone()).collect(),
                    })
                    .collect(),
                error: ext.error.clone(),
            })
            .collect()
    }

    pub fn handle_text(&mut self, text: &str) -> Result<TurnResult, String> {
        let Some(matched) = find_match(&self.rules, text) else {
            return Ok(TurnResult {
                reply: "I don't know that command yet. Open Extensions to see available commands."
                    .to_string(),
                trace: None,
            });
        };
        if matched.approximate {
            let preview: String = text.trim().chars().take(120).collect();
            eprintln!(
                "approximate command match ({:.0}%): `{}` -> {}",
                matched.confidence * 100.0,
                preview,
                matched.action
            );
        }
        let arguments = render_arguments(&matched.arguments, &matched.captures)?;
        let arguments_value = Value::Object(
            arguments
                .into_iter()
                .collect::<serde_json::Map<String, Value>>(),
        );
        let result = if let Some(owner) = self.action_owners.get(&matched.action).cloned() {
            let Some(extension) = self
                .extensions
                .iter_mut()
                .find(|ext| ext.manifest.id == owner)
            else {
                return Ok(TurnResult {
                    reply: format!("Extension `{owner}` is not loaded."),
                    trace: None,
                });
            };
            let Some(wasm) = extension.wasm.as_mut() else {
                return Ok(TurnResult {
                    reply: format!("Extension `{owner}` has no WASM action module."),
                    trace: None,
                });
            };
            wasm.invoke(&matched.action, arguments_value.clone())
        } else {
            self.invoke_builtin(&matched.action, arguments_value.clone())
        };
        let trace = if matched.action.starts_with("system_") {
            None
        } else {
            Some(ActionTrace {
                name: matched.action.clone(),
                arguments: arguments_value.clone(),
                result: result.clone(),
            })
        };
        let reply = if result.ok {
            let data = result.data.clone().unwrap_or(Value::Null);
            match &matched.reply {
                Some(template) => render_reply(template, &data),
                None => format_builtin_reply(&matched.action, &data),
            }
        } else {
            match &result.error {
                Some(error) => format!("{} failed: {}", matched.action, error.message),
                None => format!("{} failed.", matched.action),
            }
        };
        Ok(TurnResult { reply, trace })
    }

    fn invoke_builtin(&mut self, action: &str, arguments: Value) -> ToolResult {
        let result: Result<Value, ToolError> = match action {
            "timers_create" => parse_tool_args("timers_create", arguments)
                .and_then(|args: TimerCreateArgs| lock(&self.timers).create(args)),
            "timers_list" => parse_tool_args::<EmptyArgs>("timers_list", arguments)
                .and_then(|_| lock(&self.timers).list()),
            "timers_get" => parse_tool_args("timers_get", arguments)
                .and_then(|args: TimerIdArgs| lock(&self.timers).get(args)),
            "timers_cancel" => parse_tool_args("timers_cancel", arguments)
                .and_then(|args: TimerIdArgs| lock(&self.timers).cancel(args)),
            "notes_create" => parse_tool_args("notes_create", arguments)
                .and_then(|args: NotesCreateArgs| lock(&self.notes).create(args)),
            "notes_list" => parse_tool_args("notes_list", arguments)
                .and_then(|args: NotesListArgs| lock(&self.notes).list(args)),
            "notes_search" => parse_tool_args("notes_search", arguments)
                .and_then(|args: NotesSearchArgs| lock(&self.notes).search(args)),
            "notes_get" => parse_tool_args("notes_get", arguments)
                .and_then(|args: NotesGetArgs| lock(&self.notes).get(args)),
            "notes_append" => parse_tool_args("notes_append", arguments)
                .and_then(|args: NotesAppendArgs| lock(&self.notes).append(args)),
            "notes_append_latest" => match arguments
                .get("body")
                .and_then(Value::as_str)
                .filter(|text| !text.trim().is_empty())
                .map(str::to_string)
            {
                Some(body) => {
                    let list = lock(&self.notes).list(NotesListArgs { limit: Some(1) });
                    match list {
                        Ok(data) => {
                            let Some(id) = data
                                .get("notes")
                                .and_then(Value::as_array)
                                .and_then(|notes| notes.first())
                                .and_then(|note| note.get("id"))
                                .and_then(Value::as_str)
                                .map(str::to_string)
                            else {
                                return ToolResult::failure(
                                    ToolError::new(
                                        ErrorCode::NotFound,
                                        "there are no notes in Jolla Notes.",
                                    )
                                    .with_hint("tell the user there are no notes yet."),
                                );
                            };
                            lock(&self.notes).append(NotesAppendArgs { id, body })
                        }
                        Err(error) => Err(error),
                    }
                }
                None => Err(ToolError::new(
                    ErrorCode::InvalidArgument,
                    "missing `body` for notes_append_latest.",
                )
                .with_field("body")),
            },
            "notes_read_latest" => {
                let list = lock(&self.notes).list(NotesListArgs { limit: None });
                match list {
                    Ok(data) => {
                        let Some(id) = data
                            .get("notes")
                            .and_then(Value::as_array)
                            .and_then(|notes| notes.first())
                            .and_then(|note| note.get("id"))
                            .and_then(Value::as_str)
                            .map(str::to_string)
                        else {
                            return ToolResult::failure(
                                ToolError::new(
                                    ErrorCode::NotFound,
                                    "there are no notes in Jolla Notes.",
                                )
                                .with_hint("tell the user there are no notes yet."),
                            );
                        };
                        lock(&self.notes).get(NotesGetArgs { id })
                    }
                    Err(error) => Err(error),
                }
            }
            "system_time" => local_date("+%H:%M")
                .map(|time| json!({"time": time}))
                .ok_or_else(|| {
                    ToolError::new(ErrorCode::Unavailable, "could not read current time.")
                }),
            "system_date" => local_date("+%Y-%m-%d")
                .map(|date| json!({"date": date}))
                .ok_or_else(|| {
                    ToolError::new(ErrorCode::Unavailable, "could not read current date.")
                }),
            "system_reply" => arguments
                .get("text")
                .and_then(Value::as_str)
                .map(|text| json!({"text": text}))
                .ok_or_else(|| {
                    ToolError::new(
                        ErrorCode::InvalidArgument,
                        "missing `text` for system_reply.",
                    )
                    .with_field("text")
                }),
            other => Err(ToolError::new(
                ErrorCode::NotFound,
                format!("unknown built-in action `{other}`."),
            )),
        };
        match result {
            Ok(data) => ToolResult::success(data),
            Err(error) => ToolResult::failure(error),
        }
    }
}

const BUILTIN_SEED_GENERATION: &str = "builtin-rules-2";

fn seed_builtin_extensions(extensions_dir: &Path) {
    // Migrate release 65/66 monolithic core-en to the split built-ins once.
    let legacy_marker = extensions_dir.join(".core-en.seeded");
    let legacy_dir = extensions_dir.join("core-en");
    if legacy_marker.exists() && legacy_dir.exists() {
        let _ = fs::remove_dir_all(&legacy_dir);
    }
    let _ = fs::remove_file(&legacy_marker);

    let marker = extensions_dir.join(".builtin-extensions.seeded");
    let previous = fs::read_to_string(&marker).ok();
    match previous {
        None => {
            // First run: seed every built-in as a normal extension package.
            let _ = fs::create_dir_all(extensions_dir);
            for package in BUILTIN_PACKAGES {
                let dir = extensions_dir.join(package.id);
                if !dir.exists() && fs::create_dir_all(&dir).is_ok() {
                    let _ = fs::write(dir.join("extension.toml"), package.manifest);
                    let _ = fs::write(dir.join("commands.en.toml"), package.commands);
                }
            }
            let _ = fs::write(&marker, BUILTIN_SEED_GENERATION);
        }
        Some(text) if text.trim() == BUILTIN_SEED_GENERATION => {}
        Some(_) => {
            // Upgrade bundled rules only for built-in packages that still exist;
            // user-deleted built-ins stay deleted, and downloaded extensions are untouched.
            for package in BUILTIN_PACKAGES {
                let dir = extensions_dir.join(package.id);
                if dir.is_dir() {
                    let _ = fs::write(dir.join("extension.toml"), package.manifest);
                    let _ = fs::write(dir.join("commands.en.toml"), package.commands);
                }
            }
            let _ = fs::write(&marker, BUILTIN_SEED_GENERATION);
        }
    }
}

fn read_extension_dir(
    dir: &Path,
) -> Result<
    (
        ExtensionManifest,
        Vec<rules::CompiledRule>,
        Option<WasmExtension>,
    ),
    String,
> {
    let manifest_path = dir.join("extension.toml");
    let manifest_text = fs::read_to_string(&manifest_path)
        .map_err(|error| format!("could not read {}: {error}", manifest_path.display()))?;
    let manifest: ExtensionManifest = toml::from_str(&manifest_text)
        .map_err(|error| format!("invalid extension.toml: {error}"))?;
    if !is_safe_id(&manifest.id) {
        return Err(format!("invalid extension id `{}`", manifest.id));
    }
    let mut wasm = None;
    if let Some(entry) = &manifest.entry {
        let relative = Path::new(entry);
        if relative.is_absolute()
            || relative
                .components()
                .any(|component| !matches!(component, std::path::Component::Normal(_)))
        {
            return Err(format!("invalid wasm entry `{entry}`"));
        }
        let module = WasmExtension::load(&dir.join(relative))
            .map_err(|error| format!("could not load `{entry}`: {error}"))?;
        wasm = Some(module);
    }
    let rules_path = dir.join("commands.en.toml");
    let commands = if rules_path.exists() {
        let text = fs::read_to_string(&rules_path)
            .map_err(|error| format!("read commands.en.toml: {error}"))?;
        let pack: RulePack =
            toml::from_str(&text).map_err(|error| format!("parse commands.en.toml: {error}"))?;
        pack.commands
    } else {
        Vec::new()
    };
    let compiled = compile_commands(&manifest.id, &commands)?;
    Ok((manifest, compiled, wasm))
}

fn is_safe_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

fn find_package_root(staging: &Path) -> Result<PathBuf, String> {
    if staging.join("extension.toml").is_file() {
        return Ok(staging.to_path_buf());
    }
    let mut candidates = Vec::new();
    if let Ok(entries) = fs::read_dir(staging) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() && path.join("extension.toml").is_file() {
                candidates.push(path);
            }
        }
    }
    if candidates.len() == 1 {
        Ok(candidates.remove(0))
    } else {
        Err(
            "archive must contain extension.toml at root or inside one top-level directory"
                .to_string(),
        )
    }
}

fn copy_dir_all(src: &Path, dst: &Path) -> io::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        let target = dst.join(entry.file_name());
        if file_type.is_dir() {
            copy_dir_all(&entry.path(), &target)?;
        } else if file_type.is_file() {
            fs::copy(entry.path(), target)?;
        } else {
            return Err(io::Error::other(format!(
                "unsupported entry in extension package: {}",
                entry.path().display()
            )));
        }
    }
    Ok(())
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn is_builtin_action(action: &str) -> bool {
    matches!(
        action,
        "timers_create"
            | "timers_list"
            | "timers_get"
            | "timers_cancel"
            | "notes_create"
            | "notes_list"
            | "notes_search"
            | "notes_get"
            | "notes_append"
            | "notes_append_latest"
            | "notes_read_latest"
            | "system_time"
            | "system_date"
            | "system_reply"
    )
}

fn is_known_action(manifest: &ExtensionManifest, action: &str) -> bool {
    is_builtin_action(action) || manifest.actions.iter().any(|item| item == action)
}

fn local_date(format: &str) -> Option<String> {
    let output = Command::new("date").arg(format).output().ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8(output.stdout).ok()?.trim().to_string();
    if text.is_empty() {
        None
    } else {
        Some(text)
    }
}

fn format_builtin_reply(action: &str, data: &Value) -> String {
    match action {
        "timers_list" => {
            let timers = data
                .get("timers")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            if timers.is_empty() {
                "No active timers.".to_string()
            } else {
                timers
                    .iter()
                    .map(|timer| {
                        format!(
                            "- {} — {} s (id {})",
                            timer.get("title").and_then(Value::as_str).unwrap_or(""),
                            timer
                                .get("duration_seconds")
                                .and_then(Value::as_u64)
                                .unwrap_or(0),
                            timer.get("id").and_then(Value::as_str).unwrap_or("")
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            }
        }
        "timers_get" => data
            .get("timer")
            .map(|timer| {
                format!(
                    "{} — {} s (id {})",
                    timer.get("title").and_then(Value::as_str).unwrap_or(""),
                    timer
                        .get("duration_seconds")
                        .and_then(Value::as_u64)
                        .unwrap_or(0),
                    timer.get("id").and_then(Value::as_str).unwrap_or("")
                )
            })
            .unwrap_or_else(|| "Timer not found.".to_string()),
        "timers_cancel" => format!(
            "Timer {} cancelled.",
            data.get("id").and_then(Value::as_str).unwrap_or("")
        ),
        "notes_create" => format!(
            "Note created (id {}).",
            data.get("note")
                .and_then(|note| note.get("id"))
                .and_then(Value::as_str)
                .unwrap_or("?")
        ),
        "notes_list" => {
            let notes = data
                .get("notes")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            if notes.is_empty() {
                "No notes in Jolla Notes.".to_string()
            } else {
                notes
                    .iter()
                    .map(|note| {
                        format!(
                            "- [{}] {}",
                            note.get("id").and_then(Value::as_str).unwrap_or(""),
                            note.get("title").and_then(Value::as_str).unwrap_or("")
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            }
        }
        "notes_search" => {
            let matches = data
                .get("matches")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            if matches.is_empty() {
                "No matching notes.".to_string()
            } else {
                matches
                    .iter()
                    .map(|note| {
                        format!(
                            "- [{}] {}: {}",
                            note.get("id").and_then(Value::as_str).unwrap_or(""),
                            note.get("title").and_then(Value::as_str).unwrap_or(""),
                            note.get("snippet").and_then(Value::as_str).unwrap_or("")
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            }
        }
        "notes_get" | "notes_read_latest" => data
            .get("note")
            .and_then(|note| note.get("body"))
            .and_then(Value::as_str)
            .unwrap_or("Note not found.")
            .to_string(),
        "notes_append" | "notes_append_latest" => format!(
            "Note {} updated.",
            data.get("note")
                .and_then(|note| note.get("id"))
                .and_then(Value::as_str)
                .unwrap_or("?")
        ),
        _ => match data.get("text").and_then(Value::as_str) {
            Some(text) => text.to_string(),
            None => "Done.".to_string(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn test_runtime(dir: &Path) -> ExtensionRuntime {
        let timers = Arc::new(Mutex::new(TimerStore::new()));
        let notes = Arc::new(Mutex::new(
            NotesStore::open(dir.join("notes.sqlite")).unwrap(),
        ));
        ExtensionRuntime::load(timers, notes, &dir.join("extensions"))
    }

    #[test]
    fn builtin_rules_create_and_read_notes() {
        let dir = tempdir().unwrap();
        let mut runtime = test_runtime(dir.path());
        let created = runtime
            .handle_text("write a note to buy the bread in the shop.")
            .unwrap();
        assert_eq!(created.reply, "Note created (id 1).");
        let result = runtime.handle_text("read last note").unwrap();
        assert_eq!(result.reply, "buy the bread in the shop");
        let second = runtime
            .handle_text("write a note to buy the bread and chips")
            .unwrap();
        assert_eq!(second.reply, "Note created (id 2).");
        let latest = runtime.handle_text("read last note").unwrap();
        assert_eq!(latest.reply, "buy the bread and chips");
    }

    #[test]
    fn builtin_rules_timers_and_time() {
        let dir = tempdir().unwrap();
        let mut runtime = test_runtime(dir.path());
        let timer = runtime.handle_text("set a timer for 5 seconds.").unwrap();
        assert!(timer.reply.contains("Timer set: Timer (5 s, id t1)"));
        let named = runtime
            .handle_text("start a timer for 10 minutes to boil water")
            .unwrap();
        assert!(named.reply.contains("Timer set: boil water (600 s, id t2)"));
        let time = runtime.handle_text("what time is it?").unwrap();
        assert!(time.reply.starts_with("It is "));
        let delete = runtime.handle_text("delete the last note").unwrap();
        assert!(delete.reply.contains("not supported"));
    }

    #[test]
    fn builtin_is_uniform_extension_and_can_be_deleted() {
        let dir = tempdir().unwrap();
        let mut runtime = test_runtime(dir.path());
        for id in ["timers", "notes", "time"] {
            let summary = runtime
                .summaries()
                .into_iter()
                .find(|item| item.id == id)
                .unwrap_or_else(|| panic!("{id} seeded as normal extension"));
            assert_eq!(summary.runtime, "rules");
            assert!(summary.error.is_none());
            assert!(!summary.commands.is_empty());
            assert!(!summary.actions.is_empty());
            assert!(dir
                .path()
                .join("extensions")
                .join(id)
                .join("extension.toml")
                .is_file());
        }
        runtime.remove_extension("time").unwrap();
        let missing = runtime.handle_text("what time is it?").unwrap();
        assert!(missing.reply.contains("don't know"));
        // Other built-ins remain independent.
        let notes = runtime.handle_text("notes").unwrap();
        assert!(!notes.reply.contains("don't know"));
        // Marker prevents reseeding after user deletion.
        let reloaded = test_runtime(dir.path());
        assert!(!reloaded.summaries().iter().any(|item| item.id == "time"));
        assert!(reloaded.summaries().iter().any(|item| item.id == "notes"));
        assert!(reloaded.summaries().iter().any(|item| item.id == "timers"));
    }

    #[test]
    fn installs_and_removes_extension_from_directory() {
        let dir = tempdir().unwrap();
        let mut runtime = test_runtime(dir.path());
        let source = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/wasm-extension-example/package");
        let id = runtime
            .install_source(source.to_str().unwrap(), &dir.path().join("tmp"))
            .unwrap();
        assert_eq!(id, "hello-example");
        assert!(runtime
            .summaries()
            .iter()
            .any(|item| item.id == "hello-example"));
        assert_eq!(
            runtime.handle_text("greet Bob").unwrap().reply,
            "Hello, Bob!"
        );
        runtime.remove_extension("hello-example").unwrap();
        assert!(!runtime
            .summaries()
            .iter()
            .any(|item| item.id == "hello-example"));
        assert!(runtime
            .handle_text("greet Bob")
            .unwrap()
            .reply
            .contains("don't know"));
    }

    #[test]
    fn installs_extension_from_zip_archive() {
        let dir = tempdir().unwrap();
        let mut runtime = test_runtime(dir.path());
        let archive = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/wasm-extension-example/hello-example.zip");
        let id = runtime
            .install_source(archive.to_str().unwrap(), &dir.path().join("tmp"))
            .unwrap();
        assert_eq!(id, "hello-example");
        assert_eq!(
            runtime.handle_text("say hello to Ana").unwrap().reply,
            "Hello, Ana!"
        );
    }

    #[test]
    fn loads_external_wsm_extension_and_rules() {
        let dir = tempdir().unwrap();
        let ext_root = dir.path().join("extensions");
        let source = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/wasm-extension-example/package");
        let target = ext_root.join("hello-example");
        fs::create_dir_all(&target).unwrap();
        for name in ["extension.toml", "commands.en.toml", "extension.wasm"] {
            fs::copy(source.join(name), target.join(name)).unwrap();
        }
        let mut runtime = test_runtime(dir.path());
        let summary = runtime
            .summaries()
            .into_iter()
            .find(|item| item.id == "hello-example")
            .expect("example extension loaded");
        assert!(summary.error.is_none(), "{:?}", summary.error);
        let result = runtime.handle_text("say hello to Alice").unwrap();
        assert_eq!(result.reply, "Hello, Alice!");
        let result = runtime.handle_text("hello").unwrap();
        assert_eq!(result.reply, "Hello, world!");
    }

    #[test]
    fn builtin_rules_append_and_extend_notes_with_typos() {
        let dir = tempdir().unwrap();
        let mut runtime = test_runtime(dir.path());
        let created = runtime.handle_text("write a note to buy bread").unwrap();
        assert_eq!(created.reply, "Note created (id 1).");

        let appended = runtime.handle_text("add milk to the last note").unwrap();
        assert!(appended.reply.contains("Note 1 updated."), "{appended:?}");
        let read = runtime.handle_text("read my last note").unwrap();
        assert_eq!(read.reply, "buy bread\nmilk");

        let extended = runtime
            .handle_text("extend an last node with butter")
            .unwrap();
        assert!(extended.reply.contains("Note 1 updated."), "{extended:?}");
        let body = runtime.handle_text("read last node").unwrap().reply;
        assert!(body.contains("butter"), "{body}");

        let by_id = runtime.handle_text("add eggs to note 1").unwrap();
        assert!(by_id.reply.contains("Note 1 updated."), "{by_id:?}");
        let extended_by_id = runtime.handle_text("extend note 1 with cheese").unwrap();
        assert!(
            extended_by_id.reply.contains("Note 1 updated."),
            "{extended_by_id:?}"
        );
        let final_body = runtime.handle_text("read note 1").unwrap().reply;
        assert!(final_body.contains("cheese"), "{final_body}");

        let searched = runtime.handle_text("search notes for bread").unwrap();
        assert!(searched.reply.contains("buy bread"), "{searched:?}");
        let found = runtime.handle_text("find note cheese").unwrap();
        assert!(found.reply.contains("buy bread"), "{found:?}");

        let line = runtime
            .handle_text("add a line to the last note: mustard")
            .unwrap();
        assert!(line.reply.contains("Note 1 updated."), "{line:?}");
        let body = runtime.handle_text("read last note").unwrap().reply;
        assert!(body.contains("mustard"), "{body}");
    }

    #[test]
    fn builtin_seed_upgrade_refreshes_existing_packages_only() {
        let dir = tempdir().unwrap();
        let extensions = dir.path().join("extensions");
        fs::create_dir_all(extensions.join("notes")).unwrap();
        fs::write(extensions.join("notes/extension.toml"), "old").unwrap();
        fs::write(extensions.join("notes/commands.en.toml"), "old").unwrap();
        fs::write(extensions.join(".builtin-extensions.seeded"), "seeded").unwrap();
        seed_builtin_extensions(&extensions);
        let upgraded = fs::read_to_string(extensions.join("notes/commands.en.toml")).unwrap();
        assert!(upgraded.contains("note_append_latest"));
        assert!(!extensions.join("time").exists());
        assert!(!extensions.join("timers").exists());
    }
}
