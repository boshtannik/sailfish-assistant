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

    /// Append a model-readable recovery hint to the error message.
    pub fn with_hint(mut self, hint: impl AsRef<str>) -> Self {
        let hint = hint.as_ref().trim();
        if hint.is_empty() || self.message.contains(hint) {
            return self;
        }
        if !self.message.ends_with('.')
            && !self.message.ends_with('!')
            && !self.message.ends_with('?')
        {
            self.message.push('.');
        }
        self.message.push_str(" Hint: ");
        self.message.push_str(hint);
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

/// Standard argument schema for generated `<resource>_help` tools.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HelpArgs {
    /// Optional tool name (e.g. `notes_list`) to show only that tool's docs.
    pub tool: Option<String>,
}

/// Parse tool arguments into a typed struct with schema-aware, actionable errors.
///
/// Prefer [`parse_tool_args`] inside plugins so messages name the tool being called.
pub fn parse_args<T: DeserializeOwned + JsonSchema>(arguments: Value) -> Result<T, ToolError> {
    parse_arguments(None, &strict_schema::<T>(), arguments)
}

/// Parse arguments for a named tool, producing field-level contract errors with a hint.
pub fn parse_tool_args<T: DeserializeOwned + JsonSchema>(
    tool_name: &str,
    arguments: Value,
) -> Result<T, ToolError> {
    parse_arguments(Some(tool_name), &strict_schema::<T>(), arguments)
}

fn parse_arguments<T: DeserializeOwned>(
    tool_name: Option<&str>,
    schema: &Value,
    arguments: Value,
) -> Result<T, ToolError> {
    validate_arguments(tool_name, schema, &arguments)?;
    serde_json::from_value(arguments).map_err(|error| serde_args_error(tool_name, error))
}

fn validate_arguments(
    tool_name: Option<&str>,
    schema: &Value,
    arguments: &Value,
) -> Result<(), ToolError> {
    let label = tool_label(tool_name);
    let Some(object) = arguments.as_object() else {
        return Err(ToolError::new(
            ErrorCode::InvalidArgument,
            format!(
                "{label} expects a JSON object of arguments, got {}.",
                json_type(arguments)
            ),
        )
        .with_hint(format!(
            "pass arguments as a JSON object matching the tool's input schema and retry. {}",
            help_hint(tool_name)
        ))
        .retryable(true));
    };

    let properties = schema
        .get("properties")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    if schema.get("additionalProperties").and_then(Value::as_bool) == Some(false) {
        for key in object.keys() {
            if !properties.contains_key(key) {
                let allowed = allowed_argument_names(&properties);
                return Err(ToolError::new(
                    ErrorCode::InvalidArgument,
                    format!(
                        "{label} does not accept argument `{key}`. Allowed arguments: {allowed}."
                    ),
                )
                .with_field(key.clone())
                .with_hint(format!(
                    "remove `{key}` and retry with only the schema fields. {}",
                    help_hint(tool_name)
                ))
                .retryable(true));
            }
        }
    }

    let required: Vec<String> = schema
        .get("required")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    for field in &required {
        if !object.contains_key(field) {
            let description = properties
                .get(field)
                .and_then(|property| property.get("description"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let detail = if description.is_empty() {
                String::new()
            } else {
                format!(" ({description})")
            };
            return Err(ToolError::new(
                ErrorCode::MissingField,
                format!(
                    "{label} is missing required argument `{field}`{detail}. Required arguments: {}.",
                    required.join(", ")
                ),
            )
            .with_field(field.clone())
            .with_hint(format!(
                "provide `{field}` matching the input schema and retry. {}",
                help_hint(tool_name)
            ))
            .retryable(true));
        }
    }

    for (field, value) in object {
        if let Some(property_schema) = properties.get(field) {
            validate_argument_value(tool_name, field, property_schema, value)?;
        }
    }
    Ok(())
}

fn validate_argument_value(
    tool_name: Option<&str>,
    field: &str,
    schema: &Value,
    value: &Value,
) -> Result<(), ToolError> {
    let expected_types = schema_types(schema);
    if !expected_types.is_empty() {
        let null_allowed = expected_types.contains(&"null");
        if value.is_null() {
            if !null_allowed {
                return Err(type_error(tool_name, field, &expected_types, value));
            }
        } else if !expected_types.iter().any(|kind| type_matches(kind, value)) {
            return Err(type_error(tool_name, field, &expected_types, value));
        }
    }

    if let Some(values) = schema.get("enum").and_then(Value::as_array) {
        if !values.iter().any(|allowed| allowed == value) {
            let allowed = values
                .iter()
                .map(Value::to_string)
                .collect::<Vec<_>>()
                .join(", ");
            return Err(ToolError::new(
                ErrorCode::InvalidArgument,
                format!(
                    "{} argument `{field}` has an unsupported value {}. Allowed values: {allowed}.",
                    tool_label(tool_name),
                    value
                ),
            )
            .with_field(field.to_string())
            .with_hint(format!(
                "set `{field}` to one of the allowed values and retry. {}",
                help_hint(tool_name)
            ))
            .retryable(true));
        }
    }

    if let (Some(minimum), Some(number)) = (
        schema.get("minimum").and_then(Value::as_f64),
        value.as_f64(),
    ) {
        if number < minimum {
            return Err(ToolError::new(
                ErrorCode::InvalidArgument,
                format!(
                    "{} argument `{field}` must be >= {minimum} (got {number}).",
                    tool_label(tool_name)
                ),
            )
            .with_field(field.to_string())
            .with_hint(format!(
                "use a value of at least {minimum} for `{field}` and retry. {}",
                help_hint(tool_name)
            ))
            .retryable(true));
        }
    }

    if let (Some(min_length), Some(text)) = (
        schema.get("minLength").and_then(Value::as_u64),
        value.as_str(),
    ) {
        if (text.chars().count() as u64) < min_length {
            return Err(ToolError::new(
                ErrorCode::InvalidArgument,
                format!(
                    "{} argument `{field}` must be at least {min_length} characters long.",
                    tool_label(tool_name)
                ),
            )
            .with_field(field.to_string())
            .with_hint(format!(
                "provide at least {min_length} character(s) for `{field}` and retry. {}",
                help_hint(tool_name)
            ))
            .retryable(true));
        }
    }
    Ok(())
}

fn type_error(
    tool_name: Option<&str>,
    field: &str,
    expected_types: &[&str],
    actual: &Value,
) -> ToolError {
    let expected = expected_types.join(" or ");
    ToolError::new(
        ErrorCode::InvalidArgument,
        format!(
            "{} argument `{field}` must be {expected} (got {}).",
            tool_label(tool_name),
            describe_value(actual)
        ),
    )
    .with_field(field.to_string())
    .with_hint(format!(
        "provide `{field}` as {expected} matching the input schema and retry. {}",
        help_hint(tool_name)
    ))
    .retryable(true)
}

fn serde_args_error(tool_name: Option<&str>, error: serde_json::Error) -> ToolError {
    let message = error.to_string();
    let code = if message.starts_with("missing field") {
        ErrorCode::MissingField
    } else {
        ErrorCode::InvalidArgument
    };
    let field = first_backticked(&message);
    let mut error = ToolError::new(
        code,
        format!(
            "{} has invalid arguments: {message}.",
            tool_label(tool_name)
        ),
    )
    .retryable(true);
    if let Some(field) = field {
        error = error.with_field(field);
    }
    error.with_hint(format!(
        "fix the arguments to match the input schema and retry. {}",
        help_hint(tool_name)
    ))
}

fn tool_label(tool_name: Option<&str>) -> String {
    match tool_name {
        Some(name) => format!("`{name}`"),
        None => "tool arguments".to_string(),
    }
}

fn help_hint(tool_name: Option<&str>) -> String {
    match tool_name
        .and_then(|name| name.rsplit_once('_'))
        .map(|(resource, _)| format!("{resource}_help"))
    {
        Some(help) => format!("Call `{help}` for detailed usage/examples."),
        None => "Call the plugin's `<resource>_help` tool for detailed usage/examples.".to_string(),
    }
}

fn allowed_argument_names(properties: &serde_json::Map<String, Value>) -> String {
    if properties.is_empty() {
        "none (this tool takes no arguments)".to_string()
    } else {
        properties.keys().cloned().collect::<Vec<_>>().join(", ")
    }
}

fn schema_types(schema: &Value) -> Vec<&str> {
    match schema.get("type") {
        Some(Value::String(kind)) => vec![kind.as_str()],
        Some(Value::Array(kinds)) => kinds.iter().filter_map(Value::as_str).collect(),
        _ => Vec::new(),
    }
}

fn type_matches(expected: &str, value: &Value) -> bool {
    match expected {
        "null" => value.is_null(),
        "boolean" => value.is_boolean(),
        "string" => value.is_string(),
        "integer" => value.is_i64() || value.is_u64(),
        "number" => value.is_number(),
        "array" => value.is_array(),
        "object" => value.is_object(),
        _ => true,
    }
}

fn json_type(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(number) if number.is_i64() || number.is_u64() => "integer",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

fn describe_value(value: &Value) -> String {
    match value {
        Value::Null => "null".to_string(),
        Value::Bool(boolean) => format!("boolean `{boolean}`"),
        Value::Number(number) => format!("{} `{number}`", json_type(value)),
        Value::String(text) => {
            let mut chars = text.chars();
            let short: String = chars.by_ref().take(40).collect();
            if chars.next().is_some() {
                format!("string `{short}…`")
            } else {
                format!("string `{short}`")
            }
        }
        Value::Array(items) => format!("array ({} item(s))", items.len()),
        Value::Object(map) => format!("object ({} field(s))", map.len()),
    }
}

fn first_backticked(message: &str) -> Option<String> {
    let start = message.find('`')?;
    let rest = &message[start + 1..];
    let end = rest.find('`')?;
    if end == 0 {
        None
    } else {
        Some(rest[..end].to_string())
    }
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
