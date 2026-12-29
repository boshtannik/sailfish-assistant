use assistant_contract::{
    strict_schema, tool_metadata, ErrorCode, Manifest, PackageMetadata, Permission, Plugin,
    RiskClass, Runtime,
};
use assistant_core::{
    AutoConfirm, Core, ModelAction, PluginRegistry, ScriptedModel, TranscriptItem,
};
use assistant_wasm::{WasmPlugin, WasmPluginConfig, WasmPluginError};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct EmptyArgs {}

fn demo_metadata() -> PackageMetadata {
    let mut manifest = Manifest::new(
        "demo",
        "Demo",
        Runtime::Wasm,
        ["wasm32"],
        [Permission::NotesRead],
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
            "Get something from the demo plugin",
            strict_schema::<EmptyArgs>(),
            RiskClass::Read,
            &[Permission::NotesRead],
            true,
            false,
            true,
            false,
        ),
    ];
    PackageMetadata::new(manifest, tools)
}

const SUCCESS_WAT: &str = r#"
(module
  (memory (export "memory") 1)
  (data (i32.const 1024) "{\"ok\":true,\"data\":{\"echo\":\"wasm\"}}")
  (global $next (mut i32) (i32.const 2048))
  (func (export "alloc") (param $len i32) (result i32)
    (local $ptr i32)
    (local.set $ptr (global.get $next))
    (global.set $next (i32.add (local.get $ptr) (local.get $len)))
    (local.get $ptr))
  (func (export "dealloc") (param i32 i32))
  (func (export "call_tool") (param $ptr i32) (param $len i32) (result i64)
    (i64.or
      (i64.shl (i64.extend_i32_u (i32.const 1024)) (i64.const 32))
      (i64.extend_i32_u (i32.const 34))))
)
"#;

#[test]
fn loads_wasm_and_returns_tool_result() {
    let metadata = demo_metadata();
    let mut plugin = WasmPlugin::from_bytes(
        &metadata,
        SUCCESS_WAT.as_bytes(),
        WasmPluginConfig::default(),
    )
    .unwrap();
    let result = plugin.call("demo_get", json!({}));
    assert!(result.ok, "{:?}", result.error);
    assert_eq!(result.data.unwrap()["echo"], "wasm");
}

#[test]
fn integrates_with_core_and_registry() {
    let metadata = demo_metadata();
    let plugin = WasmPlugin::from_bytes(
        &metadata,
        SUCCESS_WAT.as_bytes(),
        WasmPluginConfig::default(),
    )
    .unwrap();
    let mut registry = PluginRegistry::new();
    registry
        .register_with_all_permissions(Box::new(plugin))
        .unwrap();
    let mut core = Core::new(registry);
    let mut model = ScriptedModel::new([
        ModelAction::CallTool {
            name: "demo_get".into(),
            arguments: json!({}),
        },
        ModelAction::Reply("done".into()),
    ]);
    let mut confirmation = AutoConfirm::new(true);
    let reply = core
        .handle_user_message(&mut model, "get it", &mut confirmation)
        .unwrap();
    assert_eq!(reply, "done");
    let tool_result = core
        .transcript()
        .iter()
        .find_map(|item| match item {
            TranscriptItem::ToolResult { result, .. } => Some(result.clone()),
            _ => None,
        })
        .unwrap();
    assert!(tool_result.ok);
    assert_eq!(tool_result.data.unwrap()["echo"], "wasm");
}

#[test]
fn rejects_missing_export() {
    let wat = r#"
    (module
      (memory (export "memory") 1)
      (func (export "alloc") (param i32) (result i32) (i32.const 0))
      (func (export "dealloc") (param i32 i32))
    )"#;
    let error = WasmPlugin::from_bytes(
        &demo_metadata(),
        wat.as_bytes(),
        WasmPluginConfig::default(),
    )
    .err()
    .unwrap();
    assert!(matches!(error, WasmPluginError::Load(_)));
    assert!(error.to_string().contains("call_tool"));
}

#[test]
fn infinite_loop_runs_out_of_fuel() {
    let wat = r#"
    (module
      (memory (export "memory") 1)
      (func (export "alloc") (param i32) (result i32) (i32.const 0))
      (func (export "dealloc") (param i32 i32))
      (func (export "call_tool") (param i32 i32) (result i64)
        (loop $forever (br $forever))
        (i64.const 0))
    )"#;
    let config = WasmPluginConfig {
        fuel_per_call: 10_000,
        ..WasmPluginConfig::default()
    };
    let mut plugin = WasmPlugin::from_bytes(&demo_metadata(), wat.as_bytes(), config).unwrap();
    let result = plugin.call("demo_get", json!({}));
    assert!(!result.ok);
    let error = result.error.unwrap();
    assert_eq!(error.code, ErrorCode::Failed);
    assert!(
        error.message.contains("call_tool trapped"),
        "{}",
        error.message
    );
    // The plugin must still be callable after a trap (fuel is reset per call).
    let second = plugin.call("demo_get", json!({}));
    assert!(!second.ok);
}

#[test]
fn invalid_json_response_becomes_structured_failure() {
    let bad = "not-json";
    let wat = format!(
        r#"
        (module
          (memory (export "memory") 1)
          (data (i32.const 1024) "{bad}")
          (func (export "alloc") (param i32) (result i32) (i32.const 2048))
          (func (export "dealloc") (param i32 i32))
          (func (export "call_tool") (param i32 i32) (result i64)
            (i64.or
              (i64.shl (i64.extend_i32_u (i32.const 1024)) (i64.const 32))
              (i64.extend_i32_u (i32.const {len}))))
        )"#,
        len = bad.len()
    );
    let mut plugin = WasmPlugin::from_bytes(
        &demo_metadata(),
        wat.as_bytes(),
        WasmPluginConfig::default(),
    )
    .unwrap();
    let result = plugin.call("demo_get", json!({}));
    assert!(!result.ok);
    let error = result.error.unwrap();
    assert_eq!(error.code, ErrorCode::Failed);
    assert!(error.message.contains("invalid ToolResult JSON"));
}

#[test]
fn accepts_wat_or_wasm_bytes_and_loads_from_package_dir() {
    let directory = tempfile::tempdir().unwrap();
    let metadata = demo_metadata();
    std::fs::write(directory.path().join("demo.wasm"), SUCCESS_WAT).unwrap();
    let mut plugin =
        WasmPlugin::from_package_dir(&metadata, directory.path(), WasmPluginConfig::default())
            .unwrap();
    assert!(plugin.call("demo_get", json!({})).ok);

    let mut bad_metadata = metadata.clone();
    bad_metadata.manifest.entry = Some("../escape.wasm".to_string());
    assert!(matches!(
        WasmPlugin::from_package_dir(&bad_metadata, directory.path(), WasmPluginConfig::default()),
        Err(WasmPluginError::InvalidEntry(_))
    ));
}

#[test]
fn rejects_non_wasm_manifest() {
    let mut metadata = demo_metadata();
    metadata.manifest.runtime = Runtime::Native;
    metadata.manifest.entry = None;
    metadata.manifest.architectures = vec!["x86_64".to_string()];
    metadata
        .manifest
        .bins
        .insert("x86_64".to_string(), "bin/demo".to_string());
    let error = WasmPlugin::from_bytes(
        &metadata,
        SUCCESS_WAT.as_bytes(),
        WasmPluginConfig::default(),
    )
    .err()
    .unwrap();
    assert!(matches!(error, WasmPluginError::NotWasm));
}

#[allow(dead_code)]
fn _unused(_: Value) {}
