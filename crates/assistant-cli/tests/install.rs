use std::path::PathBuf;
use std::process::{Command, Stdio};

use tempfile::tempdir;

fn example_package() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/wasm-example-plugin/package")
}

#[test]
fn installs_example_package_with_badge_and_grants() {
    let dir = tempdir().unwrap();
    let notes = dir.path().join("notes");
    let output = Command::new(env!("CARGO_BIN_EXE_assistant-cli"))
        .args([
            "--notes-dir",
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
    let notes = dir.path().join("notes");
    let mut child = Command::new(env!("CARGO_BIN_EXE_assistant-cli"))
        .args([
            "--notes-dir",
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
