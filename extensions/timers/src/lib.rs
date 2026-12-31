use assistant_extension_sdk::{
    export_extension, format_clock_time_seconds, host_call, json, timer_alarm_time_seconds,
    timer_is_alarm, timer_label, timer_labels, RulePackSpec, ToolError, ToolResult, Value,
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

fn label_for(timer: &Value) -> String {
    timer
        .get("label")
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| timer_label(timer))
}

fn timer_from_result(result: &ToolResult) -> Option<&Value> {
    result.data.as_ref().and_then(|data| data.get("timer"))
}

fn timers_create(arguments: Value) -> ToolResult {
    let result = host_call("timers.create", arguments);
    if !result.ok {
        return result;
    }
    let Some(timer) = timer_from_result(&result) else {
        return result;
    };
    let label = label_for(timer);
    let message = match label.strip_prefix("timer for ") {
        Some(duration) => format!("Timer set for {duration}."),
        None => format!("Timer set: {label}."),
    };
    with_message(result, message)
}

fn timers_wake(arguments: Value) -> ToolResult {
    let result = host_call("timers.wake", arguments);
    if !result.ok {
        return result;
    }
    let timer = timer_from_result(&result);
    let wake_in = result
        .data
        .as_ref()
        .and_then(|data| data.get("wake_in"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let message = match timer {
        Some(timer) if timer_is_alarm(timer) => {
            let time = timer_alarm_time_seconds(timer)
                .map(format_clock_time_seconds)
                .unwrap_or_else(|| label_for(timer));
            format!("Wake-up alarm set for {time} (in {wake_in}).")
        }
        Some(_) => format!("Wake-up alarm set in {wake_in}."),
        None => "Wake-up alarm set.".to_string(),
    };
    with_message(result, message)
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
    let fallback_labels = timer_labels(&timers);
    let message = if timers.is_empty() {
        "No active timers.".to_string()
    } else {
        timers
            .iter()
            .enumerate()
            .map(|(index, timer)| {
                let label = timer
                    .get("label")
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .unwrap_or_else(|| {
                        fallback_labels
                            .get(index)
                            .cloned()
                            .unwrap_or_else(|| timer_label(timer))
                    });
                format!("- {label}")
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
    let message = match timer_from_result(&result) {
        Some(timer) => format!("Timer: {}.", label_for(timer)),
        None => "Timer not found.".to_string(),
    };
    with_message(result, message)
}

fn timers_cancel(arguments: Value) -> ToolResult {
    let result = host_call("timers.cancel", arguments);
    if !result.ok {
        return result;
    }
    let label = result
        .data
        .as_ref()
        .and_then(|data| data.get("label"))
        .and_then(Value::as_str)
        .map(str::to_string)
        .or_else(|| timer_from_result(&result).map(label_for));
    let message = match label {
        Some(label) => format!("Timer cancelled: {label}."),
        None => "Timer cancelled.".to_string(),
    };
    with_message(result, message)
}

#[allow(dead_code)]
fn handle(action: &str, arguments: Value) -> ToolResult {
    match action {
        "timers_create" => timers_create(arguments),
        "timers_wake" => timers_wake(arguments),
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
