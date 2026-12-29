use std::sync::{Arc, Mutex};

use assistant_capabilities::HostCapabilities;
use assistant_contract::{
    strict_schema, tool_metadata, Capability, ErrorCode, Manifest, PackageMetadata, Permission,
    Plugin, RiskClass, Runtime,
};
use assistant_core::{
    AutoConfirm, Core, ModelAction, PluginRegistry, ScriptedModel, TranscriptItem,
};
use assistant_wasm::{WasmPlugin, WasmPluginConfig};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{json, Value};
use tempfile::tempdir;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct EmptyArgs {}

fn demo_metadata() -> PackageMetadata {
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
            "Get a note through the host capability bridge",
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

fn capability_wat(request: Value) -> String {
    let request = serde_json::to_string(&request).unwrap();
    let len = request.len();
    let escaped = request.replace('\\', "\\\\").replace('"', "\\\"");
    format!(
        r#"
(module
  (import "sailfish" "capability" (func $cap (param i32 i32 i32 i32) (result i32)))
  (memory (export "memory") 2)
  (data (i32.const 1024) "{escaped}")
  (func (export "alloc") (param i32) (result i32) (i32.const 4096))
  (func (export "dealloc") (param i32 i32))
  (func (export "call_tool") (param i32 i32) (result i64)
    (local $len i32)
    (local.set $len
      (call $cap
        (i32.const 1024)
        (i32.const {len})
        (i32.const 4096)
        (i32.const 65536)))
    (if (result i64)
      (i32.gt_s (local.get $len) (i32.const 0))
      (then
        (i64.or
          (i64.shl (i64.extend_i32_u (i32.const 4096)) (i64.const 32))
          (i64.extend_i32_u (local.get $len))))
      (else (i64.const 0))))
)
"#
    )
}

fn capabilities_with_shopping_note(root: &std::path::Path) -> Arc<Mutex<HostCapabilities>> {
    let capabilities = Arc::new(Mutex::new(HostCapabilities::new(root).unwrap()));
    let result = capabilities.lock().unwrap().dispatch(
        Capability::NotesCreate,
        json!({"title": "Shopping", "body": "milk and bread"}),
    );
    assert!(result.ok, "{:?}", result.error);
    capabilities
}

#[test]
fn wasm_plugin_reads_note_via_host_capability_through_core() {
    let dir = tempdir().unwrap();
    let capabilities = capabilities_with_shopping_note(dir.path());
    let wat = capability_wat(json!({
        "capability": "notes.get",
        "arguments": {"id": "Shopping"}
    }));
    let plugin = WasmPlugin::from_bytes_with_capabilities(
        &demo_metadata(),
        wat.as_bytes(),
        capabilities,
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
        .handle_user_message(&mut model, "read my note", &mut confirmation)
        .unwrap();
    assert_eq!(reply, "done");
    let result = core
        .transcript()
        .iter()
        .find_map(|item| match item {
            TranscriptItem::ToolResult { result, .. } => Some(result.clone()),
            _ => None,
        })
        .unwrap();
    assert!(result.ok, "{:?}", result.error);
    let data = result.data.unwrap();
    assert_eq!(data["note"]["id"], "Shopping");
    assert_eq!(data["note"]["body"], "milk and bread");
}

#[test]
fn host_capability_checks_effective_permission_grants() {
    let dir = tempdir().unwrap();
    let capabilities = capabilities_with_shopping_note(dir.path());
    let wat = capability_wat(json!({
        "capability": "notes.get",
        "arguments": {"id": "Shopping"}
    }));
    let mut plugin = WasmPlugin::from_bytes_with_capabilities(
        &demo_metadata(),
        wat.as_bytes(),
        capabilities,
        WasmPluginConfig::default(),
    )
    .unwrap();

    // No grants: the WASM host import must refuse the capability.
    plugin.set_granted_permissions(&[]);
    let denied = plugin.call("demo_get", json!({}));
    assert!(!denied.ok);
    let error = denied.error.unwrap();
    assert_eq!(error.code, ErrorCode::PermissionDenied);
    assert!(
        error.message.contains("missing permission `notes.read`"),
        "{}",
        error.message
    );

    // After grant: same module call succeeds.
    plugin.set_granted_permissions(&["notes.read".to_string()]);
    let allowed = plugin.call("demo_get", json!({}));
    assert!(allowed.ok, "{:?}", allowed.error);
    assert_eq!(allowed.data.unwrap()["note"]["body"], "milk and bread");
}

#[test]
fn unknown_capability_returns_not_found_envelope() {
    let dir = tempdir().unwrap();
    let capabilities = capabilities_with_shopping_note(dir.path());
    let wat = capability_wat(json!({
        "capability": "notes.delete_everything",
        "arguments": {"id": "Shopping"}
    }));
    let mut plugin = WasmPlugin::from_bytes_with_capabilities(
        &demo_metadata(),
        wat.as_bytes(),
        capabilities,
        WasmPluginConfig::default(),
    )
    .unwrap();
    plugin.set_granted_permissions(&["notes.read".to_string(), "notes.write".to_string()]);
    let result = plugin.call("demo_get", json!({}));
    assert!(!result.ok);
    assert_eq!(result.error.unwrap().code, ErrorCode::NotFound);
}
