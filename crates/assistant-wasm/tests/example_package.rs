use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use assistant_capabilities::HostCapabilities;
use assistant_contract::{Capability, PackageMetadata, Plugin};
use assistant_core::{
    AutoConfirm, Core, ModelAction, PluginRegistry, ScriptedModel, TranscriptItem,
};
use assistant_wasm::{WasmPlugin, WasmPluginConfig};
use serde_json::{json, Value};
use tempfile::tempdir;

fn package_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/wasm-example-plugin/package")
}

fn load_metadata() -> PackageMetadata {
    let path = package_dir().join("metadata.json");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("read {}: {error}", path.display()));
    serde_json::from_str(&text).unwrap()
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

fn run_turn(core: &mut Core, tool: &str, arguments: Value) -> assistant_contract::ToolResult {
    let mut model = ScriptedModel::new([
        ModelAction::CallTool {
            name: tool.into(),
            arguments,
        },
        ModelAction::Reply("done".into()),
    ]);
    let mut confirmation = AutoConfirm::new(true);
    let reply = core
        .handle_user_message(&mut model, "use example plugin", &mut confirmation)
        .unwrap();
    assert_eq!(reply, "done");
    core.transcript()
        .iter()
        .rev()
        .find_map(|item| match item {
            TranscriptItem::ToolResult { result, .. } => Some(result.clone()),
            _ => None,
        })
        .unwrap()
}

#[test]
fn compiled_example_plugin_reads_note_through_core() {
    let dir = tempdir().unwrap();
    let capabilities = capabilities_with_shopping_note(dir.path());
    let metadata = load_metadata();
    let plugin = WasmPlugin::from_package_dir_with_capabilities(
        &metadata,
        package_dir(),
        capabilities,
        WasmPluginConfig::default(),
    )
    .unwrap();
    let mut registry = PluginRegistry::new();
    registry
        .register_with_all_permissions(Box::new(plugin))
        .unwrap();
    let mut core = Core::new(registry);

    let result = run_turn(&mut core, "example_get", json!({"id": "Shopping"}));
    assert!(result.ok, "{:?}", result.error);
    let data = result.data.unwrap();
    assert_eq!(data["note"]["body"], "milk and bread");
}

#[test]
fn compiled_example_plugin_appends_and_help_is_generated() {
    let dir = tempdir().unwrap();
    let capabilities = capabilities_with_shopping_note(dir.path());
    let metadata = load_metadata();
    let plugin = WasmPlugin::from_package_dir_with_capabilities(
        &metadata,
        package_dir(),
        capabilities.clone(),
        WasmPluginConfig::default(),
    )
    .unwrap();
    let mut registry = PluginRegistry::new();
    registry
        .register_with_all_permissions(Box::new(plugin))
        .unwrap();
    let mut core = Core::new(registry);

    let appended = run_turn(
        &mut core,
        "example_append",
        json!({"id": "Shopping", "text": "eggs"}),
    );
    assert!(appended.ok, "{:?}", appended.error);

    let note = capabilities
        .lock()
        .unwrap()
        .dispatch(Capability::NotesGet, json!({"id": "Shopping"}));
    assert!(note.ok, "{:?}", note.error);
    assert_eq!(note.data.unwrap()["note"]["body"], "milk and bread\neggs");

    let help = run_turn(&mut core, "example_help", json!({}));
    assert!(help.ok, "{:?}", help.error);
    let markdown = help.data.unwrap()["markdown"].as_str().unwrap().to_string();
    assert!(markdown.contains("# Example WASM Plugin (`example`)"));
    assert!(markdown.contains("### `example_append`"));
}

#[test]
fn compiled_example_plugin_denies_when_permission_not_granted() {
    let dir = tempdir().unwrap();
    let capabilities = capabilities_with_shopping_note(dir.path());
    let metadata = load_metadata();
    let mut plugin = WasmPlugin::from_package_dir_with_capabilities(
        &metadata,
        package_dir(),
        capabilities,
        WasmPluginConfig::default(),
    )
    .unwrap();
    plugin.set_granted_permissions(&[]);
    let denied = plugin.call("example_get", json!({"id": "Shopping"}));
    assert!(!denied.ok);
    assert_eq!(
        denied.error.unwrap().code,
        assistant_contract::ErrorCode::PermissionDenied
    );
}
