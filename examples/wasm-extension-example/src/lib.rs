use assistant_extension_sdk::{export_extension, json, RulePackSpec, ToolError, ToolResult, Value};

mod templates;

pub fn template() -> RulePackSpec {
    templates::hello_template()
}

pub fn template_json() -> String {
    assistant_extension_sdk::encode_rules(template())
}

#[allow(dead_code)]
fn handle(action: &str, arguments: Value) -> ToolResult {
    match action {
        "hello_greet" => {
            let name = arguments
                .get("name")
                .and_then(Value::as_str)
                .filter(|name| !name.trim().is_empty())
                .unwrap_or("world");
            ToolResult::success(json!({"message": format!("Hello, {name}!")}))
        }
        other => ToolResult::failure(ToolError::new(
            "not_found",
            format!("unknown action `{other}`"),
        )),
    }
}

export_extension!(handle, template);
