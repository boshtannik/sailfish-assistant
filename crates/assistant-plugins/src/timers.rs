use std::sync::{Arc, Mutex};

use assistant_capabilities::{EmptyArgs, TimerCreateArgs, TimerIdArgs, TimerStore};
use assistant_contract::{
    help_response, parse_tool_args, strict_schema, tool_metadata, ErrorCode, HelpArgs, Manifest,
    PackageMetadata, Permission, Plugin, RiskClass, Runtime, ToolError, ToolResult,
};
use serde_json::Value;

use crate::BuiltinTool;

pub struct TimersPlugin {
    metadata: PackageMetadata,
    store: Arc<Mutex<TimerStore>>,
}

impl Default for TimersPlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl TimersPlugin {
    pub fn new() -> Self {
        Self::from_store(Arc::new(Mutex::new(TimerStore::new())))
    }

    /// Use a shared timer store (same state as the WASM host capability bridge).
    pub fn from_store(store: Arc<Mutex<TimerStore>>) -> Self {
        Self {
            metadata: timers_metadata(),
            store,
        }
    }
}

impl Plugin for TimersPlugin {
    fn metadata(&self) -> PackageMetadata {
        self.metadata.clone()
    }

    fn call(&mut self, tool: &str, arguments: Value) -> ToolResult {
        let Some(parsed) = BuiltinTool::parse(tool) else {
            return unknown_tool(&self.metadata, tool);
        };
        match parsed {
            BuiltinTool::TimersHelp => help_response(&self.metadata, arguments),
            BuiltinTool::TimersCreate => {
                parse_tool_args(BuiltinTool::TimersCreate.as_str(), arguments)
                    .map_or_else(failure, |args: TimerCreateArgs| {
                        to_result(lock(&self.store).create(args))
                    })
            }
            BuiltinTool::TimersList => {
                parse_tool_args::<EmptyArgs>(BuiltinTool::TimersList.as_str(), arguments)
                    .map_or_else(failure, |_args| to_result(lock(&self.store).list()))
            }
            BuiltinTool::TimersGet => parse_tool_args(BuiltinTool::TimersGet.as_str(), arguments)
                .map_or_else(failure, |args: TimerIdArgs| {
                    to_result(lock(&self.store).get(args))
                }),
            BuiltinTool::TimersCancel => {
                parse_tool_args(BuiltinTool::TimersCancel.as_str(), arguments)
                    .map_or_else(failure, |args: TimerIdArgs| {
                        to_result(lock(&self.store).cancel(args))
                    })
            }
            other => unknown_tool(&self.metadata, other.as_str()),
        }
    }
}

fn lock(store: &Mutex<TimerStore>) -> std::sync::MutexGuard<'_, TimerStore> {
    store
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn to_result(result: Result<Value, ToolError>) -> ToolResult {
    match result {
        Ok(data) => ToolResult::success(data),
        Err(error) => ToolResult::failure(error),
    }
}

fn failure(error: ToolError) -> ToolResult {
    ToolResult::failure(error)
}

fn unknown_tool(metadata: &PackageMetadata, tool: &str) -> ToolResult {
    let id = &metadata.manifest.id;
    let available = metadata
        .tools
        .iter()
        .map(|item| item.name.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    failure(
        ToolError::new(
            ErrorCode::NotFound,
            format!("unknown {id} tool `{tool}`. Available {id} tools: {available}."),
        )
        .with_hint(format!(
            "use one of the listed tools or call `{id}_help` for usage and examples; do not invent tool names."
        ))
        .retryable(false),
    )
}

pub fn timers_metadata() -> PackageMetadata {
    let mut manifest = Manifest::new(
        "timers",
        "Timers",
        Runtime::Wasm,
        ["wasm32"],
        [Permission::TimersRead, Permission::TimersWrite],
    );
    manifest.description =
        "Create, list, inspect and cancel timers. Call timers_help for detailed usage, examples and error guidance."
            .to_string();
    manifest.entry = Some("timers.wasm".to_string());

    let tools = vec![
        tool_metadata(
            BuiltinTool::TimersHelp.as_str(),
            "Show usage docs (arguments, examples, errors) for timers tools. Call when unsure how to call a timers tool; optional `tool` filter.",
            strict_schema::<HelpArgs>(),
            RiskClass::Read,
            &[],
            true,
            false,
            true,
            false,
        ),
        tool_metadata(
            BuiltinTool::TimersCreate.as_str(),
            "Create a timer with a title (1..=120 chars) and positive duration_seconds. Returns a timer id.",
            strict_schema::<TimerCreateArgs>(),
            RiskClass::Write,
            &[Permission::TimersWrite],
            false,
            false,
            false,
            false,
        ),
        tool_metadata(
            BuiltinTool::TimersList.as_str(),
            "List all active timers with their ids.",
            strict_schema::<EmptyArgs>(),
            RiskClass::Read,
            &[Permission::TimersRead],
            true,
            false,
            true,
            false,
        ),
        tool_metadata(
            BuiltinTool::TimersGet.as_str(),
            "Get one active timer by id from timers_create or timers_list.",
            strict_schema::<TimerIdArgs>(),
            RiskClass::Read,
            &[Permission::TimersRead],
            true,
            false,
            true,
            false,
        ),
        tool_metadata(
            BuiltinTool::TimersCancel.as_str(),
            "Cancel an active timer by id from timers_create or timers_list.",
            strict_schema::<TimerIdArgs>(),
            RiskClass::Write,
            &[Permission::TimersWrite],
            false,
            false,
            false,
            false,
        ),
    ];

    PackageMetadata::new(manifest, tools)
}
