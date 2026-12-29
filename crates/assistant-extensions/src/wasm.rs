use std::fs;
use std::path::Path;

use assistant_contract::{ErrorCode, ToolError, ToolResult};
use serde_json::{json, Value};
use wasmi::{Engine, Instance, Linker, Memory, Module, Store, TypedFunc};

const DEFAULT_FUEL_PER_CALL: u64 = 10_000_000;
const DEFAULT_MAX_REQUEST_BYTES: usize = 1_048_576;
const DEFAULT_MAX_RESPONSE_BYTES: usize = 4 * 1024 * 1024;

/// Loaded extension WASM action module.
///
/// ABI:
/// - exports `memory`, `alloc(i32) -> i32`, `dealloc(i32, i32) -> ()`,
///   `invoke(req_ptr: i32, req_len: i32) -> i64`
/// - request JSON: `{"action":"<name>","arguments":{...}}`
/// - response JSON: `ToolResult` envelope (`{"ok":true,"data":...}` or
///   `{"ok":false,"error":{"code":"...","message":"..."}}`)
/// - return value packs `(response_ptr << 32) | response_len`
pub struct WasmExtension {
    store: Store<()>,
    memory: Memory,
    alloc: TypedFunc<i32, i32>,
    dealloc: TypedFunc<(i32, i32), ()>,
    invoke: TypedFunc<(i32, i32), i64>,
    _instance: Instance,
}

impl WasmExtension {
    pub fn load(path: &Path) -> Result<Self, String> {
        let bytes =
            fs::read(path).map_err(|error| format!("read `{}`: {error}", path.display()))?;
        let mut config = wasmi::Config::default();
        config.consume_fuel(true);
        let engine = Engine::new(&config);
        let module = Module::new(&engine, bytes.as_slice())
            .map_err(|error| format!("parse wasm: {error}"))?;
        let mut store = Store::new(&engine, ());
        let linker: Linker<()> = Linker::new(&engine);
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
        Ok(Self {
            store,
            memory,
            alloc,
            dealloc,
            invoke,
            _instance: instance,
        })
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
        let response_ptr = (packed >> 32) as u32;
        let response_len = (packed & 0xffff_ffff) as u32;
        if response_len as usize > DEFAULT_MAX_RESPONSE_BYTES {
            return Err(format!(
                "response is {} bytes, exceeding limit {DEFAULT_MAX_RESPONSE_BYTES}",
                response_len
            ));
        }
        let start = response_ptr as usize;
        let end = start
            .checked_add(response_len as usize)
            .ok_or_else(|| "response pointer overflow".to_string())?;
        let response = {
            let memory = self.memory.data(&self.store);
            if end > memory.len() {
                return Err(format!(
                    "response buffer {start}..{end} outside memory {}",
                    memory.len()
                ));
            }
            memory[start..end].to_vec()
        };
        let _ = self
            .dealloc
            .call(&mut self.store, (response_ptr as i32, response_len as i32));
        let _ = self.dealloc.call(&mut self.store, (ptr, len));
        let result: ToolResult = serde_json::from_slice(&response)
            .map_err(|error| format!("invalid ToolResult JSON from extension: {error}"))?;
        validate_result(&result)?;
        Ok(result)
    }
}

fn validate_result(result: &ToolResult) -> Result<(), String> {
    match (result.ok, result.data.is_some(), result.error.is_some()) {
        (true, _, true) => Err("ToolResult with ok=true must not include error".to_string()),
        (false, _, false) => Err("ToolResult with ok=false must include error".to_string()),
        _ => Ok(()),
    }
}
