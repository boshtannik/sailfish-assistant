use std::collections::BTreeMap;

use assistant_contract::{
    parse_args, render_help, strict_schema, tool_metadata, ErrorCode, Manifest, PackageMetadata,
    Plugin, RiskClass, Runtime, ToolError, ToolResult,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct HelpArgs {
    /// Optional tool name (e.g. `timers_create`) to show only that tool's docs.
    tool: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct TimerCreateArgs {
    /// Short title describing the timer.
    title: String,
    /// Positive duration in seconds.
    duration_seconds: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct TimerIdArgs {
    /// Timer id returned by `timers_create` or `timers_list`.
    id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct EmptyArgs {}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
struct Timer {
    id: String,
    title: String,
    duration_seconds: u64,
    state: String,
}

pub struct TimersPlugin {
    metadata: PackageMetadata,
    timers: BTreeMap<String, Timer>,
    next_id: u64,
}

impl Default for TimersPlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl TimersPlugin {
    pub fn new() -> Self {
        Self {
            metadata: timers_metadata(),
            timers: BTreeMap::new(),
            next_id: 1,
        }
    }

    fn help(&self, args: HelpArgs) -> ToolResult {
        ToolResult::success(json!({
            "markdown": render_help(&self.metadata, args.tool.as_deref())
        }))
    }

    fn create(&mut self, args: TimerCreateArgs) -> ToolResult {
        let title = args.title.trim();
        if title.is_empty() || title.chars().count() > 120 {
            return failure(
                ToolError::new(
                    ErrorCode::InvalidArgument,
                    "title must be 1..=120 characters",
                )
                .with_field("title")
                .retryable(true),
            );
        }
        if args.duration_seconds == 0 {
            return failure(
                ToolError::new(
                    ErrorCode::InvalidArgument,
                    "duration_seconds must be a positive integer",
                )
                .with_field("duration_seconds")
                .retryable(true),
            );
        }

        let id = format!("t{}", self.next_id);
        self.next_id += 1;
        let timer = Timer {
            id: id.clone(),
            title: title.to_string(),
            duration_seconds: args.duration_seconds,
            state: "active".to_string(),
        };
        self.timers.insert(id, timer.clone());
        ToolResult::success(json!({ "timer": timer }))
    }

    fn list(&self) -> ToolResult {
        let timers: Vec<&Timer> = self.timers.values().collect();
        ToolResult::success(json!({ "timers": timers }))
    }

    fn get(&self, args: TimerIdArgs) -> ToolResult {
        match self.timers.get(&args.id) {
            Some(timer) => ToolResult::success(json!({ "timer": timer })),
            None => failure(
                ToolError::new(
                    ErrorCode::NotFound,
                    format!("timer `{}` was not found", args.id),
                )
                .with_field("id"),
            ),
        }
    }

    fn cancel(&mut self, args: TimerIdArgs) -> ToolResult {
        match self.timers.remove(&args.id) {
            Some(_) => ToolResult::success(json!({ "id": args.id, "cancelled": true })),
            None => failure(
                ToolError::new(
                    ErrorCode::NotFound,
                    format!("timer `{}` was not found", args.id),
                )
                .with_field("id"),
            ),
        }
    }
}

impl Plugin for TimersPlugin {
    fn metadata(&self) -> PackageMetadata {
        self.metadata.clone()
    }

    fn call(&mut self, tool: &str, arguments: Value) -> ToolResult {
        match tool {
            "timers_help" => parse_args(arguments).map_or_else(failure, |args| self.help(args)),
            "timers_create" => parse_args(arguments).map_or_else(failure, |args| self.create(args)),
            "timers_list" => {
                parse_args(arguments).map_or_else(failure, |_args: EmptyArgs| self.list())
            }
            "timers_get" => parse_args(arguments).map_or_else(failure, |args| self.get(args)),
            "timers_cancel" => parse_args(arguments).map_or_else(failure, |args| self.cancel(args)),
            _ => failure(ToolError::new(
                ErrorCode::NotFound,
                format!("unknown timers tool `{tool}`"),
            )),
        }
    }
}

fn failure(error: ToolError) -> ToolResult {
    ToolResult::failure(error)
}

pub fn timers_metadata() -> PackageMetadata {
    let mut manifest = Manifest::new(
        "timers",
        "Timers",
        Runtime::Wasm,
        ["wasm32"],
        ["timers.read", "timers.write"],
    );
    manifest.description =
        "Create, list, inspect and cancel timers. PC prototype backend is in-memory; Sailfish backend will use timed."
            .to_string();
    manifest.entry = Some("timers.wasm".to_string());

    let tools = vec![
        tool_metadata(
            "timers_help",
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
            "timers_create",
            "Create a timer with a title and positive duration in seconds.",
            strict_schema::<TimerCreateArgs>(),
            RiskClass::Write,
            &["timers.write"],
            false,
            false,
            false,
            false,
        ),
        tool_metadata(
            "timers_list",
            "List all active timers.",
            strict_schema::<EmptyArgs>(),
            RiskClass::Read,
            &["timers.read"],
            true,
            false,
            true,
            false,
        ),
        tool_metadata(
            "timers_get",
            "Get one active timer by id.",
            strict_schema::<TimerIdArgs>(),
            RiskClass::Read,
            &["timers.read"],
            true,
            false,
            true,
            false,
        ),
        tool_metadata(
            "timers_cancel",
            "Cancel an active timer by id.",
            strict_schema::<TimerIdArgs>(),
            RiskClass::Write,
            &["timers.write"],
            false,
            false,
            false,
            false,
        ),
    ];

    PackageMetadata::new(manifest, tools)
}
