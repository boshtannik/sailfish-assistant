use assistant_contract::protocol::{FIELD_ARGUMENTS, FIELD_TOOL};
use assistant_contract::{ErrorCode, ToolError, ToolResult};
use serde_json::Value;

/// Allocate a zeroed buffer for the host to write request bytes into.
pub fn alloc_buffer(len: i32) -> i32 {
    if len < 0 {
        return 0;
    }
    let boxed = vec![0u8; len as usize].into_boxed_slice();
    let ptr = boxed.as_ptr() as i32;
    std::mem::forget(boxed);
    ptr
}

/// Release a buffer previously returned by `alloc_buffer` or our result serializer.
pub fn dealloc_buffer(ptr: i32, len: i32) {
    if ptr == 0 || len <= 0 {
        return;
    }
    let raw = std::ptr::slice_from_raw_parts_mut(ptr as *mut u8, len as usize);
    // Safety: pointers passed here are the exact boxed-slice allocations created below.
    unsafe {
        drop(Box::from_raw(raw));
    }
}

/// Read a `{"tool","arguments"}` request, invoke the handler, serialize the `ToolResult`
/// envelope, and return packed `(ptr << 32) | len` to the host.
pub fn call_handler(req_ptr: i32, req_len: i32, handler: fn(&str, Value) -> ToolResult) -> i64 {
    let result = if req_ptr < 0 || req_len < 0 {
        failure(
            ErrorCode::InvalidArgument,
            "invalid request pointer or length.",
        )
    } else {
        // Safety: the host passes a valid buffer of req_len bytes from alloc_buffer.
        let bytes = unsafe { std::slice::from_raw_parts(req_ptr as *const u8, req_len as usize) };
        match serde_json::from_slice::<Value>(bytes) {
            Ok(request) => match request.get(FIELD_TOOL).and_then(Value::as_str) {
                Some(tool) => {
                    let arguments = request
                        .get(FIELD_ARGUMENTS)
                        .cloned()
                        .unwrap_or_else(|| Value::Object(Default::default()));
                    handler(tool, arguments)
                }
                None => failure(
                    ErrorCode::InvalidArgument,
                    "request JSON must include string field `tool`.",
                ),
            },
            Err(error) => failure(
                ErrorCode::InvalidArgument,
                format!("request JSON is invalid: {error}."),
            ),
        }
    };

    let bytes = serde_json::to_vec(&result).unwrap_or_else(|_| {
        br#"{"ok":false,"error":{"code":"failed","message":"failed to serialize ToolResult"}}"#
            .to_vec()
    });
    let boxed = bytes.into_boxed_slice();
    let ptr = boxed.as_ptr() as u32;
    let len = boxed.len() as u32;
    std::mem::forget(boxed);
    (((ptr as u64) << 32) | len as u64) as i64
}

fn failure(code: ErrorCode, message: impl Into<String>) -> ToolResult {
    ToolResult::failure(
        ToolError::new(code, message)
            .with_hint("fix the plugin host request; do not retry the same malformed call.")
            .retryable(false),
    )
}
