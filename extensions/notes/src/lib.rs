use assistant_extension_sdk::{
    export_extension, host_call, json, RulePackSpec, ToolError, ToolResult, Value,
};

mod templates;

pub fn template() -> RulePackSpec {
    templates::notes_template()
}

pub fn template_json() -> String {
    assistant_extension_sdk::encode_rules(template())
}

fn with_message(result: ToolResult, message: String) -> ToolResult {
    if !result.ok {
        return result;
    }
    let mut data = result.data.unwrap_or_else(|| json!({}));
    if let Value::Object(ref mut object) = data {
        object.insert("message".to_string(), Value::String(message));
    }
    ToolResult::success(data)
}

fn note_label(note: &Value) -> String {
    if let Some(label) = note.get("label").and_then(Value::as_str) {
        return label.to_string();
    }
    let title = note
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or("(untitled)");
    format!("\"{title}\"")
}

fn result_note(result: &ToolResult) -> Option<&Value> {
    result.data.as_ref().and_then(|data| data.get("note"))
}

fn result_note_label(result: &ToolResult) -> String {
    result_note(result)
        .map(note_label)
        .unwrap_or_else(|| "\"note\"".to_string())
}

fn notes_list(arguments: Value) -> ToolResult {
    let result = host_call("notes.list", arguments);
    if !result.ok {
        return result;
    }
    let notes = result
        .data
        .as_ref()
        .and_then(|data| data.get("notes"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let message = if notes.is_empty() {
        "No notes in Jolla Notes.".to_string()
    } else {
        notes
            .iter()
            .map(|note| format!("- {}", note_label(note)))
            .collect::<Vec<_>>()
            .join("\n")
    };
    with_message(result, message)
}

fn notes_search(arguments: Value) -> ToolResult {
    let result = host_call("notes.search", arguments);
    if !result.ok {
        return result;
    }
    let matches = result
        .data
        .as_ref()
        .and_then(|data| data.get("matches"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let message = if matches.is_empty() {
        "No matching notes.".to_string()
    } else {
        matches
            .iter()
            .map(|note| {
                let label = note_label(note);
                let title = note.get("title").and_then(Value::as_str).unwrap_or("");
                let snippet = note.get("snippet").and_then(Value::as_str).unwrap_or("");
                if snippet.is_empty() || snippet == title {
                    format!("- {label}")
                } else {
                    format!("- {label}: {snippet}")
                }
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    with_message(result, message)
}

fn notes_get(arguments: Value) -> ToolResult {
    let result = host_call("notes.get", arguments);
    if !result.ok {
        return result;
    }
    let message = result
        .data
        .as_ref()
        .and_then(|data| data.get("note"))
        .and_then(|note| note.get("body"))
        .and_then(Value::as_str)
        .unwrap_or("Note not found.")
        .to_string();
    with_message(result, message)
}

fn notes_create(arguments: Value) -> ToolResult {
    let result = host_call("notes.create", arguments);
    if !result.ok {
        return result;
    }
    let label = result_note_label(&result);
    with_message(result, format!("Note created: {label}."))
}

fn notes_append(capability: &str, arguments: Value) -> ToolResult {
    let result = host_call(capability, arguments);
    if !result.ok {
        return result;
    }
    let label = result_note_label(&result);
    with_message(result, format!("Note {label} updated."))
}

fn notes_read_latest(arguments: Value) -> ToolResult {
    let result = host_call("notes.read_latest", arguments);
    if !result.ok {
        return result;
    }
    let message = result
        .data
        .as_ref()
        .and_then(|data| data.get("note"))
        .and_then(|note| note.get("body"))
        .and_then(Value::as_str)
        .unwrap_or("Note not found.")
        .to_string();
    with_message(result, message)
}

fn notes_remove_text(arguments: Value) -> ToolResult {
    let result = host_call("notes.remove_text", arguments);
    if !result.ok {
        return result;
    }
    let label = result_note_label(&result);
    with_message(result, format!("Removed text from note {label}."))
}

fn notes_delete(arguments: Value) -> ToolResult {
    let result = host_call("notes.delete", arguments);
    if !result.ok {
        return result;
    }
    let label = result_note_label(&result);
    with_message(result, format!("Note {label} deleted."))
}

#[allow(dead_code)]
fn handle(action: &str, arguments: Value) -> ToolResult {
    match action {
        "notes_create" => notes_create(arguments),
        "notes_list" => notes_list(arguments),
        "notes_search" => notes_search(arguments),
        "notes_get" => notes_get(arguments),
        "notes_append" => notes_append("notes.append", arguments),
        "notes_append_latest" => notes_append("notes.append_latest", arguments),
        "notes_read_latest" => notes_read_latest(arguments),
        "notes_remove_text" => notes_remove_text(arguments),
        "notes_delete" => notes_delete(arguments),
        other => ToolResult::failure(ToolError::new(
            "not_found",
            format!("unknown action `{other}`"),
        )),
    }
}

export_extension!(handle, template);
