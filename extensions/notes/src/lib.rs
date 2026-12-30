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
            .map(|note| {
                format!(
                    "- [{}] {}",
                    note.get("id").and_then(Value::as_str).unwrap_or(""),
                    note.get("title").and_then(Value::as_str).unwrap_or("")
                )
            })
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
                format!(
                    "- [{}] {}: {}",
                    note.get("id").and_then(Value::as_str).unwrap_or(""),
                    note.get("title").and_then(Value::as_str).unwrap_or(""),
                    note.get("snippet").and_then(Value::as_str).unwrap_or("")
                )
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

fn note_id(data: &Value) -> String {
    data.get("note")
        .and_then(|note| note.get("id"))
        .and_then(Value::as_str)
        .unwrap_or("?")
        .to_string()
}

fn notes_create(arguments: Value) -> ToolResult {
    let result = host_call("notes.create", arguments);
    if !result.ok {
        return result;
    }
    let id = result
        .data
        .as_ref()
        .map(note_id)
        .unwrap_or_else(|| "?".to_string());
    with_message(result, format!("Note created (id {id})."))
}

fn notes_append(capability: &str, arguments: Value) -> ToolResult {
    let result = host_call(capability, arguments);
    if !result.ok {
        return result;
    }
    let id = result
        .data
        .as_ref()
        .map(note_id)
        .unwrap_or_else(|| "?".to_string());
    with_message(result, format!("Note {id} updated."))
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
    let id = result
        .data
        .as_ref()
        .map(note_id)
        .unwrap_or_else(|| "?".to_string());
    with_message(result, format!("Removed text from note {id}."))
}

fn notes_delete(arguments: Value) -> ToolResult {
    let result = host_call("notes.delete", arguments);
    if !result.ok {
        return result;
    }
    let id = result
        .data
        .as_ref()
        .map(note_id)
        .unwrap_or_else(|| "?".to_string());
    with_message(result, format!("Note {id} deleted."))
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
