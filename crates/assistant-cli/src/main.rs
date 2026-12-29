use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use anyhow::{bail, Context, Result};
use assistant_capabilities::{HostCapabilities, NotesStore, TimerStore};
use assistant_contract::{
    host_architecture, inspect_package, Manifest, Runtime, Severity, ToolResult,
};
use assistant_core::{
    AutoConfirm, ConfirmationHandler, ConfirmationRequest, Core, Model, ModelAction, ModelContext,
    ModelError, PluginRegistry, TranscriptItem,
};
use assistant_llm::{OpenAiLocalConfig, OpenAiLocalModel};
use assistant_plugins::{NotesPlugin, TimersPlugin};
use assistant_wasm::{WasmPlugin, WasmPluginConfig};
use clap::Parser;
use serde_json::{json, Value};

#[derive(Parser, Debug)]
#[command(about = "Text-first PC prototype for Sailfish Assistant")]
struct Args {
    /// Directory for plain-text notes (created if missing)
    #[arg(long, default_value = "notes-data")]
    notes_dir: PathBuf,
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
    /// Directory for persisted transcript.json and audit.json (loaded on startup)
    #[arg(long)]
    state_dir: Option<PathBuf>,
}

fn main() -> Result<()> {
    let args = Args::parse();
    let timers_store = Arc::new(Mutex::new(TimerStore::new()));
    let notes_store = Arc::new(Mutex::new(NotesStore::open(&args.notes_dir)?));
    let capabilities = Arc::new(Mutex::new(HostCapabilities::from_parts(
        timers_store.clone(),
        notes_store.clone(),
    )));
    let mut registry = PluginRegistry::new();
    registry.register_with_all_permissions(Box::new(TimersPlugin::from_store(timers_store)))?;
    registry.register_with_all_permissions(Box::new(NotesPlugin::from_store(notes_store)))?;
    for package_dir in &args.install_packages {
        install_wasm_package(&mut registry, package_dir, capabilities.clone(), args.yes)?;
    }
    let mut core = Core::new(registry);
    if let Some(state_dir) = &args.state_dir {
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

    let mut model: Box<dyn Model> = if let Some(model_name) = args.llm_model.clone() {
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
            "Sailfish Assistant prototype (dev text model — pass --llm-model to use a local LLM)"
        );
        print_usage();
        Box::new(DevModel)
    };
    println!("Notes directory: {}", args.notes_dir.display());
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

fn install_wasm_package(
    registry: &mut PluginRegistry,
    package_dir: &Path,
    capabilities: Arc<Mutex<HostCapabilities>>,
    auto_yes: bool,
) -> Result<()> {
    let host_arch = host_architecture();
    let inspection = inspect_package(package_dir, host_arch, None)?;
    let plugin_id = &inspection.metadata.manifest.id;
    println!("Package `{plugin_id}`:");
    println!("  {}", inspection.badge);
    println!("  hash: {}", inspection.package_hash);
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
    if !inspection.lint_ok {
        bail!(
            "package `{}` failed mcp-lint validation; not installed",
            package_dir.display()
        );
    }
    if !inspection.architecture_supported {
        bail!("package `{plugin_id}` does not support host architecture `{host_arch}`");
    }
    if inspection.metadata.manifest.runtime != Runtime::Wasm {
        bail!(
            "package `{plugin_id}` is native; native fallback installation is not implemented yet"
        );
    }

    let granted = if auto_yes {
        inspection.metadata.manifest.permissions.clone()
    } else {
        prompt_permissions(&inspection.metadata.manifest)?
    };

    let plugin = WasmPlugin::from_package_dir_with_capabilities(
        &inspection.metadata,
        package_dir,
        capabilities,
        WasmPluginConfig::default(),
    )
    .with_context(|| {
        format!(
            "loading plugin `{plugin_id}` from {}",
            package_dir.display()
        )
    })?;
    registry
        .register(Box::new(plugin), granted.clone())
        .map_err(|error| anyhow::anyhow!("registering plugin `{plugin_id}`: {error}"))?;

    let granted_text = if granted.is_empty() {
        "(none)".to_string()
    } else {
        granted.join(", ")
    };
    println!("Installed plugin `{plugin_id}` with permissions: {granted_text}");
    Ok(())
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
        return call("timers_help", json!({}));
    }
    if lower == "help notes" {
        return call("notes_help", json!({}));
    }
    if lower == "timers" || lower == "list timers" {
        return call("timers_list", json!({}));
    }
    if let Some(rest) = trimmed.strip_prefix("timer cancel ") {
        return call("timers_cancel", json!({ "id": rest.trim() }));
    }
    if let Some(rest) = trimmed.strip_prefix("cancel timer ") {
        return call("timers_cancel", json!({ "id": rest.trim() }));
    }
    if let Some(rest) = trimmed.strip_prefix("timer get ") {
        return call("timers_get", json!({ "id": rest.trim() }));
    }
    if let Some(rest) = trimmed.strip_prefix("timer ") {
        let mut parts = rest.splitn(2, char::is_whitespace);
        let seconds = parts.next().and_then(|s| s.parse::<u64>().ok());
        let title = parts.next().unwrap_or("").trim();
        if let Some(seconds) = seconds {
            if !title.is_empty() {
                return call(
                    "timers_create",
                    json!({ "title": title, "duration_seconds": seconds }),
                );
            }
        }
        return reply("Usage: timer <seconds> <title>");
    }
    if lower == "notes" || lower == "list notes" {
        return call("notes_list", json!({}));
    }
    if let Some(rest) = trimmed.strip_prefix("notes search ") {
        return call("notes_search", json!({ "query": rest.trim() }));
    }
    if let Some(rest) = trimmed.strip_prefix("note new ") {
        return split_note_parts(rest)
            .map(|(title, body)| call("notes_create", json!({ "title": title, "body": body })))
            .unwrap_or_else(|| reply("Usage: note new <title> | <body>"));
    }
    if let Some(rest) = trimmed.strip_prefix("note append ") {
        return split_note_parts(rest)
            .map(|(id, body)| call("notes_append", json!({ "id": id, "body": body })))
            .unwrap_or_else(|| reply("Usage: note append <id> | <text>"));
    }
    if let Some(rest) = trimmed.strip_prefix("note get ") {
        return call("notes_get", json!({ "id": rest.trim() }));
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
