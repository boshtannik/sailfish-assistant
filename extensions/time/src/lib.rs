use assistant_extension_sdk::{
    export_extension, host_call, RulePackSpec, ToolError, ToolResult, Value,
};

mod templates;

pub fn template() -> RulePackSpec {
    templates::time_template()
}

pub fn template_json() -> String {
    assistant_extension_sdk::encode_rules(template())
}

#[allow(dead_code)]
fn handle(action: &str, arguments: Value) -> ToolResult {
    match action {
        "system_time" => host_call("system.time", arguments),
        "system_date" => host_call("system.date", arguments),
        other => ToolResult::failure(ToolError::new(
            "not_found",
            format!("unknown action `{other}`"),
        )),
    }
}

export_extension!(handle, template);
