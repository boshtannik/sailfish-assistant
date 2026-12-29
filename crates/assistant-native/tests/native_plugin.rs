use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::time::Duration;

use assistant_contract::{
    host_architecture, strict_schema, tool_metadata, ErrorCode, Manifest, PackageMetadata,
    Permission, Plugin, RiskClass, Runtime,
};
use assistant_native::{NativePlugin, NativePluginConfig, NativePluginError};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;
use tempfile::tempdir;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct EmptyArgs {}

fn metadata_for(arch: &str, script_rel: &str) -> PackageMetadata {
    let mut manifest = Manifest::new(
        "native_demo",
        "Native Demo",
        Runtime::Native,
        [arch],
        [Permission::NotesRead],
    );
    let mut bins = BTreeMap::new();
    bins.insert(arch.to_string(), script_rel.to_string());
    manifest.bins = bins;
    let tools = vec![
        tool_metadata(
            "native_demo_help",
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
            "native_demo_get",
            "Get",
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

fn write_script(dir: &Path, rel: &str, content: &str) {
    let path = dir.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, content).unwrap();
    let mut perms = fs::metadata(&path).unwrap().permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&path, perms).unwrap();
}

#[test]
fn spawns_native_binary_and_parses_tool_result() {
    let dir = tempdir().unwrap();
    write_script(
        dir.path(),
        "bin/plugin.sh",
        "#!/bin/sh\ncat >/dev/null\nprintf '%s' '{\"ok\":true,\"data\":{\"echo\":\"native\"}}'\n",
    );
    let arch = host_architecture();
    let metadata = metadata_for(arch, "bin/plugin.sh");
    let mut plugin =
        NativePlugin::from_package_dir(&metadata, dir.path(), arch, NativePluginConfig::default())
            .unwrap();
    let result = plugin.call("native_demo_get", json!({}));
    assert!(result.ok, "{:?}", result.error);
    assert_eq!(result.data.unwrap()["echo"], "native");
}

#[test]
fn times_out_a_hung_native_binary() {
    let dir = tempdir().unwrap();
    write_script(dir.path(), "bin/hang.sh", "#!/bin/sh\nexec sleep 2\n");
    let arch = host_architecture();
    let metadata = metadata_for(arch, "bin/hang.sh");
    let config = NativePluginConfig {
        timeout: Duration::from_millis(100),
        ..NativePluginConfig::default()
    };
    let mut plugin = NativePlugin::from_package_dir(&metadata, dir.path(), arch, config).unwrap();
    let result = plugin.call("native_demo_get", json!({}));
    assert!(!result.ok);
    let error = result.error.unwrap();
    assert_eq!(error.code, ErrorCode::Failed);
    assert!(error.message.contains("timed out"), "{}", error.message);
}

#[test]
fn non_zero_exit_reports_status_and_stderr() {
    let dir = tempdir().unwrap();
    write_script(
        dir.path(),
        "bin/fail.sh",
        "#!/bin/sh\ncat >/dev/null\necho boom >&2\nexit 3\n",
    );
    let arch = host_architecture();
    let metadata = metadata_for(arch, "bin/fail.sh");
    let mut plugin =
        NativePlugin::from_package_dir(&metadata, dir.path(), arch, NativePluginConfig::default())
            .unwrap();
    let result = plugin.call("native_demo_get", json!({}));
    assert!(!result.ok);
    let error = result.error.unwrap();
    assert_eq!(error.code, ErrorCode::Failed);
    assert!(error.message.contains("exited with"), "{}", error.message);
    assert!(error.message.contains("boom"), "{}", error.message);
}

#[test]
fn rejects_missing_architecture_binary() {
    let dir = tempdir().unwrap();
    let metadata = metadata_for("x86_64", "bin/plugin.sh");
    let error = NativePlugin::from_package_dir(
        &metadata,
        dir.path(),
        "aarch64",
        NativePluginConfig::default(),
    )
    .err()
    .unwrap();
    assert!(matches!(error, NativePluginError::MissingBinary(_)));
}

#[test]
fn unknown_tool_returns_not_found_without_spawning() {
    let dir = tempdir().unwrap();
    let arch = host_architecture();
    let metadata = metadata_for(arch, "bin/missing.sh");
    // from_package_dir checks binary existence, so create it but never expect execution.
    write_script(dir.path(), "bin/missing.sh", "#!/bin/sh\nexit 99\n");
    let mut plugin =
        NativePlugin::from_package_dir(&metadata, dir.path(), arch, NativePluginConfig::default())
            .unwrap();
    let result = plugin.call("native_demo_help_extra", json!({}));
    assert!(!result.ok);
    assert_eq!(result.error.unwrap().code, ErrorCode::NotFound);
}
