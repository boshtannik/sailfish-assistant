use std::io::{Read, Write};
use std::net::TcpListener;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use assistant_contract::ToolResult;
use assistant_core::{Model, ModelAction, ModelContext, ToolSpec, TranscriptItem};
use assistant_llm::{OpenAiLocalConfig, OpenAiLocalModel};
use serde_json::{json, Value};

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

fn spawn_mock(response_json: Value) -> (String, JoinHandle<Value>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let handle = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();

        let mut buffer = Vec::new();
        let mut chunk = [0u8; 4096];
        let header_end = loop {
            let read = stream.read(&mut chunk).unwrap();
            assert!(read > 0, "client closed before sending headers");
            buffer.extend_from_slice(&chunk[..read]);
            if let Some(position) = find_bytes(&buffer, b"\r\n\r\n") {
                break position + 4;
            }
        };
        let headers = String::from_utf8_lossy(&buffer[..header_end]).to_string();
        let content_length = headers
            .lines()
            .find_map(|line| {
                let (name, value) = line.split_once(':')?;
                if name.eq_ignore_ascii_case("content-length") {
                    value.trim().parse::<usize>().ok()
                } else {
                    None
                }
            })
            .expect("request must have Content-Length");
        while buffer.len() < header_end + content_length {
            let read = stream.read(&mut chunk).unwrap();
            if read == 0 {
                break;
            }
            buffer.extend_from_slice(&chunk[..read]);
        }
        let request: Value =
            serde_json::from_slice(&buffer[header_end..header_end + content_length]).unwrap();

        let body = response_json.to_string();
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        stream.write_all(response.as_bytes()).unwrap();
        stream.flush().unwrap();
        request
    });
    (format!("http://{address}/v1"), handle)
}

fn tools() -> Vec<ToolSpec> {
    vec![ToolSpec {
        resource: "timers".to_string(),
        name: "timers_create".to_string(),
        description: "Create a timer".to_string(),
        input_schema: json!({
            "type": "object",
            "properties": {
                "title": {"type": "string"},
                "duration_seconds": {"type": "integer"}
            },
            "required": ["title", "duration_seconds"],
            "additionalProperties": false
        }),
    }]
}

fn model_for(base_url: &str) -> OpenAiLocalModel {
    let mut config = OpenAiLocalConfig::new("test-model");
    config.base_url = base_url.to_string();
    config.system_prompt = "test-system".to_string();
    config.timeout = Duration::from_secs(5);
    OpenAiLocalModel::new(config).unwrap()
}

#[test]
fn sends_tools_and_parses_tool_call() {
    let (base_url, server) = spawn_mock(json!({
        "choices": [{
            "message": {
                "role": "assistant",
                "content": null,
                "tool_calls": [{
                    "id": "call_abc",
                    "type": "function",
                    "function": {
                        "name": "timers_create",
                        "arguments": "{\"title\":\"Tea\",\"duration_seconds\":300}"
                    }
                }]
            }
        }]
    }));
    let mut model = model_for(&base_url);
    let transcript = vec![TranscriptItem::User("Set a timer for 5 minutes".into())];
    let tools = tools();
    let context = ModelContext {
        transcript: &transcript,
        tools: &tools,
    };

    let action = model.next_action(&context).unwrap();
    assert_eq!(
        action,
        ModelAction::CallTool {
            name: "timers_create".into(),
            arguments: json!({"title": "Tea", "duration_seconds": 300}),
        }
    );

    let request = server.join().unwrap();
    assert_eq!(request["model"], "test-model");
    assert_eq!(request["stream"], false);
    assert_eq!(request["messages"][0]["role"], "system");
    assert_eq!(request["messages"][0]["content"], "test-system");
    assert_eq!(request["messages"][1]["role"], "user");
    assert_eq!(
        request["messages"][1]["content"],
        "Set a timer for 5 minutes"
    );
    assert_eq!(request["tools"][0]["type"], "function");
    assert_eq!(request["tools"][0]["function"]["name"], "timers_create");
    assert_eq!(request["tool_choice"], "auto");
}

#[test]
fn parses_plain_reply_and_converts_tool_result_transcript() {
    let (base_url, server) = spawn_mock(json!({
        "choices": [{
            "message": {
                "role": "assistant",
                "content": "Timer set."
            }
        }]
    }));
    let mut model = model_for(&base_url);
    let transcript = vec![
        TranscriptItem::User("Set a timer".into()),
        TranscriptItem::ToolCall {
            name: "timers_create".into(),
            arguments: json!({"title": "Tea", "duration_seconds": 300}),
        },
        TranscriptItem::ToolResult {
            name: "timers_create".into(),
            result: ToolResult::success(json!({"timer": {"id": "t1"}})),
        },
    ];
    let tools = tools();
    let context = ModelContext {
        transcript: &transcript,
        tools: &tools,
    };

    let action = model.next_action(&context).unwrap();
    assert_eq!(action, ModelAction::Reply("Timer set.".into()));

    let request = server.join().unwrap();
    let messages = request["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 4);
    assert_eq!(messages[2]["role"], "assistant");
    let call_id = messages[2]["tool_calls"][0]["id"].as_str().unwrap();
    assert_eq!(
        messages[2]["tool_calls"][0]["function"]["name"],
        "timers_create"
    );
    assert_eq!(messages[3]["role"], "tool");
    assert_eq!(messages[3]["tool_call_id"], call_id);
    let tool_content: Value =
        serde_json::from_str(messages[3]["content"].as_str().unwrap()).unwrap();
    assert_eq!(tool_content["ok"], true);
    assert_eq!(tool_content["data"]["timer"]["id"], "t1");
}

#[test]
fn malformed_tool_arguments_are_passed_as_string_for_plugin_validation() {
    let (base_url, server) = spawn_mock(json!({
        "choices": [{
            "message": {
                "role": "assistant",
                "content": null,
                "tool_calls": [{
                    "id": "call_bad",
                    "type": "function",
                    "function": {
                        "name": "timers_create",
                        "arguments": "{not json"
                    }
                }]
            }
        }]
    }));
    let mut model = model_for(&base_url);
    let transcript = vec![TranscriptItem::User("set timer".into())];
    let tools = tools();
    let context = ModelContext {
        transcript: &transcript,
        tools: &tools,
    };
    let action = model.next_action(&context).unwrap();
    assert_eq!(
        action,
        ModelAction::CallTool {
            name: "timers_create".into(),
            arguments: Value::String("{not json".into()),
        }
    );
    let _ = server.join().unwrap();
}

#[test]
fn only_loopback_http_endpoints_are_allowed() {
    for allowed in [
        "http://127.0.0.1:8080/v1",
        "http://localhost:8080/v1",
        "http://[::1]:8080/v1",
    ] {
        let config = OpenAiLocalConfig::new("m");
        let mut config = config;
        config.base_url = allowed.to_string();
        assert!(OpenAiLocalModel::new(config).is_ok(), "{allowed}");
    }
    for rejected in [
        "https://127.0.0.1:8080/v1",
        "http://example.com/v1",
        "http://192.168.1.5:8080/v1",
        "http://127.0.0.1@evil.example/v1",
    ] {
        let mut config = OpenAiLocalConfig::new("m");
        config.base_url = rejected.to_string();
        assert!(OpenAiLocalModel::new(config).is_err(), "{rejected}");
    }
}
#[test]
fn default_system_prompt_describes_help_and_error_recovery() {
    let config = OpenAiLocalConfig::new("test-model");
    assert!(config.system_prompt.contains("<resource>_help"));
    assert!(config.system_prompt.contains("retryable"));
    assert!(config.system_prompt.contains("never invent tool names"));
}
