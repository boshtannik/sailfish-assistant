use assistant_extension_sdk::{
    export_extension, format_clock_time_seconds, host_call, is_wakeup_title, json,
    timer_alarm_time_seconds, timer_is_alarm, timer_label, timer_labels, RulePackSpec, ToolError,
    ToolResult, Value,
};

mod templates;

pub fn template() -> RulePackSpec {
    templates::alarms_template()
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

fn label_for(alarm: &Value) -> String {
    alarm
        .get("label")
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| timer_label(alarm))
}

fn alarm_from_result(result: &ToolResult) -> Option<&Value> {
    result.data.as_ref().and_then(|data| data.get("alarm"))
}

fn alarms_wake(arguments: Value) -> ToolResult {
    let result = host_call("alarms.wake", arguments);
    if !result.ok {
        return result;
    }
    let timer = result.data.as_ref().and_then(|data| data.get("timer"));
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
            let title = timer.get("title").and_then(Value::as_str).unwrap_or("");
            if is_wakeup_title(title) {
                format!("Wake-up alarm set for {time} (in {wake_in}).")
            } else {
                format!("Wake-up alarm \"{title}\" set for {time} (in {wake_in}).")
            }
        }
        Some(_) => format!("Wake-up alarm set in {wake_in}."),
        None => "Wake-up alarm set.".to_string(),
    };
    with_message(result, message)
}

fn alarms_list(arguments: Value) -> ToolResult {
    let result = host_call("alarms.list", arguments);
    if !result.ok {
        return result;
    }
    let alarms = result
        .data
        .as_ref()
        .and_then(|data| data.get("alarms"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let fallback_labels = timer_labels(&alarms);
    let message = if alarms.is_empty() {
        "No active alarms.".to_string()
    } else {
        alarms
            .iter()
            .enumerate()
            .map(|(index, alarm)| {
                let label = alarm
                    .get("label")
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .unwrap_or_else(|| {
                        fallback_labels
                            .get(index)
                            .cloned()
                            .unwrap_or_else(|| timer_label(alarm))
                    });
                format!("- {label}")
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    with_message(result, message)
}

fn alarms_get(arguments: Value) -> ToolResult {
    let result = host_call("alarms.get", arguments);
    if !result.ok {
        return result;
    }
    let message = match alarm_from_result(&result) {
        Some(alarm) => format!("Alarm: {}.", label_for(alarm)),
        None => "Alarm not found.".to_string(),
    };
    with_message(result, message)
}

fn alarms_cancel(arguments: Value) -> ToolResult {
    let result = host_call("alarms.cancel", arguments);
    if !result.ok {
        return result;
    }
    let label = result
        .data
        .as_ref()
        .and_then(|data| data.get("label"))
        .and_then(Value::as_str)
        .map(str::to_string)
        .or_else(|| alarm_from_result(&result).map(label_for));
    let message = match label {
        Some(label) => format!("Alarm cancelled: {label}."),
        None => "Alarm cancelled.".to_string(),
    };
    with_message(result, message)
}

#[allow(dead_code)]
fn handle(action: &str, arguments: Value) -> ToolResult {
    match action {
        "alarms_wake" => alarms_wake(arguments),
        "alarms_list" => alarms_list(arguments),
        "alarms_get" => alarms_get(arguments),
        "alarms_cancel" => alarms_cancel(arguments),
        other => ToolResult::failure(ToolError::new(
            "not_found",
            format!("unknown action `{other}`"),
        )),
    }
}

export_extension!(handle, template);
