use std::fs;
use std::process::Command;

use assistant_extensions::timers_template;
use serde_json::Value;
use tempfile::tempdir;

fn rulesc() -> Command {
    Command::new(env!("CARGO_BIN_EXE_rulesc"))
}

#[test]
fn rulesc_reports_v2_language_and_guard_ast() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("commands.en.toml");
    fs::write(
        &path,
        r#"
language_version = 2
locale = "en"

[is]
allow = true
fallback = "fallback_action"

[[commands]]
name = "demo"
action = "primary_action"
patterns = ["run {item}"]
arguments = { item = "{item}" }
reply = "ran {item}"
if = 'all($allow, fact("enabled"), not(equals($item, "blocked")))'
else = { action = "fallback_action", arguments = { item = "{item}" }, reply = "blocked {item}" }
"#,
    )
    .unwrap();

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
    let path = dir.path().join("commands.en.toml");
    fs::write(
        &path,
        r#"
language_version = 2
locale = "en"

[is]
allow = true

[[commands]]
name = "demo"
action = "primary_action"
patterns = ["run {item}"]
arguments = { item = "{item}" }
reply = "ran {item}"
if = 'all($allow, fact("enabled"), not(equals($item, "blocked")))'
else = { action = "fallback_action", arguments = { item = "{item}" }, reply = "blocked {item}" }
"#,
    )
    .unwrap();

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
    let path = dir.path().join("commands.en.toml");
    fs::write(
        &path,
        format!(
            r#"
language_version = 2
[[commands]]
name = "probe"
action = "primary_action"
patterns = ["probe file"]
arguments = {{ item = "x" }}
if = 'file_exists("{}")'
else = {{ reply = "missing" }}
"#,
            marker.display()
        ),
    )
    .unwrap();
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

    let v1_path = dir.path().join("v1.toml");
    fs::write(
        &v1_path,
        r#"
language_version = 1
[[commands]]
name = "old"
action = "primary_action"
patterns = ["hello"]
if = "true"
"#,
    )
    .unwrap();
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
    let timers_path = dir.path().join("timers.commands.en.toml");
    fs::write(&timers_path, toml::to_string(&timers_template()).unwrap()).unwrap();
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
