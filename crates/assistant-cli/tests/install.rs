use std::path::PathBuf;
use std::process::{Command, Stdio};

use tempfile::tempdir;

fn example_package() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/wasm-example-plugin/package")
}

fn native_example_package() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/native-example-plugin/package")
}

#[test]
fn installs_example_package_with_badge_and_grants() {
    let dir = tempdir().unwrap();
    let notes = dir.path().join("jolla-notes.sqlite");
    let output = Command::new(env!("CARGO_BIN_EXE_assistant-cli"))
        .args([
            "--notes-db",
            notes.to_str().unwrap(),
            "--install-package",
            example_package().to_str().unwrap(),
            "--yes",
            "--demo",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("mcp-lint ✓ · contract 0.1 · WASM"),
        "{stdout}"
    );
    assert!(stdout.contains("Installed plugin `example`"), "{stdout}");
    assert!(
        stdout.contains("permissions: notes.read, notes.write"),
        "{stdout}"
    );
}

#[test]
fn install_prompts_for_permissions_without_yes() {
    let dir = tempdir().unwrap();
    let notes = dir.path().join("jolla-notes.sqlite");
    let mut child = Command::new(env!("CARGO_BIN_EXE_assistant-cli"))
        .args([
            "--notes-db",
            notes.to_str().unwrap(),
            "--install-package",
            example_package().to_str().unwrap(),
            "--demo",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    {
        use std::io::Write;
        let stdin = child.stdin.as_mut().unwrap();
        // Deny notes.read, grant notes.write.
        stdin.write_all(b"n\ny\n").unwrap();
    }
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("Grant `notes.read`? [y/N]:"), "{stdout}");
    assert!(
        stdout.contains("Installed plugin `example` with permissions: notes.write"),
        "{stdout}"
    );
}

#[test]
fn persists_installs_grants_and_loads_them_on_next_run() {
    let dir = tempdir().unwrap();
    let notes = dir.path().join("jolla-notes.sqlite");
    let state = dir.path().join("state");
    let first = Command::new(env!("CARGO_BIN_EXE_assistant-cli"))
        .args([
            "--notes-db",
            notes.to_str().unwrap(),
            "--state-dir",
            state.to_str().unwrap(),
            "--install-package",
            example_package().to_str().unwrap(),
            "--yes",
            "--demo",
        ])
        .output()
        .unwrap();
    assert!(
        first.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&first.stderr)
    );
    assert!(state.join("packages.json").is_file());
    let registry: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(state.join("packages.json")).unwrap())
            .unwrap();
    assert_eq!(registry["packages"][0]["id"], "example");
    assert_eq!(
        registry["packages"][0]["granted_permissions"],
        serde_json::json!(["notes.read", "notes.write"])
    );
    assert_eq!(registry["packages"][0]["runtime"], "wasm");

    let listed = Command::new(env!("CARGO_BIN_EXE_assistant-cli"))
        .args(["--state-dir", state.to_str().unwrap(), "--list-packages"])
        .output()
        .unwrap();
    assert!(listed.status.success());
    let listed_stdout = String::from_utf8_lossy(&listed.stdout);
    assert!(listed_stdout.contains("example v0.1.0"), "{listed_stdout}");
    assert!(
        listed_stdout.contains("permissions: notes.read, notes.write"),
        "{listed_stdout}"
    );

    let second = Command::new(env!("CARGO_BIN_EXE_assistant-cli"))
        .args([
            "--notes-db",
            notes.to_str().unwrap(),
            "--state-dir",
            state.to_str().unwrap(),
            "--demo",
        ])
        .output()
        .unwrap();
    assert!(
        second.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&second.stderr)
    );
    let second_stdout = String::from_utf8_lossy(&second.stdout);
    assert!(
        second_stdout.contains(
            "Loaded installed package `example` with permissions: notes.read, notes.write"
        ),
        "{second_stdout}"
    );

    let uninstall = Command::new(env!("CARGO_BIN_EXE_assistant-cli"))
        .args([
            "--state-dir",
            state.to_str().unwrap(),
            "--uninstall-package",
            "example",
            "--list-packages",
        ])
        .output()
        .unwrap();
    assert!(uninstall.status.success());
    let uninstall_stdout = String::from_utf8_lossy(&uninstall.stdout);
    assert!(
        uninstall_stdout.contains("Uninstalled package `example`"),
        "{uninstall_stdout}"
    );
    assert!(
        uninstall_stdout.contains("No installed packages."),
        "{uninstall_stdout}"
    );
}

#[test]
fn installs_native_example_package_on_x86_64() {
    if assistant_contract::host_architecture() != "x86_64" {
        return;
    }
    let dir = tempdir().unwrap();
    let notes = dir.path().join("jolla-notes.sqlite");
    let state = dir.path().join("state");
    let output = Command::new(env!("CARGO_BIN_EXE_assistant-cli"))
        .args([
            "--notes-db",
            notes.to_str().unwrap(),
            "--state-dir",
            state.to_str().unwrap(),
            "--install-package",
            native_example_package().to_str().unwrap(),
            "--yes",
            "--demo",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("mcp-lint ✓ · contract 0.1 · native (x86_64"),
        "{stdout}"
    );
    assert!(
        stdout.contains("Installed plugin `native_example` with permissions: notes.read"),
        "{stdout}"
    );
}
