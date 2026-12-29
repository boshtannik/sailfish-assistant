//! SDK for Sailfish Assistant WASM plugins (ABI v0).
//!
//! Typical plugin:
//! ```ignore
//! use assistant_wasm_sdk::{
//!     export_plugin, host, Capability, ErrorCode, ToolError, ToolResult,
//! };
//! use serde_json::{json, Value};
//!
//! fn handle(tool: &str, args: Value) -> ToolResult {
//!     match tool {
//!         "example_get" => host::call(Capability::NotesGet, args),
//!         _ => ToolResult::failure(ToolError::new(ErrorCode::NotFound, "unknown tool")),
//!     }
//! }
//!
//! export_plugin!(handle);
//! ```

pub use assistant_contract::{
    parse_args, render_help, strict_schema, tool_metadata, Capability, ErrorCode, Manifest,
    PackageMetadata, Permission, RiskClass, Runtime, ToolError, ToolResult, Verb,
};
pub use assistant_wasm_sdk_macros::assistant_plugin;
pub use serde_json::{json, Value};

pub mod abi;
pub mod host;

use schemars::JsonSchema;
use serde::Deserialize;

/// Standard argument schema for generated `<resource>_help` tools.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HelpArgs {
    /// Optional tool name to show only that tool's documentation.
    pub tool: Option<String>,
}

/// Shared implementation for generated `<resource>_help` tools.
pub fn help_response(metadata: &PackageMetadata, arguments: Value) -> ToolResult {
    match parse_args::<HelpArgs>(arguments) {
        Ok(args) => ToolResult::success(json!({
            "markdown": render_help(metadata, args.tool.as_deref())
        })),
        Err(error) => ToolResult::failure(error),
    }
}

/// Generate the WASM ABI exports (`alloc`, `dealloc`, `call_tool`) for a handler.
///
/// The handler must have signature `fn(&str, serde_json::Value) -> ToolResult`.
#[macro_export]
macro_rules! export_plugin {
    ($handler:path) => {
        #[no_mangle]
        pub extern "C" fn alloc(len: i32) -> i32 {
            $crate::abi::alloc_buffer(len)
        }

        #[no_mangle]
        pub extern "C" fn dealloc(ptr: i32, len: i32) {
            $crate::abi::dealloc_buffer(ptr, len)
        }

        #[no_mangle]
        pub extern "C" fn call_tool(req_ptr: i32, req_len: i32) -> i64 {
            $crate::abi::call_handler(req_ptr, req_len, $handler)
        }
    };
}
