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
    help_response, parse_args, parse_tool_args, render_help, strict_schema, tool_metadata,
    Capability, ErrorCode, HelpArgs, Manifest, PackageMetadata, Permission, RiskClass, Runtime,
    ToolError, ToolResult, Verb,
};
pub use assistant_wasm_sdk_macros::assistant_plugin;
pub use serde_json::{json, Value};

pub mod abi;
pub mod host;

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
