//! SDK for Sailfish Assistant WASM extensions.
//!
//! Extensions are self-contained WASM packages exporting:
//! - `rules_json() -> i64`: packed `(ptr << 32) | len` JSON of `RulePackSpec`
//! - `alloc`, `dealloc`, `invoke(req_ptr, req_len) -> i64`: action ABI
//!
//! WASM modules may import `sailfish.capability` to call granted host
//! capabilities (notes, timers, system time/date).

pub mod humanize;
pub mod template;

pub use humanize::{
    format_clock_time_seconds, format_duration_human, is_wakeup_title, ordinal_word,
    timer_alarm_time_seconds, timer_duration_seconds, timer_initial_duration_seconds,
    timer_is_alarm, timer_label, timer_labels, timer_remaining_label,
};
pub use serde_json::{json, Value};
pub use template::{
    inanimate_number, Animacy, CommandBuilder, CommandSpec, ElseBranchSpec, Number,
    RulePackBuilder, RulePackSpec, WordFeatures, RULE_LANGUAGE_VERSION,
};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolError {
    pub code: String,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
    #[serde(default)]
    pub retryable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<Value>,
}

impl ToolError {
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.to_string(),
            message: message.into(),
            field: None,
            retryable: false,
            details: None,
        }
    }

    pub fn with_field(mut self, field: impl Into<String>) -> Self {
        self.field = Some(field.into());
        self
    }

    pub fn with_hint(mut self, hint: impl AsRef<str>) -> Self {
        let hint = hint.as_ref().trim();
        if !hint.is_empty() && !self.message.contains(hint) {
            if !self.message.ends_with('.') {
                self.message.push('.');
            }
            self.message.push_str(" Hint: ");
            self.message.push_str(hint);
        }
        self
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolResult {
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<ToolError>,
}

impl ToolResult {
    pub fn success(data: Value) -> Self {
        Self {
            ok: true,
            data: Some(data),
            error: None,
        }
    }

    pub fn failure(error: ToolError) -> Self {
        Self {
            ok: false,
            data: None,
            error: Some(error),
        }
    }
}

pub const DEFAULT_RESPONSE_CAPACITY: usize = 2 * 1024 * 1024;

#[cfg(target_arch = "wasm32")]
#[link(wasm_import_module = "sailfish")]
extern "C" {
    #[link_name = "capability"]
    fn host_capability(req_ptr: i32, req_len: i32, out_ptr: i32, out_cap: i32) -> i32;
}

/// Call a host capability (`notes.create`, `timers.list`, `system.time`, ...).
pub fn host_call(capability_name: &str, arguments: Value) -> ToolResult {
    let request = json!({
        "capability": capability_name,
        "arguments": arguments,
    });
    let request_bytes = match serde_json::to_vec(&request) {
        Ok(bytes) => bytes,
        Err(error) => {
            return ToolResult::failure(ToolError::new(
                "failed",
                format!("failed to encode host capability request: {error}"),
            ))
        }
    };
    #[cfg(target_arch = "wasm32")]
    {
        let mut out = vec![0u8; DEFAULT_RESPONSE_CAPACITY];
        let written = unsafe {
            host_capability(
                request_bytes.as_ptr() as i32,
                request_bytes.len() as i32,
                out.as_mut_ptr() as i32,
                out.len() as i32,
            )
        };
        if written < 0 {
            return ToolResult::failure(ToolError::new(
                "unavailable",
                "host capability call failed",
            ));
        }
        let written = written as usize;
        if written > out.len() {
            return ToolResult::failure(ToolError::new(
                "failed",
                "host capability returned an oversized response",
            ));
        }
        serde_json::from_slice::<ToolResult>(&out[..written]).unwrap_or_else(|error| {
            ToolResult::failure(ToolError::new(
                "failed",
                format!("invalid host capability response: {error}"),
            ))
        })
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = request_bytes;
        ToolResult::failure(ToolError::new(
            "unavailable",
            "host capability imports are only available in wasm32 extensions",
        ))
    }
}

pub fn alloc_buffer(len: i32) -> i32 {
    if len < 0 {
        return 0;
    }
    let boxed = vec![0u8; len as usize].into_boxed_slice();
    let ptr = boxed.as_ptr() as i32;
    std::mem::forget(boxed);
    ptr
}

pub fn dealloc_buffer(ptr: i32, len: i32) {
    if ptr == 0 || len <= 0 {
        return;
    }
    let raw = std::ptr::slice_from_raw_parts_mut(ptr as *mut u8, len as usize);
    unsafe {
        drop(Box::from_raw(raw));
    }
}

fn pack_bytes(bytes: Vec<u8>) -> i64 {
    let boxed = bytes.into_boxed_slice();
    let ptr = boxed.as_ptr() as u32;
    let len = boxed.len() as u32;
    std::mem::forget(boxed);
    (((ptr as u64) << 32) | len as u64) as i64
}

pub fn invoke_handler(req_ptr: i32, req_len: i32, handler: fn(&str, Value) -> ToolResult) -> i64 {
    let result = if req_ptr < 0 || req_len < 0 {
        ToolResult::failure(ToolError::new(
            "invalid_argument",
            "invalid request pointer or length",
        ))
    } else {
        let bytes = unsafe { std::slice::from_raw_parts(req_ptr as *const u8, req_len as usize) };
        match serde_json::from_slice::<Value>(bytes) {
            Ok(request) => {
                let action = request.get("action").and_then(Value::as_str).unwrap_or("");
                let arguments = request
                    .get("arguments")
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                handler(action, arguments)
            }
            Err(error) => ToolResult::failure(ToolError::new(
                "invalid_argument",
                format!("invalid request JSON: {error}"),
            )),
        }
    };
    let bytes = serde_json::to_vec(&result).unwrap_or_else(|_| {
        br#"{"ok":false,"error":{"code":"failed","message":"serialize failed","retryable":false}}"#
            .to_vec()
    });
    pack_bytes(bytes)
}

pub fn rules_handler(rules: fn() -> RulePackSpec) -> i64 {
    let spec = rules();
    let bytes = serde_json::to_vec(&spec).unwrap_or_else(|_| b"{}".to_vec());
    pack_bytes(bytes)
}

pub fn encode_rules(rules: RulePackSpec) -> String {
    serde_json::to_string(&rules).unwrap_or_else(|_| "{}".to_string())
}

#[macro_export]
macro_rules! export_extension {
    ($handler:path, $rules:path) => {
        #[cfg(target_arch = "wasm32")]
        #[no_mangle]
        pub extern "C" fn alloc(len: i32) -> i32 {
            $crate::alloc_buffer(len)
        }

        #[cfg(target_arch = "wasm32")]
        #[no_mangle]
        pub extern "C" fn dealloc(ptr: i32, len: i32) {
            $crate::dealloc_buffer(ptr, len)
        }

        #[cfg(target_arch = "wasm32")]
        #[no_mangle]
        pub extern "C" fn invoke(req_ptr: i32, req_len: i32) -> i64 {
            $crate::invoke_handler(req_ptr, req_len, $handler)
        }

        #[cfg(target_arch = "wasm32")]
        #[no_mangle]
        pub extern "C" fn rules_json() -> i64 {
            $crate::rules_handler($rules)
        }
    };
}
