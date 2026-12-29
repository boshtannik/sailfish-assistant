pub mod docs;
pub mod manifest;
pub mod package;
pub mod tool;
pub mod validate;

pub use docs::{render_help, render_markdown_docs};
pub use manifest::{Manifest, Runtime};
pub use package::{
    format_badge, host_architecture, inspect_package, inspect_package_with_registry,
    InstallRegistry, InstalledPackage, PackageError, PackageInspection,
};
pub use tool::{
    parse_args, strict_schema, tool_metadata, ErrorCode, PackageMetadata, RiskClass, ToolError,
    ToolMetadata, ToolResult,
};
pub use validate::{
    default_contract_registry, has_errors, validate_package, ContractRegistry, ContractValidator,
    Diagnostic, Severity,
};

use serde_json::Value;

/// Common interface implemented by loaded capability providers (built-in, WASM, native).
pub trait Plugin: Send {
    fn metadata(&self) -> PackageMetadata;
    fn call(&mut self, tool: &str, arguments: Value) -> ToolResult;

    /// Host calls this after registration/permission grants so plugins that enforce
    /// their own host capabilities (e.g. WASM host imports) know the effective grants.
    /// Built-in plugins rely on the registry's pre-call permission check and can ignore it.
    fn set_granted_permissions(&mut self, _permissions: &[String]) {}
}

/// Contract version targeted by this crate.
pub const CONTRACT_VERSION: &str = "0.1";

/// Contract versions supported concurrently by this host/validator.
pub const SUPPORTED_CONTRACTS: &[&str] = &["0.1"];

/// Host capabilities and permissions known for contract v0.1.
pub const KNOWN_PERMISSIONS: &[&str] =
    &["timers.read", "timers.write", "notes.read", "notes.write"];
