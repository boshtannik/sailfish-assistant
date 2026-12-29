use std::sync::{Arc, Mutex};

use assistant_capabilities::{EmptyArgs, TimerCreateArgs, TimerIdArgs, TimerStore};
use assistant_contract::{
    parse_args, render_help, strict_schema, tool_metadata, ErrorCode, Manifest, PackageMetadata,
    Permission, Plugin, RiskClass, Runtime, ToolError, ToolResult,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::BuiltinTool;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct HelpArgs {
    /// Optional tool name (e.g. `timers_create`) to show only that tool's docs.
    tool: Option<String>,
}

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

    fn help(&self, args: HelpArgs) -> ToolResult {
        ToolResult::success(json!({
            "markdown": render_help(&self.metadata, args.tool.as_deref())
        }))
    }
}

impl Plugin for TimersPlugin {
    fn metadata(&self) -> PackageMetadata {
        self.metadata.clone()
    }

    fn call(&mut self, tool: &str, arguments: Value) -> ToolResult {
        let Some(parsed) = BuiltinTool::parse(tool) else {
            return unknown_tool(tool);
        };
        match parsed {
            BuiltinTool::TimersHelp => {
                parse_args(arguments).map_or_else(failure, |args| self.help(args))
            }
            BuiltinTool::TimersCreate => parse_args(arguments)
                .map_or_else(failure, |args: TimerCreateArgs| {
                    to_result(lock(&self.store).create(args))
                }),
            BuiltinTool::TimersList => parse_args(arguments)
                .map_or_else(failure, |_args: EmptyArgs| {
                    to_result(lock(&self.store).list())
                }),
            BuiltinTool::TimersGet => parse_args(arguments)
                .map_or_else(failure, |args: TimerIdArgs| {
                    to_result(lock(&self.store).get(args))
                }),
            BuiltinTool::TimersCancel => parse_args(arguments)
                .map_or_else(failure, |args: TimerIdArgs| {
                    to_result(lock(&self.store).cancel(args))
                }),
            other => unknown_tool(other.as_str()),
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

fn unknown_tool(tool: &str) -> ToolResult {
    failure(
        ToolError::new(ErrorCode::NotFound, format!("unknown timers tool `{tool}`"))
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
        "Create, list, inspect and cancel timers. PC prototype backend is in-memory; Sailfish backend will use timed."
            .to_string();
    manifest.entry = Some("timers.wasm".to_string());

    let tools = vec![
        tool_metadata(
            BuiltinTool::TimersHelp.as_str(),
            "Show detailed usage documentation for timers tools. Optionally filter to one tool.",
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
            "Create a timer with a title and positive duration in seconds.",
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
            "List all active timers.",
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
            "Get one active timer by id.",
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
            "Cancel an active timer by id.",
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
