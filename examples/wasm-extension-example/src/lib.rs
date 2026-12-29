use serde_json::{json, Value};

#[no_mangle]
pub extern "C" fn alloc(len: i32) -> i32 {
    if len < 0 {
        return 0;
    }
    let boxed = vec![0u8; len as usize].into_boxed_slice();
    let ptr = boxed.as_ptr() as i32;
    std::mem::forget(boxed);
    ptr
}

#[no_mangle]
pub extern "C" fn dealloc(ptr: i32, len: i32) {
    if ptr == 0 || len <= 0 {
        return;
    }
    let raw = std::ptr::slice_from_raw_parts_mut(ptr as *mut u8, len as usize);
    unsafe {
        drop(Box::from_raw(raw));
    }
}

#[no_mangle]
pub extern "C" fn invoke(req_ptr: i32, req_len: i32) -> i64 {
    let result = if req_ptr < 0 || req_len < 0 {
        fail("invalid request pointer or length")
    } else {
        let bytes = unsafe { std::slice::from_raw_parts(req_ptr as *const u8, req_len as usize) };
        match serde_json::from_slice::<Value>(bytes) {
            Ok(request) => {
                let action = request.get("action").and_then(Value::as_str).unwrap_or("");
                let arguments = request
                    .get("arguments")
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                match action {
                    "hello_greet" => {
                        let name = arguments
                            .get("name")
                            .and_then(Value::as_str)
                            .filter(|name| !name.trim().is_empty())
                            .unwrap_or("world");
                        json!({"ok": true, "data": {"message": format!("Hello, {name}!")}})
                    }
                    other => fail(&format!("unknown action `{other}`")),
                }
            }
            Err(error) => fail(&format!("invalid request JSON: {error}")),
        }
    };
    let bytes = serde_json::to_vec(&result).unwrap_or_else(|_| {
        br#"{"ok":false,"error":{"code":"failed","message":"serialize failed","retryable":false}}"#
            .to_vec()
    });
    let boxed = bytes.into_boxed_slice();
    let ptr = boxed.as_ptr() as u32;
    let len = boxed.len() as u32;
    std::mem::forget(boxed);
    (((ptr as u64) << 32) | len as u64) as i64
}

fn fail(message: &str) -> Value {
    json!({
        "ok": false,
        "error": {
            "code": "failed",
            "message": message,
            "retryable": false
        }
    })
}
