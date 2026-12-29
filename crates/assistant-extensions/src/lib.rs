//! Shared English command-rule parser and extension action runtime.
//!
//! The host compiles declarative rules from the built-in extension and optional
//! external extension packages, matches user text in one pass, validates the
//! bound arguments, and invokes either a built-in host action or an optional
//! WASM extension action binary. No LLM or MCP tool-calling prompt is involved.

mod rules;
mod wasm;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

use assistant_capabilities::{
    EmptyArgs, NotesAppendArgs, NotesCreateArgs, NotesGetArgs, NotesListArgs, NotesSearchArgs,
    NotesStore, TimerCreateArgs, TimerIdArgs, TimerStore,
};
use assistant_contract::{parse_tool_args, ErrorCode, ToolError, ToolResult};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::rules::{compile_commands, find_match, render_arguments, render_reply, RulePack};
use crate::wasm::WasmExtension;

const BUILTIN_MANIFEST: &str = r#"
id = "core-en"
name = "Core English Commands"
version = "0.1.0"
description = "Built-in English command rules for timers, notes, time/date and unsupported replies."
runtime = "builtin"
actions = ["timers_create", "timers_list", "timers_get", "timers_cancel", "notes_create", "notes_list", "notes_search", "notes_get", "notes_append", "notes_read_latest", "system_time", "system_date", "system_reply"]
permissions = []
"#;

const BUILTIN_RULES: &str = include_str!("../rules/en-core.toml");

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
    error: Option<String>,
}

pub struct ExtensionRuntime {
    timers: Arc<Mutex<TimerStore>>,
    notes: Arc<Mutex<NotesStore>>,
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
        let mut runtime = Self {
            timers,
            notes,
            rules: Vec::new(),
            extensions: Vec::new(),
            action_owners: BTreeMap::new(),
        };
        runtime.load_builtin();
        runtime.load_external(extensions_dir);
        runtime
    }

    fn load_builtin(&mut self) {
        let manifest: ExtensionManifest =
            toml::from_str(BUILTIN_MANIFEST).expect("built-in extension manifest must be valid");
        let pack: RulePack = match toml::from_str(BUILTIN_RULES) {
            Ok(pack) => pack,
            Err(error) => {
                self.extensions.push(LoadedExtension {
                    manifest,
                    rules: Vec::new(),
                    wasm: None,
                    error: Some(format!("invalid built-in rules: {error}")),
                });
                return;
            }
        };
        let compiled = match compile_commands(&manifest.id, &pack.commands) {
            Ok(rules) => rules,
            Err(error) => {
                self.extensions.push(LoadedExtension {
                    manifest,
                    rules: Vec::new(),
                    wasm: None,
                    error: Some(error),
                });
                return;
            }
        };
        self.rules.extend(compiled.clone());
        self.extensions.push(LoadedExtension {
            manifest,
            rules: compiled,
            wasm: None,
            error: None,
        });
    }

    fn load_external(&mut self, extensions_dir: &Path) {
        let Ok(entries) = fs::read_dir(extensions_dir) else {
            return;
        };
        let mut paths: Vec<PathBuf> = entries
            .filter_map(|entry| entry.ok().map(|item| item.path()))
            .filter(|path| path.is_dir())
            .collect();
        paths.sort();
        for dir in paths {
            self.load_extension_dir(&dir);
        }
    }

    fn load_extension_dir(&mut self, dir: &Path) {
        let manifest_path = dir.join("extension.toml");
        let manifest_text = match fs::read_to_string(&manifest_path) {
            Ok(text) => text,
            Err(error) => {
                self.push_error_extension(
                    dir,
                    format!("could not read {}: {error}", manifest_path.display()),
                );
                return;
            }
        };
        let manifest: ExtensionManifest = match toml::from_str(&manifest_text) {
            Ok(manifest) => manifest,
            Err(error) => {
                self.push_error_extension(dir, format!("invalid extension.toml: {error}"));
                return;
            }
        };
        if self
            .extensions
            .iter()
            .any(|ext| ext.manifest.id == manifest.id)
        {
            self.push_error_extension(dir, format!("duplicate extension id `{}`", manifest.id));
            return;
        }
        let mut wasm = None;
        if let Some(entry) = &manifest.entry {
            let relative = Path::new(entry);
            if relative.is_absolute()
                || relative
                    .components()
                    .any(|component| !matches!(component, std::path::Component::Normal(_)))
            {
                self.push_error_extension(dir, format!("invalid wasm entry `{entry}`"));
                return;
            }
            match WasmExtension::load(&dir.join(relative)) {
                Ok(module) => wasm = Some(module),
                Err(error) => {
                    self.push_error_extension(dir, format!("could not load `{entry}`: {error}"));
                    return;
                }
            }
        }
        let rules_path = dir.join("commands.en.toml");
        let commands = if rules_path.exists() {
            match fs::read_to_string(&rules_path)
                .map_err(|error| format!("read commands.en.toml: {error}"))
                .and_then(|text| {
                    toml::from_str::<RulePack>(&text)
                        .map_err(|error| format!("parse commands.en.toml: {error}"))
                }) {
                Ok(pack) => pack.commands,
                Err(error) => {
                    self.push_error_extension(dir, error);
                    return;
                }
            }
        } else {
            Vec::new()
        };
        let compiled = match compile_commands(&manifest.id, &commands) {
            Ok(rules) => rules,
            Err(error) => {
                self.push_error_extension(dir, error);
                return;
            }
        };
        for command in &compiled {
            if !is_known_action(&manifest, &command.action) {
                self.push_error_extension(
                    dir,
                    format!(
                        "command `{}` references unknown action `{}`",
                        command.command, command.action
                    ),
                );
                return;
            }
        }
        for action in &manifest.actions {
            if action.starts_with("system_") || is_builtin_action(action) {
                self.push_error_extension(
                    dir,
                    format!("extension action `{action}` conflicts with a built-in action"),
                );
                return;
            }
            self.action_owners
                .insert(action.clone(), manifest.id.clone());
        }
        self.rules.extend(compiled.clone());
        self.extensions.push(LoadedExtension {
            manifest,
            rules: compiled,
            wasm,
            error: None,
        });
    }

    fn push_error_extension(&mut self, dir: &Path, error: String) {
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
            error: Some(error),
        });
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
                actions: ext.manifest.actions.clone(),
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
        "notes_append" => format!(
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
}
