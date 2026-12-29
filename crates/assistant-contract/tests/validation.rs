use assistant_contract::{
    default_contract_registry, has_errors, help_response, parse_args, parse_tool_args, render_help,
    strict_schema, tool_metadata, validate_package, ContractRegistry, Diagnostic, ErrorCode,
    Manifest, PackageMetadata, Permission, RiskClass, Runtime, ToolError, ToolResult,
};
use schemars::JsonSchema;
use serde::Deserialize;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct EmptyArgs {}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct EchoArgs {
    #[allow(dead_code)]
    text: String,
}

fn valid_package() -> PackageMetadata {
    let mut manifest = Manifest::new(
        "demo",
        "Demo",
        Runtime::Wasm,
        ["wasm32"],
        [Permission::NotesRead, Permission::NotesWrite],
    );
    manifest.entry = Some("demo.wasm".to_string());
    let tools = vec![
        tool_metadata(
            "demo_help",
            "Help",
            strict_schema::<EmptyArgs>(),
            RiskClass::Read,
            &[],
            true,
            false,
            true,
            false,
        ),
        tool_metadata(
            "demo_get",
            "Read something",
            strict_schema::<EmptyArgs>(),
            RiskClass::Read,
            &[Permission::NotesRead],
            true,
            false,
            true,
            false,
        ),
        tool_metadata(
            "demo_create",
            "Write something",
            strict_schema::<EchoArgs>(),
            RiskClass::Write,
            &[Permission::NotesWrite],
            false,
            false,
            false,
            false,
        ),
        tool_metadata(
            "demo_delete",
            "Delete something",
            strict_schema::<EmptyArgs>(),
            RiskClass::Dangerous,
            &[Permission::NotesWrite],
            false,
            true,
            false,
            false,
        ),
    ];
    PackageMetadata::new(manifest, tools)
}

#[test]
fn valid_package_has_no_errors() {
    let diagnostics = validate_package(&valid_package(), None);
    assert!(
        !diagnostics
            .iter()
            .any(|d| d.severity == assistant_contract::Severity::Error),
        "{diagnostics:?}"
    );
}

#[test]
fn strict_schema_sets_additional_properties_false() {
    let schema = strict_schema::<EchoArgs>();
    assert_eq!(schema["type"], "object");
    assert_eq!(schema["additionalProperties"], false);
    assert_eq!(schema["required"][0], "text");
}

#[test]
fn rejects_unknown_permission_and_non_manifest_permission() {
    let mut package = valid_package();
    package.manifest.permissions = vec!["notes.read".into(), "bogus.perm".into()];
    let diagnostics = validate_package(&package, None);
    assert!(diagnostics.iter().any(|d| d.code == "unknown_permission"));
    // demo_read required notes.read (ok), demo_write requires notes.write (no longer in manifest)
    assert!(diagnostics
        .iter()
        .any(|d| d.code == "permission_not_in_manifest"));

    package.manifest.permissions = vec!["notes.read".into(), "notes.write".into()];
    package.tools[1].permissions = vec!["notes.write".into()];
    let diagnostics = validate_package(&package, None);
    assert!(!diagnostics
        .iter()
        .any(|d| d.code == "permission_not_in_manifest"));
}

#[test]
fn rejects_non_strict_schema_and_bad_names() {
    let mut package = valid_package();
    package.tools[1].input_schema["additionalProperties"] = serde_json::Value::Bool(true);
    package.tools[2].name = "wrong_create".to_string();
    let diagnostics = validate_package(&package, None);
    assert!(diagnostics.iter().any(|d| d.code == "schema_not_strict"));
    assert!(diagnostics.iter().any(|d| d.code == "tool_prefix"));
}

#[test]
fn requires_help_tool_and_dangerous_annotations() {
    let mut package = valid_package();
    package.tools.retain(|tool| tool.name != "demo_help");
    package.tools[1].risk = RiskClass::Write; // demo_delete after retain? index 2 now? find by name instead
    let delete = package
        .tools
        .iter_mut()
        .find(|tool| tool.name == "demo_delete")
        .unwrap();
    delete.risk = RiskClass::Write;
    delete.read_only = false;
    let diagnostics = validate_package(&package, None);
    assert!(diagnostics.iter().any(|d| d.code == "missing_help_tool"));
    assert!(diagnostics.iter().any(|d| d.code == "dangerous_verb_risk"));
}

#[test]
fn rejects_contract_mismatch_and_bad_wasm_entry() {
    let mut package = valid_package();
    package.manifest.contract = "0.1".into();
    package.manifest.entry = Some("demo.bin".into());
    let diagnostics = validate_package(&package, Some("0.2"));
    assert!(diagnostics.iter().any(|d| d.code == "contract_mismatch"));
    assert!(diagnostics.iter().any(|d| d.code == "missing_entry"));
}

#[test]
fn parse_args_maps_errors_to_contract_error_codes() {
    let missing: Result<EchoArgs, ToolError> = parse_args(serde_json::json!({}));
    assert_eq!(missing.unwrap_err().code, ErrorCode::MissingField);

    let extra: Result<EchoArgs, ToolError> =
        parse_args(serde_json::json!({"text": "hi", "extra": true}));
    assert_eq!(extra.unwrap_err().code, ErrorCode::InvalidArgument);
}

#[test]
fn parse_tool_args_errors_name_field_and_recovery_hint() {
    let missing: ToolError =
        parse_tool_args::<EchoArgs>("demo_create", serde_json::json!({})).unwrap_err();
    assert_eq!(missing.code, ErrorCode::MissingField);
    assert_eq!(missing.field.as_deref(), Some("text"));
    assert!(missing.message.contains("`demo_create`"));
    assert!(missing.message.contains("`text`"));
    assert!(missing.message.contains("Hint:"));
    assert!(missing.message.contains("`demo_help`"));
    assert!(missing.retryable);

    let extra: ToolError = parse_tool_args::<EchoArgs>(
        "demo_create",
        serde_json::json!({"text": "hi", "extra": true}),
    )
    .unwrap_err();
    assert_eq!(extra.code, ErrorCode::InvalidArgument);
    assert_eq!(extra.field.as_deref(), Some("extra"));
    assert!(extra.message.contains("Allowed arguments: text"));
    assert!(extra.message.contains("Hint:"));
    assert!(extra.retryable);

    let wrong_type: ToolError =
        parse_tool_args::<EchoArgs>("demo_create", serde_json::json!({"text": 42})).unwrap_err();
    assert_eq!(wrong_type.code, ErrorCode::InvalidArgument);
    assert_eq!(wrong_type.field.as_deref(), Some("text"));
    assert!(wrong_type.message.contains("must be string"));
    assert!(wrong_type.message.contains("Hint:"));

    let not_object: ToolError =
        parse_tool_args::<EchoArgs>("demo_create", serde_json::json!("raw")).unwrap_err();
    assert_eq!(not_object.code, ErrorCode::InvalidArgument);
    assert!(not_object.message.contains("expects a JSON object"));
    assert!(not_object.message.contains("Hint:"));
}

#[test]
fn help_rendering_contains_tools_filter_and_recovery_guidance() {
    let package = valid_package();
    let full = render_help(&package, None);
    assert!(full.contains("`demo_create`"));
    assert!(full.contains("`demo_get`"));
    assert!(full.contains("## Errors and recovery"));
    assert!(full.contains("`missing_field` / `invalid_argument`"));
    assert!(full.contains("Example arguments:"));
    assert!(full.contains("Arguments:"));
    assert!(full.contains("`text` (string, required)"));
    let filtered = render_help(&package, Some("demo_create"));
    assert!(filtered.contains("`demo_create`"));
    assert!(!filtered.contains("### `demo_get`"));
}

#[test]
fn help_response_rejects_unknown_filter_with_available_tools_and_hint() {
    let package = valid_package();
    let ok = help_response(&package, serde_json::json!({}));
    assert!(ok.ok);
    let markdown = ok.data.unwrap()["markdown"].as_str().unwrap().to_string();
    assert!(markdown.contains("`demo_help`"));

    let error = help_response(&package, serde_json::json!({"tool": "nope"}));
    assert!(!error.ok);
    let error = error.error.unwrap();
    assert_eq!(error.code, ErrorCode::NotFound);
    assert_eq!(error.field.as_deref(), Some("tool"));
    assert!(error.message.contains("Available `demo` tools:"));
    assert!(error.message.contains("demo_create"));
    assert!(error.message.contains("Hint:"));
    assert!(error.retryable);
}

#[test]
fn contract_registry_supports_multiple_versions_concurrently() {
    fn fake_v2(_metadata: &PackageMetadata, _target: Option<&str>) -> Vec<Diagnostic> {
        Vec::new()
    }

    let mut registry: ContractRegistry = default_contract_registry().clone();
    registry.register("0.2", fake_v2);
    assert_eq!(registry.supported_versions(), vec!["0.1", "0.2"]);

    // Old version still validates through its original validator.
    let v1 = valid_package();
    assert!(!has_errors(&registry.validate(&v1, None)));

    // New version uses its own validator.
    let mut v2 = valid_package();
    v2.manifest.contract = "0.2".to_string();
    assert!(!has_errors(&registry.validate(&v2, None)));
    assert!(!has_errors(&registry.validate(&v2, Some("0.2"))));

    // Target mismatch still reported for a 0.1 package checked as 0.2.
    let mismatch = registry.validate(&v1, Some("0.2"));
    assert!(mismatch.iter().any(|d| d.code == "contract_mismatch"));

    // Unknown package version is rejected with supported list.
    let mut v3 = valid_package();
    v3.manifest.contract = "9.9".to_string();
    let diagnostics = registry.validate(&v3, None);
    assert!(diagnostics.iter().any(|d| d.code == "unsupported_contract"));
    assert!(diagnostics
        .iter()
        .any(|d| d.message.contains("0.1") && d.message.contains("0.2")));

    // Default registry does not know 0.2 yet.
    let default = default_contract_registry();
    assert!(default.supports("0.1"));
    assert!(!default.supports("0.2"));
    assert!(default
        .validate(&v2, None)
        .iter()
        .any(|d| d.code == "unsupported_contract"));
}

#[test]
fn tool_result_shapes_are_stable() {
    let ok = ToolResult::success(serde_json::json!({"x": 1}));
    let value = serde_json::to_value(&ok).unwrap();
    assert_eq!(value["ok"], true);
    assert!(value.get("error").is_none());

    let err = ToolResult::failure(ToolError::new(ErrorCode::NotFound, "missing"));
    let value = serde_json::to_value(&err).unwrap();
    assert_eq!(value["ok"], false);
    assert!(value.get("data").is_none());
    assert_eq!(value["error"]["code"], "not_found");
}
