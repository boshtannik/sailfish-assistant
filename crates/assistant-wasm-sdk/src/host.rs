use assistant_contract::protocol::{FIELD_ARGUMENTS, FIELD_CAPABILITY};
use assistant_contract::{Capability, ErrorCode, ToolError, ToolResult};
use serde_json::{json, Value};

/// Default output buffer for host capability responses. Covers the 1 MiB max
/// note body plus JSON envelope overhead.
pub const DEFAULT_RESPONSE_CAPACITY: usize = 2 * 1024 * 1024;

#[cfg(target_arch = "wasm32")]
#[link(wasm_import_module = "sailfish")]
extern "C" {
    fn capability(req_ptr: i32, req_len: i32, out_ptr: i32, out_cap: i32) -> i32;
}

/// Call a host capability such as `notes.get` or `timers.create`.
///
/// Returns the host's `ToolResult` envelope. Host-level protocol failures are
/// returned as a structured `failed`/`unavailable` ToolResult so plugin code can
/// simply pass the result through.
pub fn call(target: Capability, arguments: Value) -> ToolResult {
    call_with_capacity(target, arguments, DEFAULT_RESPONSE_CAPACITY)
}

/// Like [`call`], but with a custom output buffer capacity.
pub fn call_with_capacity(target: Capability, arguments: Value, capacity: usize) -> ToolResult {
    let request = json!({
        (FIELD_CAPABILITY): target.as_str(),
        (FIELD_ARGUMENTS): arguments,
    });
    let request_bytes = match serde_json::to_vec(&request) {
        Ok(bytes) => bytes,
        Err(error) => {
            return failure(
                ErrorCode::Failed,
                format!("failed to encode host capability request: {error}."),
            )
        }
    };

    #[cfg(target_arch = "wasm32")]
    {
        let mut out = vec![0u8; capacity];
        // Safety: both buffers remain alive for the duration of the call; the host
        // only reads/writes within the given lengths.
        let written = unsafe {
            capability(
                request_bytes.as_ptr() as i32,
                request_bytes.len() as i32,
                out.as_mut_ptr() as i32,
                out.len() as i32,
            )
        };
        if written < 0 {
            let message = match written {
                -1 => "host rejected capability request (invalid pointer or encoding).",
                -2 => {
                    "host capability output buffer is too small (write capabilities need >= 64 KiB)."
                }
                _ => "host capability call failed.",
            };
            return failure(ErrorCode::Unavailable, message);
        }
        let written = written as usize;
        if written > out.len() {
            return failure(
                ErrorCode::Failed,
                "host capability returned a length beyond its output buffer.",
            );
        }
        match serde_json::from_slice::<ToolResult>(&out[..written]) {
            Ok(result) => result,
            Err(error) => failure(
                ErrorCode::Failed,
                format!("invalid ToolResult JSON from host capability: {error}."),
            ),
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = (capacity, request_bytes);
        failure(
            ErrorCode::Unavailable,
            "host capability imports are only available in wasm32 plugins.",
        )
    }
}

fn failure(code: ErrorCode, message: impl Into<String>) -> ToolResult {
    ToolResult::failure(
        ToolError::new(code, message)
            .with_hint("tell the user the capability call failed; do not retry the same host call in a loop.")
            .retryable(false),
    )
}
