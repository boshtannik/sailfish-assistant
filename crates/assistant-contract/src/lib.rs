pub mod docs;
pub mod manifest;
pub mod tool;
pub mod validate;

pub use docs::{render_help, render_markdown_docs};
pub use manifest::{Manifest, Runtime};
pub use tool::{
    parse_args, strict_schema, tool_metadata, ErrorCode, PackageMetadata, RiskClass, ToolError,
    ToolMetadata, ToolResult,
};
pub use validate::{has_errors, validate_package, Diagnostic, Severity};

use serde_json::Value;

/// Common interface implemented by loaded capability providers (built-in, WASM, native).
pub trait Plugin: Send {
    fn metadata(&self) -> PackageMetadata;
    fn call(&mut self, tool: &str, arguments: Value) -> ToolResult;
}

/// Contract version targeted by this crate.
pub const CONTRACT_VERSION: &str = "0.1";

/// Contract versions supported concurrently by this host/validator.
pub const SUPPORTED_CONTRACTS: &[&str] = &["0.1"];

/// Host capabilities and permissions known for contract v0.1.
pub const KNOWN_PERMISSIONS: &[&str] =
    &["timers.read", "timers.write", "notes.read", "notes.write"];
