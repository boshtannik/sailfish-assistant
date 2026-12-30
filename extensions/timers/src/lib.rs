use assistant_extension_sdk::{
    export_extension, host_call, json, RulePackSpec, ToolError, ToolResult, Value,
};

mod templates;

pub fn template() -> RulePackSpec {
    templates::timers_template()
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

fn timers_list(arguments: Value) -> ToolResult {
    let result = host_call("timers.list", arguments);
    if !result.ok {
        return result;
    }
    let timers = result
        .data
        .as_ref()
        .and_then(|data| data.get("timers"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let message = if timers.is_empty() {
        "No active timers.".to_string()
    } else {
        timers
            .iter()
            .map(|timer| {
                format!(
                    "- {} — {} s (id {})",
                    timer.get("title").and_then(Value::as_str).unwrap_or(""),
                    timer
                        .get("duration_seconds")
                        .and_then(Value::as_u64)
                        .unwrap_or(0),
                    timer.get("id").and_then(Value::as_str).unwrap_or("")
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    with_message(result, message)
}

fn timers_get(arguments: Value) -> ToolResult {
    let result = host_call("timers.get", arguments);
    if !result.ok {
        return result;
    }
    let message = result
        .data
        .as_ref()
        .and_then(|data| data.get("timer"))
        .map(|timer| {
            format!(
                "{} — {} s (id {})",
                timer.get("title").and_then(Value::as_str).unwrap_or(""),
                timer
                    .get("duration_seconds")
                    .and_then(Value::as_u64)
                    .unwrap_or(0),
                timer.get("id").and_then(Value::as_str).unwrap_or("")
            )
        })
        .unwrap_or_else(|| "Timer not found.".to_string());
    with_message(result, message)
}

fn timers_cancel(arguments: Value) -> ToolResult {
    let result = host_call("timers.cancel", arguments);
    if !result.ok {
        return result;
    }
    let id = result
        .data
        .as_ref()
        .and_then(|data| data.get("id"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    with_message(result, format!("Timer {id} cancelled."))
}

#[allow(dead_code)]
fn handle(action: &str, arguments: Value) -> ToolResult {
    match action {
        "timers_create" => host_call("timers.create", arguments),
        "timers_wake" => host_call("timers.wake", arguments),
        "timers_list" => timers_list(arguments),
        "timers_get" => timers_get(arguments),
        "timers_cancel" => timers_cancel(arguments),
        other => ToolResult::failure(ToolError::new(
            "not_found",
            format!("unknown action `{other}`"),
        )),
    }
}

export_extension!(handle, template);
