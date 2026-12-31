use std::fs;
use std::path::Path;
use std::process::Command;

use serde_json::{json, Value};
use tempfile::tempdir;

fn rulesc() -> Command {
    Command::new(env!("CARGO_BIN_EXE_rulesc"))
}

fn write_json(dir: &Path, name: &str, value: Value) -> std::path::PathBuf {
    let path = dir.join(name);
    fs::write(&path, value.to_string()).unwrap();
    path
}

#[test]
fn rulesc_reports_v2_language_and_guard_ast() {
    let dir = tempdir().unwrap();
    let path = write_json(
        dir.path(),
        "template.json",
        json!({
            "language_version": 2,
            "locale": "en",
            "definitions": {"allow": true, "fallback": "fallback_action"},
            "commands": [{
                "name": "demo",
                "action": "primary_action",
                "patterns": ["run {item}"],
                "arguments": {"item": "{item}"},
                "reply": "ran {item}",
                "if": "all($allow, fact(\"enabled\"), not(equals($item, \"blocked\")))",
                "else": {
                    "action": "fallback_action",
                    "arguments": {"item": "{item}"},
                    "reply": "blocked {item}"
                }
            }]
        }),
    );

    let output = rulesc().args(["language"]).output().unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("language_version = 2"), "{stdout}");
    assert!(
        stdout.contains("supported_language_versions = 1..=2"),
        "{stdout}"
    );

    let output = rulesc()
        .args(["check", path.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("language_version=2"), "{stdout}");
    assert!(stdout.contains("definitions=2"), "{stdout}");
    assert!(stdout.contains("guards=1"), "{stdout}");

    let output = rulesc()
        .args(["ast", path.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(output.status.success());
    let ast: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(ast["language_version"], 2);
    assert_eq!(ast["definitions"]["fallback"], "fallback_action");
    assert_eq!(ast["commands"][0]["if"]["kind"], "all");
    assert_eq!(ast["commands"][0]["else"]["action"], "fallback_action");
}

#[test]
fn rulesc_match_facts_and_guard_branches() {
    let dir = tempdir().unwrap();
    let path = write_json(
        dir.path(),
        "template.json",
        json!({
            "language_version": 2,
            "locale": "en",
            "definitions": {"allow": true},
            "commands": [{
                "name": "demo",
                "action": "primary_action",
                "patterns": ["run {item}"],
                "arguments": {"item": "{item}"},
                "reply": "ran {item}",
                "if": "all($allow, fact(\"enabled\"), not(equals($item, \"blocked\")))",
                "else": {
                    "action": "fallback_action",
                    "arguments": {"item": "{item}"},
                    "reply": "blocked {item}"
                }
            }]
        }),
    );

    let output = rulesc()
        .args([
            "match",
            "--fact",
            "enabled=true",
            path.to_str().unwrap(),
            "run",
            "item",
        ])
        .output()
        .unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("action=primary_action"), "{stdout}");
    assert!(stdout.contains("branch=then guard=true"), "{stdout}");

    let output = rulesc()
        .args([
            "match",
            "--json",
            "--fact=enabled=true",
            path.to_str().unwrap(),
            "run",
            "blocked",
        ])
        .output()
        .unwrap();
    assert!(output.status.success());
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    let result = &value["results"][0];
    assert_eq!(result["matched"], true);
    assert_eq!(result["action"], "fallback_action");
    assert_eq!(result["branch"], "else");
    assert_eq!(result["condition"], false);

    // Missing fact evaluates to null -> fail closed into else with guard error.
    let output = rulesc()
        .args(["match", path.to_str().unwrap(), "run", "item"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("branch=else"), "{stdout}");
    assert!(stdout.contains("guard_error="), "{stdout}");
    assert!(stdout.contains("action=fallback_action"), "{stdout}");
}

#[test]
fn rulesc_file_exists_guard_and_v1_rejection() {
    let dir = tempdir().unwrap();
    let marker = dir.path().join("marker.txt");
    fs::write(&marker, "ok").unwrap();
    let condition = format!(
        "file_exists({})",
        serde_json::to_string(marker.to_str().unwrap()).unwrap()
    );
    let path = write_json(
        dir.path(),
        "template.json",
        json!({
            "language_version": 2,
            "commands": [{
                "name": "probe",
                "action": "primary_action",
                "patterns": ["probe file"],
                "arguments": {"item": "x"},
                "if": condition,
                "else": {"reply": "missing"}
            }]
        }),
    );
    let output = rulesc()
        .args(["match", path.to_str().unwrap(), "probe", "file"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("branch=then guard=true"), "{stdout}");

    fs::remove_file(&marker).unwrap();
    let output = rulesc()
        .args(["match", "--json", path.to_str().unwrap(), "probe", "file"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["results"][0]["branch"], "empty");
    assert_eq!(value["results"][0]["action"], "");
    assert_eq!(value["results"][0]["condition"], false);

    let v1_path = write_json(
        dir.path(),
        "v1.json",
        json!({
            "language_version": 1,
            "commands": [{
                "name": "old",
                "action": "primary_action",
                "patterns": ["hello"],
                "if": "true"
            }]
        }),
    );
    let output = rulesc()
        .args(["check", v1_path.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.contains("requires rules language_version 2"),
        "{stderr}"
    );
}

#[test]
fn rulesc_generate_and_grammar_warnings() {
    let dir = tempdir().unwrap();
    let timers_path = dir.path().join("timers.template.json");
    fs::write(&timers_path, extension_timers::template_json()).unwrap();
    let timers = timers_path.to_str().unwrap();

    let output = rulesc()
        .args(["generate", "--stats", timers])
        .output()
        .unwrap();
    assert!(output.status.success());
    let stats = String::from_utf8(output.stdout).unwrap();
    assert!(stats.contains("total "), "{stats}");
    assert!(stats.contains("timer_create "), "{stats}");

    let output = rulesc().args(["generate", timers]).output().unwrap();
    assert!(output.status.success());
    let generated = String::from_utf8(output.stdout).unwrap();
    assert!(generated
        .lines()
        .any(|line| line == "set a timer for 5 minutes"));
    assert!(!generated.lines().any(|line| line.contains("set an timer")));
    assert!(!generated.lines().any(|line| line.contains("all timer ")));

    let output = rulesc()
        .args(["generate", "--permissive", timers])
        .output()
        .unwrap();
    assert!(output.status.success());
    let permissive = String::from_utf8(output.stdout).unwrap();
    assert!(permissive.lines().any(|line| line.contains("set an timer")));
    assert!(permissive.lines().count() > generated.lines().count());

    let output = rulesc()
        .args(["grammar", "--json", timers])
        .output()
        .unwrap();
    assert!(output.status.success());
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(value["raw_sentences"].as_u64().unwrap() > value["valid_sentences"].as_u64().unwrap());
    assert!(value["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .any(|diag| { diag["kind"] == "article_agreement" }));

    let output = rulesc()
        .args(["grammar", "--strict", timers])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("WARN [article_agreement]"), "{stdout}");
    assert!(stdout.contains("SUMMARY raw_sentences="), "{stdout}");
}

#[test]
fn rulesc_checks_and_matches_extension_package_directory() {
    let package = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../extensions/timers/package");
    let output = rulesc()
        .args(["check", package.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("OK extension timers"), "{stdout}");
    assert!(stdout.contains("runtime=wasm"), "{stdout}");
    assert!(stdout.contains("wasm=true"), "{stdout}");

    let output = rulesc()
        .args([
            "match",
            package.to_str().unwrap(),
            "set",
            "a",
            "timer",
            "for",
            "5",
            "minutes",
        ])
        .output()
        .unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("command=timer_create"), "{stdout}");

    let output = rulesc()
        .args(["ast", package.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(output.status.success());
    let ast: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(ast["language_version"], 1);

    let output = rulesc()
        .args(["grammar", "--json", package.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(output.status.success());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(report["raw_sentences"].as_u64().unwrap() > 0);

    let output = rulesc()
        .args(["generate", "--stats", package.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(output.status.success());
    let stats = String::from_utf8(output.stdout).unwrap();
    assert!(stats.contains("timer_create "), "{stats}");
}

#[test]
fn rulesc_trace_shows_groups_nodes_confidence_ambiguity_and_incomplete_progress() {
    let timers = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../extensions/timers/package");
    let output = rulesc()
        .args([
            "trace",
            timers.to_str().unwrap(),
            "set",
            "a",
            "timer",
            "for",
            "5",
            "minutes",
        ])
        .output()
        .unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("tokens"), "{stdout}");
    assert!(stdout.contains("ast 0"), "{stdout}");
    assert!(stdout.contains("ast 1"), "{stdout}");
    assert!(stdout.contains("@verb_schedule 100%"), "{stdout}");
    assert!(stdout.contains("\"timer\" 100%"), "{stdout}");
    assert!(stdout.contains("{duration} 100%"), "{stdout}");
    assert!(
        stdout.contains("timer_create → timers_create · 100% · score 386"),
        "{stdout}"
    );
    assert!(stdout.contains("confidence=1.0000"), "{stdout}");
    assert!(stdout.contains("matched=4.0000"), "{stdout}");

    let notes = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../extensions/notes/package");
    let output = rulesc()
        .args([
            "trace",
            "--json",
            notes.to_str().unwrap(),
            "extend an last node with butter",
        ])
        .output()
        .unwrap();
    assert!(output.status.success());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["outcome"]["kind"], "approximate");
    assert_eq!(report["selected"]["command"], "note_append_latest");
    assert_eq!(report["selected"]["action"], "notes_append_latest");
    assert!((report["selected"]["confidence"].as_f64().unwrap() - 0.95).abs() < 1e-9);
    assert_eq!(
        report["selected"]["formula"]["matched_literal_weight"],
        4.75
    );
    assert_eq!(
        report["selected"]["formula"]["required_literal_weight"],
        5.0
    );
    let nodes = report["selected"]["nodes"].as_array().unwrap();
    let note_node = nodes
        .iter()
        .find(|node| node["kind"] == "literal" && node["label"] == "note")
        .unwrap();
    assert_eq!(note_node["status"], "approximate");
    assert_eq!(note_node["input"], "node");
    assert_eq!(note_node["confidence"], 0.75);

    let output = rulesc()
        .args([
            "trace",
            timers.to_str().unwrap(),
            "set",
            "a",
            "timer",
            "for",
        ])
        .output()
        .unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("[partial]"), "{stdout}");
    assert!(
        stdout.contains("timer_create → timers_create · incomplete"),
        "{stdout}"
    );
    assert!(stdout.contains("progress: 4/4 tokens consumed"), "{stdout}");
    assert!(
        stdout.contains("missing at token 4: {duration:duration}"),
        "{stdout}"
    );
    assert!(stdout.contains("@verb_schedule 100%"), "{stdout}");
}

#[test]
fn rulesc_trace_json_shows_ast_ambiguity_for_overlapping_optionals() {
    let dir = tempdir().unwrap();
    let template = write_json(
        dir.path(),
        "tuple.json",
        json!({
            "language_version": 1,
            "commands": [{
                "name": "double",
                "action": "demo_action",
                "patterns": ["[note] [note]"]
            }]
        }),
    );
    let output = rulesc()
        .args(["trace", "--json", template.to_str().unwrap(), "note"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["exact_candidates"].as_array().unwrap().len(), 2);
    assert!(
        report["exact_candidates"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|candidate| candidate["nodes"].as_array().unwrap())
            .any(|node| node["local_ambiguity"] == true
                && node["variants"].as_u64().unwrap_or(0) >= 2)
    );
}
