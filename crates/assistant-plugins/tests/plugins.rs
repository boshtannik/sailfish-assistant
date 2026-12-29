use std::sync::{Arc, Mutex};

use assistant_capabilities::{HostCapabilities, NotesStore, TimerStore};
use assistant_contract::{has_errors, validate_package, Capability, ErrorCode, Plugin, ToolResult};
use assistant_plugins::{
    builtin_metadata, notes_metadata, timers_metadata, NotesPlugin, TimersPlugin,
};
use serde_json::{json, Value};
use tempfile::tempdir;

fn data(result: ToolResult) -> Value {
    assert!(result.ok, "expected success, got error: {:?}", result.error);
    result.data.unwrap_or(Value::Null)
}

fn error_code(result: ToolResult) -> ErrorCode {
    assert!(!result.ok, "expected failure, got data: {:?}", result.data);
    result.error.expect("error must be present").code
}

#[test]
fn builtin_metadata_passes_contract_validation() {
    for package in builtin_metadata() {
        let diagnostics = validate_package(&package, None);
        assert!(
            !has_errors(&diagnostics),
            "{} failed validation: {diagnostics:?}",
            package.manifest.id
        );
        assert_eq!(package.manifest.id, package.manifest.name.to_lowercase());
    }
    assert_eq!(timers_metadata().manifest.id, "timers");
    assert_eq!(notes_metadata().manifest.id, "notes");
}

#[test]
fn timers_create_list_get_cancel_flow() {
    let mut plugin = TimersPlugin::new();

    let created = data(plugin.call(
        "timers_create",
        json!({"title": "Tea", "duration_seconds": 300}),
    ));
    assert_eq!(created["timer"]["id"], "t1");
    assert_eq!(created["timer"]["title"], "Tea");
    assert_eq!(created["timer"]["duration_seconds"], 300);

    let listed = data(plugin.call("timers_list", json!({})));
    assert_eq!(listed["timers"].as_array().unwrap().len(), 1);

    let got = data(plugin.call("timers_get", json!({"id": "t1"})));
    assert_eq!(got["timer"]["title"], "Tea");

    let cancelled = data(plugin.call("timers_cancel", json!({"id": "t1"})));
    assert_eq!(cancelled["cancelled"], true);

    assert_eq!(
        error_code(plugin.call("timers_get", json!({"id": "t1"}))),
        ErrorCode::NotFound
    );
}

#[test]
fn timers_validate_arguments_and_unknown_fields() {
    let mut plugin = TimersPlugin::new();
    assert_eq!(
        error_code(plugin.call(
            "timers_create",
            json!({"title": "Bad", "duration_seconds": 0})
        )),
        ErrorCode::InvalidArgument
    );
    assert_eq!(
        error_code(plugin.call(
            "timers_create",
            json!({"title": "Bad", "duration_seconds": 10, "extra": true})
        )),
        ErrorCode::InvalidArgument
    );
    assert_eq!(
        error_code(plugin.call("timers_create", json!({"duration_seconds": 10}))),
        ErrorCode::MissingField
    );
    assert_eq!(
        error_code(plugin.call("timers_cancel", json!({"id": "nope"}))),
        ErrorCode::NotFound
    );
}

#[test]
fn notes_create_get_append_list_search_flow() {
    let dir = tempdir().unwrap();
    let db = dir.path().join("jolla-notes.sqlite");
    let mut plugin = NotesPlugin::open(&db).unwrap();

    let created = data(plugin.call("notes_create", json!({"body": "milk and bread"})));
    let id = created["note"]["id"].as_str().unwrap().to_string();
    assert_eq!(id, "1");
    assert_eq!(created["note"]["pagenr"], 1);
    assert_eq!(created["note"]["title"], "milk and bread");

    let second = data(plugin.call("notes_create", json!({"body": "Shopping\neggs"})));
    let second_id = second["note"]["id"].as_str().unwrap().to_string();
    assert_eq!(second["note"]["pagenr"], 1);
    assert_eq!(second["note"]["title"], "Shopping");

    let appended = data(plugin.call("notes_append", json!({"id": id, "body": "eggs"})));
    assert_eq!(appended["note"]["id"], "1");
    assert_eq!(appended["note"]["pagenr"], 2);

    let got = data(plugin.call("notes_get", json!({"id": id})));
    assert_eq!(got["note"]["body"], "milk and bread\neggs");
    assert_eq!(got["note"]["title"], "milk and bread");

    let listed = data(plugin.call("notes_list", json!({})));
    let notes = listed["notes"].as_array().unwrap();
    assert_eq!(notes.len(), 2);
    assert_eq!(notes[0]["id"], second_id);
    assert_eq!(notes[0]["pagenr"], 1);
    assert_eq!(notes[1]["id"], "1");
    assert_eq!(notes[1]["pagenr"], 2);

    let found = data(plugin.call("notes_search", json!({"query": "EGGS"})));
    assert_eq!(found["matches"].as_array().unwrap().len(), 2);
    assert_eq!(found["matches"][0]["id"], second_id);
    assert_eq!(found["matches"][1]["id"], "1");

    let missing = data(plugin.call("notes_search", json!({"query": "coffee"})));
    assert!(missing["matches"].as_array().unwrap().is_empty());
}

#[test]
fn notes_reject_invalid_ids_bodies_and_bad_limits() {
    let dir = tempdir().unwrap();
    let db = dir.path().join("jolla-notes.sqlite");
    let mut plugin = NotesPlugin::open(&db).unwrap();

    assert_eq!(
        error_code(plugin.call("notes_create", json!({"body": "   "}))),
        ErrorCode::InvalidArgument
    );
    assert_eq!(
        error_code(plugin.call("notes_create", json!({}))),
        ErrorCode::MissingField
    );
    assert_eq!(
        error_code(plugin.call("notes_get", json!({"id": "../escape"}))),
        ErrorCode::InvalidArgument
    );
    assert_eq!(
        error_code(plugin.call("notes_get", json!({"id": "99"}))),
        ErrorCode::NotFound
    );
    assert_eq!(
        error_code(plugin.call("notes_list", json!({"limit": 0}))),
        ErrorCode::InvalidArgument
    );
    assert_eq!(
        error_code(plugin.call("notes_search", json!({"query": "  "}))),
        ErrorCode::InvalidArgument
    );
    assert_eq!(
        error_code(plugin.call("notes_delete", json!({"id": "1"}))),
        ErrorCode::NotFound
    );
}

#[test]
fn notes_help_is_generated_markdown_and_filterable() {
    let dir = tempdir().unwrap();
    let mut plugin = NotesPlugin::open(dir.path().join("jolla-notes.sqlite")).unwrap();

    let full = data(plugin.call("notes_help", json!({})));
    let markdown = full["markdown"].as_str().unwrap();
    assert!(markdown.contains("# Notes (`notes`)"));
    assert!(markdown.contains("### `notes_search`"));

    let filtered = data(plugin.call("notes_help", json!({"tool": "notes_search"})));
    let markdown = filtered["markdown"].as_str().unwrap();
    assert!(markdown.contains("### `notes_search`"));
    assert!(!markdown.contains("### `notes_create`"));
}

#[test]
fn builtin_timers_and_host_capability_bridge_share_state() {
    let dir = tempdir().unwrap();
    let timers = Arc::new(Mutex::new(TimerStore::new()));
    let notes = Arc::new(Mutex::new(
        NotesStore::open(dir.path().join("jolla-notes.sqlite")).unwrap(),
    ));
    let mut plugin = TimersPlugin::from_store(timers.clone());
    let created = data(plugin.call(
        "timers_create",
        json!({"title": "Shared", "duration_seconds": 60}),
    ));
    assert_eq!(created["timer"]["id"], "t1");

    let mut capabilities = HostCapabilities::from_parts(timers, notes);
    let listed = capabilities.dispatch(Capability::TimersList, json!({}));
    assert!(listed.ok, "{:?}", listed.error);
    let timers_list = listed.data.unwrap()["timers"].as_array().unwrap().len();
    assert_eq!(timers_list, 1);

    let cancelled = capabilities.dispatch(Capability::TimersCancel, json!({"id": "t1"}));
    assert!(cancelled.ok, "{:?}", cancelled.error);
    // The built-in plugin observes the cancellation through the shared store.
    let missing = plugin.call("timers_get", json!({"id": "t1"}));
    assert_eq!(error_code(missing), ErrorCode::NotFound);
}
