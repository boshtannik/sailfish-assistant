use assistant_wasm_sdk::{assistant_plugin, host, Capability, ToolResult};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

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

#[assistant_plugin(
    id = "example",
    name = "Example WASM Plugin",
    version = "0.1.0",
    description = "Example Rust-compiled WASM plugin that reads and appends notes through host capabilities.",
    entry = "example_plugin.wasm",
    architectures = ["wasm32"],
    permissions = ["notes.read", "notes.write"]
)]
mod plugin {
    use super::*;

    /// Read a note by id through the host `notes.get` capability.
    #[tool(risk = "read", permissions = ["notes.read"])]
    fn get(args: GetArgs) -> ToolResult {
        host::call(Capability::NotesGet, json!({ "id": args.id }))
    }

    /// Append text to a note through the host `notes.append` capability.
    #[tool(risk = "write", permissions = ["notes.write"])]
    fn append(args: AppendArgs) -> ToolResult {
        host::call(
            Capability::NotesAppend,
            json!({ "id": args.id, "body": args.text }),
        )
    }
}

pub use plugin::metadata;

// Keep the generated dispatcher reachable for host-side inspection/tests.
#[allow(unused_imports)]
pub use plugin::dispatch_plugin_tool;
