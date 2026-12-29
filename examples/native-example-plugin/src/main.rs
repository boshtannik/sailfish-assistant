use std::io::Read;

use serde_json::{json, Value};

fn main() {
    let mut input = String::new();
    if let Err(error) = std::io::stdin().read_to_string(&mut input) {
        print!(
            "{}",
            json!({"ok": false, "error": {"code": "failed", "message": format!("stdin read: {error}")}})
        );
        return;
    }
    let request: Value = match serde_json::from_str(&input) {
        Ok(value) => value,
        Err(error) => {
            print!(
                "{}",
                json!({"ok": false, "error": {"code": "invalid_argument", "message": format!("request JSON: {error}")}})
            );
            return;
        }
    };
    let tool = request.get("tool").and_then(Value::as_str).unwrap_or("");
    let arguments = request
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));

    let result = match tool {
        "native_example_help" => json!({
            "ok": true,
            "data": {
                "markdown": "# Native Example Plugin\n\nNative fallback plugin loaded from a per-architecture executable.\n"
            }
        }),
        "native_example_get" => json!({
            "ok": true,
            "data": {
                "plugin": "native_example",
                "message": arguments.get("message").cloned().unwrap_or(Value::Null),
                "arguments": arguments
            }
        }),
        _ => json!({
            "ok": false,
            "error": {
                "code": "not_found",
                "message": format!("unknown native_example tool `{tool}`"),
                "retryable": false
            }
        }),
    };
    print!("{result}");
}
