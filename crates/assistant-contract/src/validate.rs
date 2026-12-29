use std::collections::{BTreeMap, HashSet};
use std::sync::OnceLock;

use serde_json::Value;

use crate::manifest::Runtime;
use crate::names::{Permission, Verb};
use crate::tool::{PackageMetadata, RiskClass};

const SCHEMA_TYPE: &str = "type";
const SCHEMA_TYPE_OBJECT: &str = "object";
const SCHEMA_ADDITIONAL_PROPERTIES: &str = "additionalProperties";
const SCHEMA_PROPERTIES: &str = "properties";
const SCHEMA_REQUIRED: &str = "required";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
}

impl Severity {
    pub fn as_str(self) -> &'static str {
        match self {
            Severity::Error => "error",
            Severity::Warning => "warning",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub severity: Severity,
    pub code: &'static str,
    pub path: String,
    pub message: String,
}

impl Diagnostic {
    fn error(code: &'static str, path: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            severity: Severity::Error,
            code,
            path: path.into(),
            message: message.into(),
        }
    }

    fn warning(code: &'static str, path: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            severity: Severity::Warning,
            code,
            path: path.into(),
            message: message.into(),
        }
    }
}

pub fn has_errors(diagnostics: &[Diagnostic]) -> bool {
    diagnostics.iter().any(|d| d.severity == Severity::Error)
}

pub fn error_count(diagnostics: &[Diagnostic]) -> usize {
    diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .count()
}

fn is_lower_snake_ident(value: &str) -> bool {
    let mut chars = value.chars();
    match chars.next() {
        Some(first) if first.is_ascii_lowercase() => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

pub fn is_known_permission(permission: &str) -> bool {
    Permission::parse(permission).is_some()
}

/// Version-specific package validator.
pub type ContractValidator = fn(&PackageMetadata, Option<&str>) -> Vec<Diagnostic>;

/// Registry of contract validators supported concurrently by the host/linter.
#[derive(Debug, Clone, Default)]
pub struct ContractRegistry {
    validators: BTreeMap<&'static str, ContractValidator>,
}

impl ContractRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, version: &'static str, validator: ContractValidator) {
        self.validators.insert(version, validator);
    }

    pub fn supported_versions(&self) -> Vec<&'static str> {
        self.validators.keys().copied().collect()
    }

    pub fn supports(&self, version: &str) -> bool {
        self.validators.contains_key(version)
    }

    pub fn validate(
        &self,
        metadata: &PackageMetadata,
        target_contract: Option<&str>,
    ) -> Vec<Diagnostic> {
        let mut diagnostics = Vec::new();
        let supported = self.supported_versions().join(", ");
        if let Some(target) = target_contract {
            if !self.supports(target) {
                diagnostics.push(Diagnostic::error(
                    "unsupported_target_contract",
                    "manifest.contract",
                    format!(
                        "requested contract `{target}` is not supported (supported: {supported})"
                    ),
                ));
            }
        }
        let Some(validator) = self.validators.get(metadata.manifest.contract.as_str()) else {
            diagnostics.push(Diagnostic::error(
                "unsupported_contract",
                "manifest.contract",
                format!(
                    "contract `{}` is not supported (supported: {supported})",
                    metadata.manifest.contract
                ),
            ));
            return diagnostics;
        };
        diagnostics.extend(validator(metadata, target_contract));
        diagnostics
    }
}

/// Built-in registry containing every contract version supported by this build.
pub fn default_contract_registry() -> &'static ContractRegistry {
    static REGISTRY: OnceLock<ContractRegistry> = OnceLock::new();
    REGISTRY.get_or_init(|| {
        let mut registry = ContractRegistry::new();
        registry.register("0.1", validate_v0_1);
        registry
    })
}

/// Validate package metadata against the default multi-version contract registry.
pub fn validate_package(
    metadata: &PackageMetadata,
    target_contract: Option<&str>,
) -> Vec<Diagnostic> {
    default_contract_registry().validate(metadata, target_contract)
}

fn validate_v0_1(metadata: &PackageMetadata, target_contract: Option<&str>) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();
    let manifest = &metadata.manifest;

    if let Some(target) = target_contract {
        if manifest.contract != target {
            diagnostics.push(Diagnostic::error(
                "contract_mismatch",
                "manifest.contract",
                format!(
                    "package targets contract `{}`, but `{}` was requested",
                    manifest.contract, target
                ),
            ));
        }
    }

    // Identity fields.
    if !is_lower_snake_ident(&manifest.id) {
        diagnostics.push(Diagnostic::error(
            "invalid_id",
            "manifest.id",
            "id must match ^[a-z][a-z0-9_]*$",
        ));
    }
    if manifest.name.trim().is_empty() {
        diagnostics.push(Diagnostic::error(
            "empty_name",
            "manifest.name",
            "name must not be empty",
        ));
    }
    if manifest.version.trim().is_empty() {
        diagnostics.push(Diagnostic::error(
            "empty_version",
            "manifest.version",
            "version must not be empty",
        ));
    }

    // Runtime / architecture.
    match manifest.runtime {
        Runtime::Wasm => {
            match manifest.entry.as_deref() {
                Some(entry) if entry.ends_with(".wasm") => {}
                _ => diagnostics.push(Diagnostic::error(
                    "missing_entry",
                    "manifest.entry",
                    "wasm packages require an entry ending in `.wasm`",
                )),
            }
            if !manifest.architectures.iter().any(|a| a == "wasm32") {
                diagnostics.push(Diagnostic::error(
                    "missing_wasm_arch",
                    "manifest.architectures",
                    "wasm packages must declare `wasm32` in architectures",
                ));
            }
            if !manifest.bins.is_empty() {
                diagnostics.push(Diagnostic::error(
                    "unexpected_bins",
                    "manifest.bins",
                    "wasm packages must not declare native bins",
                ));
            }
        }
        Runtime::Native => {
            if manifest.architectures.is_empty() {
                diagnostics.push(Diagnostic::error(
                    "missing_architectures",
                    "manifest.architectures",
                    "native packages must declare supported architectures",
                ));
            }
            if manifest.bins.is_empty() {
                diagnostics.push(Diagnostic::error(
                    "missing_bins",
                    "manifest.bins",
                    "native packages must declare per-architecture binaries",
                ));
            }
            for arch in &manifest.architectures {
                if !manifest.bins.contains_key(arch) {
                    diagnostics.push(Diagnostic::error(
                        "missing_bin",
                        "manifest.bins",
                        format!("architecture `{arch}` has no binary entry in bins"),
                    ));
                }
            }
            for arch in manifest.bins.keys() {
                if !manifest.architectures.contains(arch) {
                    diagnostics.push(Diagnostic::error(
                        "undeclared_arch",
                        "manifest.architectures",
                        format!("bins declares `{arch}`, but it is missing from architectures"),
                    ));
                }
            }
            if manifest.entry.is_some() {
                diagnostics.push(Diagnostic::warning(
                    "ignored_entry",
                    "manifest.entry",
                    "native packages use bins; entry is ignored",
                ));
            }
        }
    }

    // Manifest permissions.
    let mut seen_permissions = HashSet::new();
    for (index, permission) in manifest.permissions.iter().enumerate() {
        if !seen_permissions.insert(permission.clone()) {
            diagnostics.push(Diagnostic::error(
                "duplicate_permission",
                format!("manifest.permissions[{index}]"),
                format!("permission `{permission}` is listed more than once"),
            ));
        }
        if !is_known_permission(permission) {
            diagnostics.push(Diagnostic::error(
                "unknown_permission",
                format!("manifest.permissions[{index}]"),
                format!("unknown permission `{permission}`"),
            ));
        }
    }

    // Tools.
    if metadata.tools.is_empty() {
        diagnostics.push(Diagnostic::error(
            "no_tools",
            "tools",
            "package must declare at least one tool",
        ));
    }

    let mut seen_tools = HashSet::new();
    let manifest_permissions: HashSet<&str> =
        manifest.permissions.iter().map(String::as_str).collect();

    for (index, tool) in metadata.tools.iter().enumerate() {
        let at = format!("tools[{index}]");
        if !seen_tools.insert(tool.name.clone()) {
            diagnostics.push(Diagnostic::error(
                "duplicate_tool",
                format!("{at}.name"),
                format!("duplicate tool name `{}`", tool.name),
            ));
        }

        let prefix = format!("{}_", manifest.id);
        let verb = if let Some(verb_text) = tool.name.strip_prefix(&prefix) {
            let parsed = Verb::parse(verb_text);
            if parsed.is_none() {
                diagnostics.push(Diagnostic::error(
                    "unknown_verb",
                    format!("{at}.name"),
                    format!("`{verb_text}` is not in the v0.1 verb vocabulary"),
                ));
            }
            parsed
        } else {
            diagnostics.push(Diagnostic::error(
                "tool_prefix",
                format!("{at}.name"),
                format!("tool name `{}` must start with `{prefix}`", tool.name),
            ));
            None
        };

        if tool.description.trim().is_empty() {
            diagnostics.push(Diagnostic::error(
                "empty_description",
                format!("{at}.description"),
                "tool description must not be empty",
            ));
        }

        validate_schema(
            &tool.input_schema,
            &format!("{at}.input_schema"),
            &mut diagnostics,
        );

        if tool.permissions.is_empty() && tool.name != format!("{}_help", manifest.id) {
            diagnostics.push(Diagnostic::warning(
                "no_permissions",
                format!("{at}.permissions"),
                "tool declares no required permission",
            ));
        }
        for (pindex, permission) in tool.permissions.iter().enumerate() {
            if !is_known_permission(permission) {
                diagnostics.push(Diagnostic::error(
                    "unknown_permission",
                    format!("{at}.permissions[{pindex}]"),
                    format!("unknown permission `{permission}`"),
                ));
            }
            if !manifest_permissions.contains(permission.as_str()) {
                diagnostics.push(Diagnostic::error(
                    "permission_not_in_manifest",
                    format!("{at}.permissions[{pindex}]"),
                    format!("permission `{permission}` is not declared in manifest.permissions"),
                ));
            }
        }

        match tool.risk {
            RiskClass::Read => {
                if !tool.read_only {
                    diagnostics.push(Diagnostic::error(
                        "risk_annotation",
                        format!("{at}.read_only"),
                        "read-risk tools must have read_only = true",
                    ));
                }
                if tool.destructive {
                    diagnostics.push(Diagnostic::error(
                        "risk_annotation",
                        format!("{at}.destructive"),
                        "read-risk tools must have destructive = false",
                    ));
                }
            }
            RiskClass::Write => {
                if tool.read_only {
                    diagnostics.push(Diagnostic::error(
                        "risk_annotation",
                        format!("{at}.read_only"),
                        "write-risk tools must have read_only = false",
                    ));
                }
            }
            RiskClass::Dangerous => {
                if tool.read_only {
                    diagnostics.push(Diagnostic::error(
                        "risk_annotation",
                        format!("{at}.read_only"),
                        "dangerous tools must have read_only = false",
                    ));
                }
            }
        }

        if matches!(verb, Some(Verb::Delete | Verb::Send)) {
            if tool.risk != RiskClass::Dangerous {
                diagnostics.push(Diagnostic::error(
                    "dangerous_verb_risk",
                    format!("{at}.risk"),
                    "delete/send tools must be classified as dangerous",
                ));
            }
            if tool.read_only {
                diagnostics.push(Diagnostic::error(
                    "dangerous_verb_annotations",
                    format!("{at}.read_only"),
                    "delete/send tools must have read_only = false",
                ));
            }
        }

        if verb == Some(Verb::Help) {
            if tool.risk != RiskClass::Read || !tool.read_only || tool.destructive {
                diagnostics.push(Diagnostic::error(
                    "help_tool_contract",
                    at.clone(),
                    "help tool must be read-risk, read_only = true, destructive = false",
                ));
            }
            if !tool.permissions.is_empty() {
                diagnostics.push(Diagnostic::warning(
                    "help_permissions",
                    format!("{at}.permissions"),
                    "help tool should not require permissions",
                ));
            }
        }
    }

    let expected_help = format!("{}_help", manifest.id);
    if !metadata.tools.iter().any(|tool| tool.name == expected_help) {
        diagnostics.push(Diagnostic::error(
            "missing_help_tool",
            "tools",
            format!("package must expose `{expected_help}`"),
        ));
    }

    diagnostics
}

fn validate_schema(schema: &Value, path: &str, diagnostics: &mut Vec<Diagnostic>) {
    let Some(object) = schema.as_object() else {
        diagnostics.push(Diagnostic::error(
            "schema_not_object",
            path,
            "input schema must be a JSON object",
        ));
        return;
    };

    if object.get(SCHEMA_TYPE).and_then(Value::as_str) != Some(SCHEMA_TYPE_OBJECT) {
        diagnostics.push(Diagnostic::error(
            "schema_type",
            format!("{path}.{SCHEMA_TYPE}"),
            "input schema type must be `object`",
        ));
    }
    if object.get(SCHEMA_ADDITIONAL_PROPERTIES) != Some(&Value::Bool(false)) {
        diagnostics.push(Diagnostic::error(
            "schema_not_strict",
            format!("{path}.{SCHEMA_ADDITIONAL_PROPERTIES}"),
            "input schema must set additionalProperties: false",
        ));
    }
    let Some(properties) = object.get(SCHEMA_PROPERTIES).and_then(Value::as_object) else {
        diagnostics.push(Diagnostic::error(
            "schema_properties",
            format!("{path}.{SCHEMA_PROPERTIES}"),
            "input schema must contain a properties object",
        ));
        return;
    };
    if let Some(required) = object.get(SCHEMA_REQUIRED) {
        match required.as_array() {
            Some(fields) => {
                for field in fields {
                    match field.as_str() {
                        Some(name) if properties.contains_key(name) => {}
                        Some(name) => diagnostics.push(Diagnostic::error(
                            "schema_required_unknown",
                            format!("{path}.{SCHEMA_REQUIRED}"),
                            format!("required field `{name}` is not defined in properties"),
                        )),
                        None => diagnostics.push(Diagnostic::error(
                            "schema_required_type",
                            format!("{path}.{SCHEMA_REQUIRED}"),
                            "required entries must be strings",
                        )),
                    }
                }
            }
            None => diagnostics.push(Diagnostic::error(
                "schema_required_type",
                format!("{path}.{SCHEMA_REQUIRED}"),
                "required must be an array of field names",
            )),
        }
    }
}

impl crate::manifest::Manifest {
    /// Human-readable architecture summary used by docs/help.
    pub fn architecture_summary(&self) -> String {
        self.architectures.join(", ")
    }
}
