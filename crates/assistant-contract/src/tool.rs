use std::fmt;

use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::manifest::Manifest;
use crate::names::Permission;

/// Risk class used by host policy. Confirmations are risk-based, not blanket.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RiskClass {
    Read,
    Write,
    Dangerous,
}

impl RiskClass {
    pub fn as_str(self) -> &'static str {
        match self {
            RiskClass::Read => "read",
            RiskClass::Write => "write",
            RiskClass::Dangerous => "dangerous",
        }
    }
}

/// Standard error codes in contract v0.1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    InvalidArgument,
    MissingField,
    NotFound,
    Conflict,
    PermissionDenied,
    Unavailable,
    Failed,
}

impl ErrorCode {
    pub fn as_str(self) -> &'static str {
        match self {
            ErrorCode::InvalidArgument => "invalid_argument",
            ErrorCode::MissingField => "missing_field",
            ErrorCode::NotFound => "not_found",
            ErrorCode::Conflict => "conflict",
            ErrorCode::PermissionDenied => "permission_denied",
            ErrorCode::Unavailable => "unavailable",
            ErrorCode::Failed => "failed",
        }
    }
}

impl fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Structured tool error returned by a plugin.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolError {
    pub code: ErrorCode,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
    #[serde(default)]
    pub retryable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<Value>,
}

impl ToolError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            field: None,
            retryable: false,
            details: None,
        }
    }

    pub fn with_field(mut self, field: impl Into<String>) -> Self {
        self.field = Some(field.into());
        self
    }

    pub fn retryable(mut self, retryable: bool) -> Self {
        self.retryable = retryable;
        self
    }

    pub fn with_details(mut self, details: Value) -> Self {
        self.details = Some(details);
        self
    }
}

/// Tool result envelope: `{ "ok": true, "data": ... }` or `{ "ok": false, "error": ... }`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolResult {
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<ToolError>,
}

impl ToolResult {
    pub fn success(data: Value) -> Self {
        Self {
            ok: true,
            data: Some(data),
            error: None,
        }
    }

    pub fn failure(error: ToolError) -> Self {
        Self {
            ok: false,
            data: None,
            error: Some(error),
        }
    }

    pub fn is_error(&self) -> bool {
        !self.ok
    }
}

/// Metadata for one tool. For v0.1 the input schema is derived from Rust types.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolMetadata {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
    pub risk: RiskClass,
    #[serde(default)]
    pub permissions: Vec<String>,
    pub read_only: bool,
    pub destructive: bool,
    pub idempotent: bool,
    pub open_world: bool,
}

/// Build-generated package metadata: manifest + all tools.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackageMetadata {
    pub manifest: Manifest,
    pub tools: Vec<ToolMetadata>,
}

impl PackageMetadata {
    pub fn new(manifest: Manifest, tools: Vec<ToolMetadata>) -> Self {
        Self { manifest, tools }
    }

    pub fn validate(&self, target_contract: Option<&str>) -> Vec<crate::validate::Diagnostic> {
        crate::validate::validate_package(self, target_contract)
    }
}

/// Generate a strict JSON Schema (`type: object`, `additionalProperties: false`)
/// from a Rust argument type.
pub fn strict_schema<T: JsonSchema>() -> Value {
    let mut value = serde_json::to_value(schemars::schema_for!(T))
        .expect("generated JSON schema must serialize");
    let object = value
        .as_object_mut()
        .expect("schema root must be a JSON object");
    object.insert("type".to_string(), Value::String("object".to_string()));
    object
        .entry("properties".to_string())
        .or_insert_with(|| Value::Object(Default::default()));
    object.insert("additionalProperties".to_string(), Value::Bool(false));
    value
}

/// Parse tool arguments into a typed struct, mapping serde errors to contract errors.
pub fn parse_args<T: DeserializeOwned>(arguments: Value) -> Result<T, ToolError> {
    serde_json::from_value(arguments).map_err(|error| {
        let message = error.to_string();
        let code = if message.starts_with("missing field") {
            ErrorCode::MissingField
        } else {
            ErrorCode::InvalidArgument
        };
        ToolError::new(code, message).retryable(true)
    })
}

/// Helper for constructing a read-only tool metadata value.
#[allow(clippy::too_many_arguments)]
pub fn tool_metadata(
    name: impl Into<String>,
    description: impl Into<String>,
    input_schema: Value,
    risk: RiskClass,
    permissions: &[Permission],
    read_only: bool,
    destructive: bool,
    idempotent: bool,
    open_world: bool,
) -> ToolMetadata {
    ToolMetadata {
        name: name.into(),
        description: description.into(),
        input_schema,
        risk,
        permissions: permissions.iter().map(|p| p.as_str().to_string()).collect(),
        read_only,
        destructive,
        idempotent,
        open_world,
    }
}
