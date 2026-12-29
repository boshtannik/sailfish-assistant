use std::process::Command;

use assistant_capabilities::{NotesGetArgs, NotesStore};
use tempfile::tempdir;

#[test]
fn demo_runs_timers_and_notes_end_to_end() {
    let dir = tempdir().unwrap();
    let notes_db = dir.path().join("jolla-notes.sqlite");
    let output = Command::new(env!("CARGO_BIN_EXE_assistant-cli"))
        .args(["--notes-db", notes_db.to_str().unwrap(), "--demo"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("Timer"), "{stdout}");
    assert!(stdout.contains("milk and bread"), "{stdout}");
    let store = NotesStore::open(&notes_db).unwrap();
    let note = store.get(NotesGetArgs { id: "1".into() }).unwrap();
    assert_eq!(note["note"]["body"], "milk and bread\neggs");
    assert_eq!(note["note"]["title"], "milk and bread");
}
