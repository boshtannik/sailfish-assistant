use assistant_contract::render_help;
use assistant_wasm_sdk::{
    export_plugin, host, parse_args, strict_schema, tool_metadata, ErrorCode, Manifest,
    PackageMetadata, RiskClass, Runtime, ToolError, ToolResult, Value,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct HelpArgs {
    /// Optional tool name (`example_get` or `example_append`) to filter docs.
    tool: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct GetArgs {
    /// Note id to read through the host `notes.get` capability.
    id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct AppendArgs {
    /// Note id to append to through the host `notes.append` capability.
    id: String,
    /// Text appended to the note.
    text: String,
}

/// Public metadata so the host-side export binary can emit `metadata.json`.
pub fn metadata() -> PackageMetadata {
    let mut manifest = Manifest::new(
        "example",
        "Example WASM Plugin",
        Runtime::Wasm,
        ["wasm32"],
        ["notes.read", "notes.write"],
    );
    manifest.description =
        "Example Rust-compiled WASM plugin that reads and appends notes through host capabilities."
            .to_string();
    manifest.entry = Some("example_plugin.wasm".to_string());

    let tools = vec![
        tool_metadata(
            "example_help",
            "Show generated usage documentation for this example plugin.",
            strict_schema::<HelpArgs>(),
            RiskClass::Read,
            &[],
            true,
            false,
            true,
            false,
        ),
        tool_metadata(
            "example_get",
            "Read a note by id through the host notes.get capability.",
            strict_schema::<GetArgs>(),
            RiskClass::Read,
            &["notes.read"],
            true,
            false,
            true,
            false,
        ),
        tool_metadata(
            "example_append",
            "Append text to a note through the host notes.append capability.",
            strict_schema::<AppendArgs>(),
            RiskClass::Write,
            &["notes.write"],
            false,
            false,
            false,
            false,
        ),
    ];
    PackageMetadata::new(manifest, tools)
}

fn failure(error: ToolError) -> ToolResult {
    ToolResult::failure(error)
}

fn handle_tool(tool: &str, arguments: Value) -> ToolResult {
    match tool {
        "example_help" => match parse_args::<HelpArgs>(arguments) {
            Ok(args) => ToolResult::success(json!({
                "markdown": render_help(&metadata(), args.tool.as_deref())
            })),
            Err(error) => failure(error),
        },
        "example_get" => match parse_args::<GetArgs>(arguments) {
            Ok(args) => host::call("notes.get", json!({ "id": args.id })),
            Err(error) => failure(error),
        },
        "example_append" => match parse_args::<AppendArgs>(arguments) {
            Ok(args) => host::call("notes.append", json!({ "id": args.id, "body": args.text })),
            Err(error) => failure(error),
        },
        _ => failure(
            ToolError::new(
                ErrorCode::NotFound,
                format!("unknown example tool `{tool}`"),
            )
            .retryable(false),
        ),
    }
}

export_plugin!(handle_tool);
