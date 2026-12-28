use std::process::Command;

use tempfile::tempdir;

#[test]
fn demo_runs_timers_and_notes_end_to_end() {
    let dir = tempdir().unwrap();
    let notes_dir = dir.path().join("notes");
    let output = Command::new(env!("CARGO_BIN_EXE_assistant-cli"))
        .args(["--notes-dir", notes_dir.to_str().unwrap(), "--demo"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("Timer"), "{stdout}");
    assert!(stdout.contains("Shopping"), "{stdout}");
    assert_eq!(
        std::fs::read_to_string(notes_dir.join("Shopping.txt")).unwrap(),
        "milk and bread\neggs"
    );
}
