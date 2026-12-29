use std::collections::HashSet;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use anyhow::{bail, Context, Result};
use assistant_capabilities::{HostCapabilities, NotesStore, TimedBackend, TimerStore};
use assistant_contract::{
    host_architecture, inspect_package, InstallRegistry, InstalledPackage, Manifest,
    PackageInspection, Runtime, Severity, ToolResult,
};
use assistant_core::{
    AutoConfirm, ConfirmationHandler, ConfirmationRequest, Core, Model, ModelAction, ModelContext,
    ModelError, PluginRegistry, TranscriptItem,
};
#[cfg(feature = "embedded-llama")]
use assistant_llm::{EmbeddedLlamaConfig, EmbeddedLlamaModel};
use assistant_llm::{OpenAiLocalConfig, OpenAiLocalModel};
use assistant_native::{NativePlugin, NativePluginConfig};
use assistant_plugins::{BuiltinTool, NotesPlugin, TimersPlugin};
use assistant_wasm::{WasmPlugin, WasmPluginConfig};
use clap::{Parser, ValueEnum};
use serde_json::{json, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
enum TimerBackendArg {
    Auto,
    Memory,
    Timed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TimerBackendKind {
    Memory,
    Timed,
}

impl TimerBackendArg {
    fn resolve(self, on_sailfish: bool) -> TimerBackendKind {
        match self {
            TimerBackendArg::Auto => {
                if on_sailfish {
                    TimerBackendKind::Timed
                } else {
                    TimerBackendKind::Memory
                }
            }
            TimerBackendArg::Memory => TimerBackendKind::Memory,
            TimerBackendArg::Timed => TimerBackendKind::Timed,
        }
    }
}

impl TimerBackendKind {
    const fn as_str(self) -> &'static str {
        match self {
            TimerBackendKind::Memory => "memory",
            TimerBackendKind::Timed => "timed",
        }
    }
}

#[derive(Parser, Debug)]
#[command(about = "Text-first PC prototype for Sailfish Assistant")]
struct Args {
    /// Directory for plain-text notes (created if missing; default: notes-data, on Sailfish ~/Documents/AssistantNotes)
    #[arg(long)]
    notes_dir: Option<PathBuf>,
    /// Run the scripted demo and exit
    #[arg(long)]
    demo: bool,
    /// Model name for a local OpenAI-compatible server (e.g. llama.cpp server / Ollama)
    #[arg(long)]
    llm_model: Option<String>,
    /// Local OpenAI-compatible base URL (loopback only; default http://127.0.0.1:8080/v1)
    #[arg(long)]
    llm_url: Option<String>,
    /// Install a WASM plugin package directory at startup (repeatable)
    #[arg(long = "install-package", value_name = "DIR")]
    install_packages: Vec<PathBuf>,
    /// Grant all requested permissions for --install-package packages without prompting
    #[arg(long)]
    yes: bool,
    /// Directory for persisted transcript.json, audit.json and packages.json
    /// (default on Sailfish: ~/.local/share/sailfish-assistant; PC default: off)
    #[arg(long)]
    state_dir: Option<PathBuf>,
    /// List persisted package installs from --state-dir and exit
    #[arg(long)]
    list_packages: bool,
    /// Remove a persisted package record from --state-dir (repeatable)
    #[arg(long = "uninstall-package", value_name = "ID")]
    uninstall_packages: Vec<String>,
    /// Timer backend: `auto` (default: timed on Sailfish, memory on PC), `memory`, or `timed`
    #[arg(long, value_enum, default_value_t = TimerBackendArg::Auto)]
    timer_backend: TimerBackendArg,
    /// Application id used for Sailfish timed events (must not contain hyphens)
    #[arg(long, default_value = "sailfish_assistant")]
    timed_app_id: String,
    /// Local GGUF model path for embedded llama.cpp inference (requires --features embedded-llama)
    #[arg(long)]
    llama_model: Option<PathBuf>,
    /// Context size for embedded llama.cpp (default 4096)
    #[arg(long)]
    llama_n_ctx: Option<u32>,
    /// Max generated tokens per model call for embedded llama.cpp (default 256)
    #[arg(long)]
    llama_max_tokens: Option<u32>,
    /// Threads for embedded llama.cpp (default runtime default)
    #[arg(long)]
    llama_threads: Option<i32>,
}

fn main() -> Result<()> {
    let args = Args::parse();
    let home_dir = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/home/defaultuser"));
    let on_sailfish = Path::new("/etc/sailfish-release").exists();
    let notes_dir = args.notes_dir.clone().unwrap_or_else(|| {
        if on_sailfish {
            home_dir.join("Documents/AssistantNotes")
        } else {
            PathBuf::from("notes-data")
        }
    });
    let timer_backend = args.timer_backend.resolve(on_sailfish);
    let state_dir = args.state_dir.clone().or_else(|| {
        if on_sailfish {
            Some(home_dir.join(".local/share/sailfish-assistant"))
        } else {
            None
        }
    });
    let registry_path = state_dir.as_ref().map(|dir| dir.join("packages.json"));
    let mut install_registry = match &registry_path {
        Some(path) => InstallRegistry::load(path)?,
        None => InstallRegistry::default(),
    };

    if !args.uninstall_packages.is_empty() && registry_path.is_none() {
        bail!("--uninstall-package requires --state-dir");
    }
    for id in &args.uninstall_packages {
        if install_registry.remove(id) {
            println!("Uninstalled package `{id}`");
        } else {
            println!("Package `{id}` is not installed");
        }
    }
    if args.list_packages {
        if registry_path.is_none() {
            bail!("--list-packages requires --state-dir");
        }
        if let Some(path) = &registry_path {
            if !args.uninstall_packages.is_empty() {
                install_registry.save(path)?;
            }
        }
        print_installed_packages(&install_registry);
        return Ok(());
    }
    if let Some(path) = &registry_path {
        // Persist uninstall changes before loading any packages.
        if !args.uninstall_packages.is_empty() {
            install_registry.save(path)?;
        }
    }

    let timers_store = Arc::new(Mutex::new(match timer_backend {
        TimerBackendKind::Memory => TimerStore::new(),
        TimerBackendKind::Timed => {
            TimerStore::with_backend(Box::new(TimedBackend::new(args.timed_app_id.clone())))
        }
    }));
    let notes_store = Arc::new(Mutex::new(NotesStore::open(&notes_dir)?));
    let capabilities = Arc::new(Mutex::new(HostCapabilities::from_parts(
        timers_store.clone(),
        notes_store.clone(),
    )));
    let mut registry = PluginRegistry::new();
    registry.register_with_all_permissions(Box::new(TimersPlugin::from_store(timers_store)))?;
    registry.register_with_all_permissions(Box::new(NotesPlugin::from_store(notes_store)))?;

    // Inspect new packages first so their ids can replace persisted records.
    let mut new_packages = Vec::new();
    let mut new_ids = HashSet::new();
    for package_dir in &args.install_packages {
        let inspection = inspect_package(package_dir, host_architecture(), None)?;
        new_ids.insert(inspection.metadata.manifest.id.clone());
        new_packages.push((package_dir.clone(), inspection));
    }

    for installed in install_registry.packages.clone() {
        if new_ids.contains(&installed.id) {
            continue;
        }
        if let Err(error) = load_installed_package(&mut registry, &installed, capabilities.clone())
        {
            eprintln!(
                "warning: skipping installed package `{}`: {error}",
                installed.id
            );
        }
    }

    for (package_dir, inspection) in new_packages {
        let installed = install_package(
            &mut registry,
            &package_dir,
            inspection,
            capabilities.clone(),
            args.yes,
        )?;
        install_registry.upsert(installed);
    }
    if let Some(path) = &registry_path {
        install_registry.save(path)?;
    }

    let mut core = Core::new(registry);
    if let Some(state_dir) = &state_dir {
        core = core.with_persistence(state_dir)?;
    }

    if args.demo {
        let mut model = DevModel;
        let mut confirmation = AutoConfirm::new(true);
        for input in DEMO_INPUTS {
            println!("> {input}");
            let reply = core.handle_user_message(&mut model, input, &mut confirmation)?;
            println!("Assistant: {reply}\n");
        }
        return Ok(());
    }

    let mut model: Box<dyn Model> = if let Some(model_path) = args.llama_model.clone() {
        #[cfg(feature = "embedded-llama")]
        {
            let mut config = EmbeddedLlamaConfig::new(model_path);
            if let Some(n_ctx) = args.llama_n_ctx {
                config.n_ctx = n_ctx;
            }
            if let Some(max_tokens) = args.llama_max_tokens {
                config.max_tokens = max_tokens;
            }
            config.n_threads = args.llama_threads;
            let llm = EmbeddedLlamaModel::new(config)?;
            println!(
                "Sailfish Assistant prototype (embedded llama.cpp: {})",
                llm.config().model_path.display()
            );
            Box::new(llm)
        }
        #[cfg(not(feature = "embedded-llama"))]
        {
            let _ = model_path;
            bail!("--llama-model requires building with `--features embedded-llama`");
        }
    } else if let Some(model_name) = args.llm_model.clone() {
        let mut config = OpenAiLocalConfig::new(model_name);
        if let Some(base_url) = args.llm_url.clone() {
            config.base_url = base_url;
        }
        let llm = OpenAiLocalModel::new(config)?;
        println!(
            "Sailfish Assistant prototype (local LLM: {} at {})",
            llm.config().model,
            llm.config().base_url
        );
        Box::new(llm)
    } else {
        println!(
            "Sailfish Assistant prototype (dev text model — pass --llm-model or --llama-model to use a local LLM)"
        );
        print_usage();
        Box::new(DevModel)
    };
    println!("Notes directory: {}", notes_dir.display());
    println!(
        "Timer backend: {} · state dir: {}",
        timer_backend.as_str(),
        state_dir
            .as_ref()
            .map(|dir| dir.display().to_string())
            .unwrap_or_else(|| "(session only)".to_string())
    );
    let mut confirmation = StdinConfirmation;
    loop {
        print!("> ");
        io::stdout().flush()?;
        let mut line = String::new();
        if io::stdin().read_line(&mut line)? == 0 {
            break;
        }
        let input = line.trim();
        if input.is_empty() {
            continue;
        }
        if input.eq_ignore_ascii_case("exit") || input.eq_ignore_ascii_case("quit") {
            break;
        }
        if input.eq_ignore_ascii_case("audit") {
            for event in core.audit() {
                println!("{event:?}");
            }
            continue;
        }
        match core.handle_user_message(model.as_mut(), input, &mut confirmation) {
            Ok(reply) => println!("Assistant: {reply}\n"),
            Err(error) => println!("Error: {error}\n"),
        }
    }
    Ok(())
}

fn install_package(
    registry: &mut PluginRegistry,
    package_dir: &Path,
    inspection: PackageInspection,
    capabilities: Arc<Mutex<HostCapabilities>>,
    auto_yes: bool,
) -> Result<InstalledPackage> {
    let plugin_id = inspection.metadata.manifest.id.clone();
    println!("Package `{plugin_id}`:");
    println!("  {}", inspection.badge);
    println!("  hash: {}", inspection.package_hash);
    print_diagnostics(&inspection);
    if !inspection.lint_ok {
        bail!(
            "package `{}` failed mcp-lint validation; not installed",
            package_dir.display()
        );
    }
    if !inspection.architecture_supported {
        bail!(
            "package `{plugin_id}` does not support host architecture `{}`",
            inspection.host_arch
        );
    }

    let granted = if auto_yes {
        inspection.metadata.manifest.permissions.clone()
    } else {
        prompt_permissions(&inspection.metadata.manifest)?
    };

    let plugin =
        plugin_for_package(&inspection.metadata, package_dir, capabilities).with_context(|| {
            format!(
                "loading plugin `{plugin_id}` from {}",
                package_dir.display()
            )
        })?;
    registry
        .register(plugin, granted.clone())
        .map_err(|error| anyhow::anyhow!("registering plugin `{plugin_id}`: {error}"))?;

    let granted_text = format_permissions(&granted);
    println!("Installed plugin `{plugin_id}` with permissions: {granted_text}");
    let path = std::fs::canonicalize(package_dir).unwrap_or_else(|_| package_dir.to_path_buf());
    let manifest = &inspection.metadata.manifest;
    Ok(InstalledPackage {
        id: manifest.id.clone(),
        version: manifest.version.clone(),
        contract: manifest.contract.clone(),
        runtime: manifest.runtime,
        path,
        package_hash: inspection.package_hash,
        granted_permissions: granted,
    })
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
        print_diagnostics(&inspection);
        bail!("stored package failed mcp-lint validation");
    }
    if !inspection.architecture_supported {
        bail!(
            "package no longer supports host architecture `{}`",
            inspection.host_arch
        );
    }
    let manifest_permissions: HashSet<&str> =
        manifest.permissions.iter().map(String::as_str).collect();
    let granted: Vec<String> = installed
        .granted_permissions
        .iter()
        .filter(|permission| manifest_permissions.contains(permission.as_str()))
        .cloned()
        .collect();
    let plugin = plugin_for_package(&inspection.metadata, &installed.path, capabilities)?;
    registry
        .register(plugin, granted.clone())
        .map_err(|error| {
            anyhow::anyhow!("registering stored plugin `{}`: {error}", installed.id)
        })?;
    println!(
        "Loaded installed package `{}` with permissions: {}",
        installed.id,
        format_permissions(&granted)
    );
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

fn print_diagnostics(inspection: &PackageInspection) {
    for diagnostic in &inspection.diagnostics {
        let label = match diagnostic.severity {
            Severity::Error => "error",
            Severity::Warning => "warning",
        };
        println!(
            "  {label}[{}] {}: {}",
            diagnostic.code, diagnostic.path, diagnostic.message
        );
    }
}

fn print_installed_packages(registry: &InstallRegistry) {
    if registry.packages.is_empty() {
        println!("No installed packages.");
        return;
    }
    for package in &registry.packages {
        println!(
            "{} v{} · {} · {} · hash {} · permissions: {} · path: {}",
            package.id,
            package.version,
            package.contract,
            package.runtime.as_str(),
            &package.package_hash[..package.package_hash.len().min(12)],
            format_permissions(&package.granted_permissions),
            package.path.display()
        );
    }
}

fn format_permissions(permissions: &[String]) -> String {
    if permissions.is_empty() {
        "(none)".to_string()
    } else {
        permissions.join(", ")
    }
}

fn prompt_permissions(manifest: &Manifest) -> Result<Vec<String>> {
    if manifest.permissions.is_empty() {
        return Ok(Vec::new());
    }
    println!("Plugin `{}` requests permissions:", manifest.id);
    for permission in &manifest.permissions {
        println!("  - {permission}");
    }
    let mut granted = Vec::new();
    for permission in &manifest.permissions {
        print!("Grant `{permission}`? [y/N]: ");
        io::stdout().flush()?;
        let mut answer = String::new();
        if io::stdin().read_line(&mut answer)? == 0 {
            break;
        }
        if matches!(answer.trim().to_lowercase().as_str(), "y" | "yes") {
            granted.push(permission.clone());
        }
    }
    Ok(granted)
}

const DEMO_INPUTS: &[&str] = &[
    "help timers",
    "timer 300 Tea break",
    "timers",
    "timer get t1",
    "note new Shopping | milk and bread",
    "note append Shopping | eggs",
    "notes search milk",
    "note get Shopping",
    "timer cancel t1",
];

fn print_usage() {
    println!("Dev model commands (pass --llm-model for a local OpenAI-compatible LLM):");
    println!("  timer <seconds> <title>");
    println!("  timers");
    println!("  timer get <id>");
    println!("  timer cancel <id>");
    println!("  note new <title> | <body>");
    println!("  note append <id> | <text>");
    println!("  note get <id>");
    println!("  notes");
    println!("  notes search <query>");
    println!("  help timers | help notes");
    println!("  audit | exit");
    println!();
}

struct StdinConfirmation;

impl ConfirmationHandler for StdinConfirmation {
    fn confirm(&mut self, request: &ConfirmationRequest) -> bool {
        println!(
            "\nConfirmation required: {} ({})\n  {}",
            request.tool_name,
            request.risk.as_str(),
            request.description
        );
        println!("  arguments: {}", request.arguments);
        print!("Approve? [y/N]: ");
        let _ = io::stdout().flush();
        let mut answer = String::new();
        if io::stdin().read_line(&mut answer).is_err() {
            return false;
        }
        matches!(answer.trim().to_lowercase().as_str(), "y" | "yes")
    }
}

/// Deterministic stand-in model for playing with the core before a real local LLM is wired in.
struct DevModel;

impl Model for DevModel {
    fn next_action(&mut self, context: &ModelContext<'_>) -> Result<ModelAction, ModelError> {
        match context.transcript.last() {
            Some(TranscriptItem::ToolResult { name, result }) => {
                Ok(ModelAction::Reply(format_tool_result(name, result)))
            }
            Some(TranscriptItem::User(text)) => Ok(parse_user_intent(text)),
            _ => Ok(ModelAction::Reply(
                "Dev model expected a user message or tool result.".to_string(),
            )),
        }
    }
}

fn parse_user_intent(text: &str) -> ModelAction {
    let trimmed = text.trim();
    let lower = trimmed.to_lowercase();

    if lower == "help timers" {
        return call(BuiltinTool::TimersHelp.as_str(), json!({}));
    }
    if lower == "help notes" {
        return call(BuiltinTool::NotesHelp.as_str(), json!({}));
    }
    if lower == "timers" || lower == "list timers" {
        return call(BuiltinTool::TimersList.as_str(), json!({}));
    }
    if let Some(rest) = trimmed.strip_prefix("timer cancel ") {
        return call(
            BuiltinTool::TimersCancel.as_str(),
            json!({ "id": rest.trim() }),
        );
    }
    if let Some(rest) = trimmed.strip_prefix("cancel timer ") {
        return call(
            BuiltinTool::TimersCancel.as_str(),
            json!({ "id": rest.trim() }),
        );
    }
    if let Some(rest) = trimmed.strip_prefix("timer get ") {
        return call(
            BuiltinTool::TimersGet.as_str(),
            json!({ "id": rest.trim() }),
        );
    }
    if let Some(rest) = trimmed.strip_prefix("timer ") {
        let mut parts = rest.splitn(2, char::is_whitespace);
        let seconds = parts.next().and_then(|s| s.parse::<u64>().ok());
        let title = parts.next().unwrap_or("").trim();
        if let Some(seconds) = seconds {
            if !title.is_empty() {
                return call(
                    BuiltinTool::TimersCreate.as_str(),
                    json!({ "title": title, "duration_seconds": seconds }),
                );
            }
        }
        return reply("Usage: timer <seconds> <title>");
    }
    if lower == "notes" || lower == "list notes" {
        return call(BuiltinTool::NotesList.as_str(), json!({}));
    }
    if let Some(rest) = trimmed.strip_prefix("notes search ") {
        return call(
            BuiltinTool::NotesSearch.as_str(),
            json!({ "query": rest.trim() }),
        );
    }
    if let Some(rest) = trimmed.strip_prefix("note new ") {
        return split_note_parts(rest)
            .map(|(title, body)| {
                call(
                    BuiltinTool::NotesCreate.as_str(),
                    json!({ "title": title, "body": body }),
                )
            })
            .unwrap_or_else(|| reply("Usage: note new <title> | <body>"));
    }
    if let Some(rest) = trimmed.strip_prefix("note append ") {
        return split_note_parts(rest)
            .map(|(id, body)| {
                call(
                    BuiltinTool::NotesAppend.as_str(),
                    json!({ "id": id, "body": body }),
                )
            })
            .unwrap_or_else(|| reply("Usage: note append <id> | <text>"));
    }
    if let Some(rest) = trimmed.strip_prefix("note get ") {
        return call(BuiltinTool::NotesGet.as_str(), json!({ "id": rest.trim() }));
    }
    reply(
        "I don't understand that dev command. Type `help timers`, `help notes`, or `exit` to quit.",
    )
}

fn split_note_parts(rest: &str) -> Option<(&str, &str)> {
    let (first, second) = rest.split_once('|')?;
    let title = first.trim();
    if title.is_empty() {
        return None;
    }
    Some((title, second.trim()))
}

fn call(name: &str, arguments: Value) -> ModelAction {
    ModelAction::CallTool {
        name: name.to_string(),
        arguments,
    }
}

fn reply(text: &str) -> ModelAction {
    ModelAction::Reply(text.to_string())
}

fn format_tool_result(name: &str, result: &ToolResult) -> String {
    if !result.ok {
        return match &result.error {
            Some(error) => format!("{} failed: {} ({})", name, error.message, error.code),
            None => format!("{name} failed without an error message."),
        };
    }
    let data = result.data.as_ref().cloned().unwrap_or(Value::Null);
    if let Some(markdown) = data.get("markdown").and_then(Value::as_str) {
        return markdown.to_string();
    }
    format!("Done: {}", serde_json::to_string(&data).unwrap_or_default())
}
