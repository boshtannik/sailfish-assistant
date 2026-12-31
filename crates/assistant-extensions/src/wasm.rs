use std::fs;
use std::path::Path;

use assistant_contract::{ErrorCode, ToolError, ToolResult};
use serde_json::{json, Value};
use wasmi::{Caller, Engine, Extern, Instance, Linker, Memory, Module, Store, TypedFunc};

use crate::host_services::{required_permission, HostServices};

const DEFAULT_FUEL_PER_CALL: u64 = 10_000_000;
const DEFAULT_MAX_REQUEST_BYTES: usize = 1_048_576;
const DEFAULT_MAX_RESPONSE_BYTES: usize = 4 * 1024 * 1024;
const MIN_WRITE_RESPONSE_CAPACITY: usize = 65_536;
const HOST_MODULE: &str = "sailfish";
const HOST_CAPABILITY_FN: &str = "capability";

struct WasmHostState {
    services: Option<HostServices>,
    extension_id: String,
    permissions: Vec<String>,
}

/// Loaded extension WASM module.
///
/// ABI:
/// - exports `memory`, `alloc(i32) -> i32`, `dealloc(i32, i32) -> ()`,
///   `invoke(req_ptr: i32, req_len: i32) -> i64`,
///   `rules_json() -> i64`
/// - request JSON: `{"action":"<name>","arguments":{...}}`
/// - response JSON: `ToolResult` envelope (`{"ok":true,"data":...}` or
///   `{"ok":false,"error":{"code":"...","message":"..."}}`)
/// - return value packs `(response_ptr << 32) | response_len`
/// - optional host import `sailfish.capability(req_ptr, req_len, out_ptr, out_cap) -> i32`
pub struct WasmExtension {
    store: Store<WasmHostState>,
    memory: Memory,
    alloc: TypedFunc<i32, i32>,
    dealloc: TypedFunc<(i32, i32), ()>,
    invoke: TypedFunc<(i32, i32), i64>,
    rules_json: TypedFunc<(), i64>,
    _instance: Instance,
}

impl WasmExtension {
    pub fn load(
        path: &Path,
        services: Option<HostServices>,
        extension_id: &str,
        permissions: &[String],
    ) -> Result<Self, String> {
        let bytes =
            fs::read(path).map_err(|error| format!("read `{}`: {error}", path.display()))?;
        let mut config = wasmi::Config::default();
        config.consume_fuel(true);
        let engine = Engine::new(&config);
        let module = Module::new(&engine, bytes.as_slice())
            .map_err(|error| format!("parse wasm: {error}"))?;
        let mut store = Store::new(
            &engine,
            WasmHostState {
                services,
                extension_id: extension_id.to_string(),
                permissions: permissions.to_vec(),
            },
        );
        let mut linker: Linker<WasmHostState> = Linker::new(&engine);
        linker
            .func_wrap(
                HOST_MODULE,
                HOST_CAPABILITY_FN,
                |mut caller: Caller<'_, WasmHostState>,
                 req_ptr: i32,
                 req_len: i32,
                 out_ptr: i32,
                 out_cap: i32|
                 -> i32 {
                    host_capability(&mut caller, req_ptr, req_len, out_ptr, out_cap)
                },
            )
            .map_err(|error| format!("host import setup: {error}"))?;
        let instance = linker
            .instantiate_and_start(&mut store, &module)
            .map_err(|error| format!("instantiate wasm: {error}"))?;
        let memory = instance
            .get_memory(&store, "memory")
            .ok_or_else(|| "missing exported memory `memory`".to_string())?;
        let alloc = instance
            .get_typed_func::<i32, i32>(&store, "alloc")
            .map_err(|error| format!("export `alloc`: {error}"))?;
        let dealloc = instance
            .get_typed_func::<(i32, i32), ()>(&store, "dealloc")
            .map_err(|error| format!("export `dealloc`: {error}"))?;
        let invoke = instance
            .get_typed_func::<(i32, i32), i64>(&store, "invoke")
            .map_err(|error| format!("export `invoke`: {error}"))?;
        let rules_json = instance
            .get_typed_func::<(), i64>(&store, "rules_json")
            .map_err(|error| format!("export `rules_json`: {error}"))?;
        Ok(Self {
            store,
            memory,
            alloc,
            dealloc,
            invoke,
            rules_json,
            _instance: instance,
        })
    }

    /// Read the extension's embedded Rust-built template JSON.
    pub fn rules_json(&mut self) -> Result<String, String> {
        self.store
            .set_fuel(DEFAULT_FUEL_PER_CALL)
            .map_err(|error| format!("set fuel: {error}"))?;
        let packed = self
            .rules_json
            .call(&mut self.store, ())
            .map_err(|error| format!("rules_json trapped: {error}"))? as u64;
        let bytes = self.take_packed_result(packed, "rules_json")?;
        let text = String::from_utf8(bytes)
            .map_err(|error| format!("rules_json is not valid UTF-8: {error}"))?;
        if text.trim().is_empty() || text.trim() == "{}" {
            return Err("rules_json exported an empty template".to_string());
        }
        Ok(text)
    }

    pub fn invoke(&mut self, action: &str, arguments: Value) -> ToolResult {
        match self.invoke_inner(action, arguments) {
            Ok(result) => result,
            Err(error) => {
                ToolResult::failure(ToolError::new(ErrorCode::Failed, error).retryable(false))
            }
        }
    }

    fn invoke_inner(&mut self, action: &str, arguments: Value) -> Result<ToolResult, String> {
        let request = json!({
            "action": action,
            "arguments": arguments,
        });
        let bytes =
            serde_json::to_vec(&request).map_err(|error| format!("encode request: {error}"))?;
        if bytes.len() > DEFAULT_MAX_REQUEST_BYTES {
            return Err(format!(
                "request is {} bytes, exceeding limit {DEFAULT_MAX_REQUEST_BYTES}",
                bytes.len()
            ));
        }
        let len = i32::try_from(bytes.len()).map_err(|_| "request too large".to_string())?;
        self.store
            .set_fuel(DEFAULT_FUEL_PER_CALL)
            .map_err(|error| format!("set fuel: {error}"))?;
        let ptr = self
            .alloc
            .call(&mut self.store, len)
            .map_err(|error| format!("alloc trapped: {error}"))?;
        if ptr < 0 {
            return Err(format!("alloc returned negative pointer {ptr}"));
        }
        let start = ptr as usize;
        let end = start
            .checked_add(bytes.len())
            .ok_or_else(|| "request pointer overflow".to_string())?;
        {
            let memory = self.memory.data_mut(&mut self.store);
            if end > memory.len() {
                return Err(format!(
                    "alloc buffer {start}..{end} outside memory {}",
                    memory.len()
                ));
            }
            memory[start..end].copy_from_slice(&bytes);
        }
        let packed = self
            .invoke
            .call(&mut self.store, (ptr, len))
            .map_err(|error| format!("invoke trapped: {error}"))? as u64;
        let response = self.take_packed_result(packed, "invoke");
        let _ = self.dealloc.call(&mut self.store, (ptr, len));
        let response = response?;
        let result: ToolResult = serde_json::from_slice(&response)
            .map_err(|error| format!("invalid ToolResult JSON from extension: {error}"))?;
        validate_result(&result)?;
        Ok(result)
    }

    fn take_packed_result(&mut self, packed: u64, label: &str) -> Result<Vec<u8>, String> {
        let response_ptr = (packed >> 32) as u32;
        let response_len = (packed & 0xffff_ffff) as u32;
        if response_len as usize > DEFAULT_MAX_RESPONSE_BYTES {
            return Err(format!(
                "{label} response is {} bytes, exceeding limit {DEFAULT_MAX_RESPONSE_BYTES}",
                response_len
            ));
        }
        let start = response_ptr as usize;
        let end = start
            .checked_add(response_len as usize)
            .ok_or_else(|| format!("{label} response pointer overflow"))?;
        let response = {
            let memory = self.memory.data(&self.store);
            if end > memory.len() {
                return Err(format!(
                    "{label} response buffer {start}..{end} outside memory {}",
                    memory.len()
                ));
            }
            memory[start..end].to_vec()
        };
        let _ = self
            .dealloc
            .call(&mut self.store, (response_ptr as i32, response_len as i32));
        Ok(response)
    }
}

fn host_capability(
    caller: &mut Caller<'_, WasmHostState>,
    req_ptr: i32,
    req_len: i32,
    out_ptr: i32,
    out_cap: i32,
) -> i32 {
    if req_ptr < 0 || req_len < 0 || out_ptr < 0 || out_cap < 0 {
        return -1;
    }
    if req_len as usize > DEFAULT_MAX_REQUEST_BYTES {
        return -1;
    }
    let Some(Extern::Memory(memory)) = caller.get_export("memory") else {
        return -1;
    };
    let request = {
        let data = memory.data(&*caller);
        let start = req_ptr as usize;
        let Some(end) = start.checked_add(req_len as usize) else {
            return -1;
        };
        let Some(slice) = data.get(start..end) else {
            return -1;
        };
        slice.to_vec()
    };
    let parsed: Result<Value, _> = serde_json::from_slice(&request);
    let result = match parsed {
        Ok(Value::Object(mut object)) => {
            let capability = object
                .remove("capability")
                .and_then(|value| value.as_str().map(str::to_string));
            let arguments = object.remove("arguments").unwrap_or_else(|| json!({}));
            let Some(capability) = capability else {
                return write_capability_response(
                    memory,
                    caller,
                    out_ptr,
                    out_cap,
                    &ToolResult::failure(
                        ToolError::new(
                            ErrorCode::InvalidArgument,
                            "capability request must include string `capability`.",
                        )
                        .retryable(false),
                    ),
                );
            };
            let Some(required) = required_permission(&capability) else {
                return write_capability_response(
                    memory,
                    caller,
                    out_ptr,
                    out_cap,
                    &ToolResult::failure(
                        ToolError::new(
                            ErrorCode::NotFound,
                            format!("unknown capability `{capability}`."),
                        )
                        .retryable(false),
                    ),
                );
            };
            let granted = caller
                .data()
                .permissions
                .iter()
                .any(|permission| permission == required);
            if !granted {
                let extension_id = caller.data().extension_id.clone();
                return write_capability_response(
                    memory,
                    caller,
                    out_ptr,
                    out_cap,
                    &ToolResult::failure(
                        ToolError::new(
                            ErrorCode::PermissionDenied,
                            format!(
                                "extension `{extension_id}` is missing permission `{required}` for capability `{capability}`; the call was not executed."
                            ),
                        )
                        .retryable(false),
                    ),
                );
            }
            let writes = matches!(
                capability.as_str(),
                "notes.create"
                    | "notes.append"
                    | "notes.append_latest"
                    | "notes.delete"
                    | "notes.remove_text"
                    | "timers.create"
                    | "timers.cancel"
                    | "alarms.wake"
                    | "alarms.cancel"
            );
            if writes && (out_cap as usize) < MIN_WRITE_RESPONSE_CAPACITY {
                return -2;
            }
            let Some(services) = caller.data().services.clone() else {
                return write_capability_response(
                    memory,
                    caller,
                    out_ptr,
                    out_cap,
                    &ToolResult::failure(
                        ToolError::new(
                            ErrorCode::Unavailable,
                            "host capabilities are not configured for this extension.",
                        )
                        .retryable(false),
                    ),
                );
            };
            services.dispatch(&capability, arguments)
        }
        Ok(_) => ToolResult::failure(
            ToolError::new(
                ErrorCode::InvalidArgument,
                "capability request must be a JSON object.",
            )
            .retryable(false),
        ),
        Err(error) => ToolResult::failure(
            ToolError::new(
                ErrorCode::InvalidArgument,
                format!("capability request is not valid JSON: {error}"),
            )
            .retryable(false),
        ),
    };
    write_capability_response(memory, caller, out_ptr, out_cap, &result)
}

fn write_capability_response(
    memory: Memory,
    caller: &mut Caller<'_, WasmHostState>,
    out_ptr: i32,
    out_cap: i32,
    result: &ToolResult,
) -> i32 {
    if out_ptr < 0 || out_cap < 0 {
        return -1;
    }
    let Ok(bytes) = serde_json::to_vec(result) else {
        return -1;
    };
    if bytes.len() > out_cap as usize {
        return -2;
    }
    let start = out_ptr as usize;
    let Some(end) = start.checked_add(bytes.len()) else {
        return -1;
    };
    let data = memory.data_mut(caller);
    if end > data.len() {
        return -1;
    }
    data[start..end].copy_from_slice(&bytes);
    i32::try_from(bytes.len()).unwrap_or(i32::MAX)
}

fn validate_result(result: &ToolResult) -> Result<(), String> {
    match (result.ok, result.data.is_some(), result.error.is_some()) {
        (true, _, true) => Err("ToolResult with ok=true must not include error".to_string()),
        (false, _, false) => Err("ToolResult with ok=false must include error".to_string()),
        _ => Ok(()),
    }
}
