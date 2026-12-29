use std::collections::HashSet;
use std::fs;
use std::path::{Component, Path};
use std::sync::{Arc, Mutex};

use assistant_capabilities::HostCapabilities;
use assistant_contract::{
    has_errors, validate_package, ErrorCode, PackageMetadata, Plugin, Runtime, Severity, ToolError,
    ToolResult,
};
use serde_json::{json, Value};
use thiserror::Error;
use wasmi::{Caller, Engine, Extern, Instance, Linker, Memory, Module, Store, TypedFunc};

const DEFAULT_FUEL_PER_CALL: u64 = 10_000_000;
const DEFAULT_MAX_REQUEST_BYTES: usize = 1_048_576;
const DEFAULT_MAX_RESPONSE_BYTES: usize = 4 * 1024 * 1024;
const HOST_MODULE: &str = "sailfish";
const HOST_CAPABILITY_FN: &str = "capability";
/// Writes must have at least this much output buffer before any side effect.
const MIN_WRITE_RESPONSE_CAPACITY: usize = 65_536;

#[derive(Debug, Clone)]
pub struct WasmPluginConfig {
    /// Fuel budget for one `call_tool` invocation (including alloc/write/result/dealloc).
    pub fuel_per_call: u64,
    pub max_request_bytes: usize,
    pub max_response_bytes: usize,
}

impl Default for WasmPluginConfig {
    fn default() -> Self {
        Self {
            fuel_per_call: DEFAULT_FUEL_PER_CALL,
            max_request_bytes: DEFAULT_MAX_REQUEST_BYTES,
            max_response_bytes: DEFAULT_MAX_RESPONSE_BYTES,
        }
    }
}

#[derive(Debug, Error)]
pub enum WasmPluginError {
    #[error("package failed contract validation: {0}")]
    InvalidContract(String),
    #[error("package runtime is not wasm")]
    NotWasm,
    #[error("wasm package has no artifact entry")]
    MissingEntry,
    #[error("invalid wasm artifact path `{0}`")]
    InvalidEntry(String),
    #[error("could not read wasm artifact `{path}`: {source}")]
    Io {
        path: String,
        source: std::io::Error,
    },
    #[error("could not load wasm plugin: {0}")]
    Load(String),
}

struct HostState {
    capabilities: Option<Arc<Mutex<HostCapabilities>>>,
    granted_permissions: HashSet<String>,
}

/// WASM plugin ABI v0 with optional host capability imports.
///
/// The module must export linear memory as `memory` and:
/// - `alloc(len: i32) -> i32` — allocate a buffer for the request JSON
/// - `dealloc(ptr: i32, len: i32)` — release a buffer
/// - `call_tool(req_ptr: i32, req_len: i32) -> i64` — read `{"tool","arguments"}` JSON,
///   return packed `(result_ptr << 32) | result_len` pointing at a `ToolResult` JSON envelope
///
/// A module may import `sailfish.capability(req_ptr, req_len, out_ptr, out_cap) -> i32`
/// to call a host capability (see `docs/WASM_ABI.md`).
pub struct WasmPlugin {
    metadata: PackageMetadata,
    config: WasmPluginConfig,
    store: Store<HostState>,
    memory: Memory,
    alloc: TypedFunc<i32, i32>,
    dealloc: TypedFunc<(i32, i32), ()>,
    call_tool: TypedFunc<(i32, i32), i64>,
    _instance: Instance,
}

impl WasmPlugin {
    pub fn from_package_dir(
        metadata: &PackageMetadata,
        package_dir: impl AsRef<Path>,
        config: WasmPluginConfig,
    ) -> Result<Self, WasmPluginError> {
        Self::from_package_dir_inner(metadata, package_dir.as_ref(), None, config)
    }

    pub fn from_package_dir_with_capabilities(
        metadata: &PackageMetadata,
        package_dir: impl AsRef<Path>,
        capabilities: Arc<Mutex<HostCapabilities>>,
        config: WasmPluginConfig,
    ) -> Result<Self, WasmPluginError> {
        Self::from_package_dir_inner(metadata, package_dir.as_ref(), Some(capabilities), config)
    }

    fn from_package_dir_inner(
        metadata: &PackageMetadata,
        package_dir: &Path,
        capabilities: Option<Arc<Mutex<HostCapabilities>>>,
        config: WasmPluginConfig,
    ) -> Result<Self, WasmPluginError> {
        validate_metadata(metadata)?;
        let entry = metadata
            .manifest
            .entry
            .as_deref()
            .ok_or(WasmPluginError::MissingEntry)?;
        let relative = Path::new(entry);
        if relative.is_absolute()
            || relative
                .components()
                .any(|component| !matches!(component, Component::Normal(_)))
        {
            return Err(WasmPluginError::InvalidEntry(entry.to_string()));
        }
        let path = package_dir.join(relative);
        let bytes = fs::read(&path).map_err(|source| WasmPluginError::Io {
            path: path.display().to_string(),
            source,
        })?;
        Self::from_bytes_inner(metadata, &bytes, capabilities, config)
    }

    pub fn from_bytes(
        metadata: &PackageMetadata,
        wasm: impl AsRef<[u8]>,
        config: WasmPluginConfig,
    ) -> Result<Self, WasmPluginError> {
        Self::from_bytes_inner(metadata, wasm.as_ref(), None, config)
    }

    pub fn from_bytes_with_capabilities(
        metadata: &PackageMetadata,
        wasm: impl AsRef<[u8]>,
        capabilities: Arc<Mutex<HostCapabilities>>,
        config: WasmPluginConfig,
    ) -> Result<Self, WasmPluginError> {
        Self::from_bytes_inner(metadata, wasm.as_ref(), Some(capabilities), config)
    }

    fn from_bytes_inner(
        metadata: &PackageMetadata,
        wasm: &[u8],
        capabilities: Option<Arc<Mutex<HostCapabilities>>>,
        config: WasmPluginConfig,
    ) -> Result<Self, WasmPluginError> {
        validate_metadata(metadata)?;

        let mut engine_config = wasmi::Config::default();
        engine_config.consume_fuel(true);
        let engine = Engine::new(&engine_config);
        let module = Module::new(&engine, wasm)
            .map_err(|error| WasmPluginError::Load(format!("module parse: {error}")))?;

        let mut store = Store::new(
            &engine,
            HostState {
                capabilities,
                granted_permissions: HashSet::new(),
            },
        );
        let mut linker: Linker<HostState> = Linker::new(&engine);
        linker
            .func_wrap(
                HOST_MODULE,
                HOST_CAPABILITY_FN,
                |mut caller: Caller<'_, HostState>,
                 req_ptr: i32,
                 req_len: i32,
                 out_ptr: i32,
                 out_cap: i32|
                 -> i32 {
                    host_capability(&mut caller, req_ptr, req_len, out_ptr, out_cap)
                },
            )
            .map_err(|error| WasmPluginError::Load(format!("host import setup: {error}")))?;
        let instance = linker
            .instantiate_and_start(&mut store, &module)
            .map_err(|error| WasmPluginError::Load(format!("instantiation: {error}")))?;

        let memory = instance
            .get_memory(&store, "memory")
            .ok_or_else(|| WasmPluginError::Load("missing exported memory `memory`".to_string()))?;
        let alloc = instance
            .get_typed_func::<i32, i32>(&store, "alloc")
            .map_err(|error| WasmPluginError::Load(format!("export `alloc`: {error}")))?;
        let dealloc = instance
            .get_typed_func::<(i32, i32), ()>(&store, "dealloc")
            .map_err(|error| WasmPluginError::Load(format!("export `dealloc`: {error}")))?;
        let call_tool = instance
            .get_typed_func::<(i32, i32), i64>(&store, "call_tool")
            .map_err(|error| WasmPluginError::Load(format!("export `call_tool`: {error}")))?;

        Ok(Self {
            metadata: metadata.clone(),
            config,
            store,
            memory,
            alloc,
            dealloc,
            call_tool,
            _instance: instance,
        })
    }

    fn call_impl(&mut self, tool: &str, arguments: Value) -> Result<ToolResult, String> {
        if !self.metadata.tools.iter().any(|item| item.name == tool) {
            return Err(format!("unknown tool `{tool}`"));
        }

        let request = json!({ "tool": tool, "arguments": arguments });
        let request_bytes =
            serde_json::to_vec(&request).map_err(|error| format!("request encode: {error}"))?;
        if request_bytes.len() > self.config.max_request_bytes {
            return Err(format!(
                "request is {} bytes, exceeding limit {}",
                request_bytes.len(),
                self.config.max_request_bytes
            ));
        }
        let request_len = i32::try_from(request_bytes.len())
            .map_err(|_| "request length does not fit i32".to_string())?;

        self.store
            .set_fuel(self.config.fuel_per_call)
            .map_err(|error| format!("set fuel: {error}"))?;

        let request_ptr = self
            .alloc
            .call(&mut self.store, request_len)
            .map_err(|error| format!("alloc trapped: {error}"))?;
        if request_ptr < 0 {
            return Err(format!("alloc returned negative pointer {request_ptr}"));
        }
        let request_start = request_ptr as usize;
        let request_end = request_start
            .checked_add(request_bytes.len())
            .ok_or_else(|| "request buffer pointer overflow".to_string())?;
        {
            let memory = self.memory.data_mut(&mut self.store);
            if request_end > memory.len() {
                return Err(format!(
                    "alloc returned out-of-bounds buffer {request_start}..{request_end} (memory {})",
                    memory.len()
                ));
            }
            memory[request_start..request_end].copy_from_slice(&request_bytes);
        }

        let packed = self
            .call_tool
            .call(&mut self.store, (request_ptr, request_len))
            .map_err(|error| format!("call_tool trapped: {error}"))?;
        let packed = packed as u64;
        let response_ptr = (packed >> 32) as u32;
        let response_len = (packed & 0xffff_ffff) as u32;
        if response_len as usize > self.config.max_response_bytes {
            return Err(format!(
                "response is {} bytes, exceeding limit {}",
                response_len, self.config.max_response_bytes
            ));
        }
        let response_start = response_ptr as usize;
        let response_end = response_start
            .checked_add(response_len as usize)
            .ok_or_else(|| "response buffer pointer overflow".to_string())?;
        let response_bytes = {
            let memory = self.memory.data(&self.store);
            if response_end > memory.len() {
                return Err(format!(
                    "call_tool returned out-of-bounds buffer {response_start}..{response_end} (memory {})",
                    memory.len()
                ));
            }
            memory[response_start..response_end].to_vec()
        };

        // Best-effort release; traps here do not invalidate an already produced result.
        let _ = self
            .dealloc
            .call(&mut self.store, (response_ptr as i32, response_len as i32));
        let _ = self
            .dealloc
            .call(&mut self.store, (request_ptr, request_len));

        let result: ToolResult = serde_json::from_slice(&response_bytes)
            .map_err(|error| format!("invalid ToolResult JSON: {error}"))?;
        validate_tool_result(&result)?;
        Ok(result)
    }
}

impl Plugin for WasmPlugin {
    fn metadata(&self) -> PackageMetadata {
        self.metadata.clone()
    }

    fn call(&mut self, tool: &str, arguments: Value) -> ToolResult {
        match self.call_impl(tool, arguments) {
            Ok(result) => result,
            Err(message) => {
                let code = if message.starts_with("unknown tool") {
                    ErrorCode::NotFound
                } else {
                    ErrorCode::Failed
                };
                ToolResult::failure(ToolError::new(code, message))
            }
        }
    }

    fn set_granted_permissions(&mut self, permissions: &[String]) {
        self.store.data_mut().granted_permissions = permissions.iter().cloned().collect();
    }
}

fn host_capability(
    caller: &mut Caller<'_, HostState>,
    req_ptr: i32,
    req_len: i32,
    out_ptr: i32,
    out_cap: i32,
) -> i32 {
    if req_ptr < 0 || req_len < 0 {
        return -1;
    }
    let Some(Extern::Memory(memory)) = caller.get_export("memory") else {
        return -1;
    };
    let request_start = req_ptr as usize;
    let Some(request_end) = request_start.checked_add(req_len as usize) else {
        return -1;
    };
    let request_bytes = {
        let data = memory.data(&*caller);
        let Some(slice) = data.get(request_start..request_end) else {
            return -1;
        };
        slice.to_vec()
    };

    let parsed: Result<Value, _> = serde_json::from_slice(&request_bytes);
    let (capability, arguments, request_error) = match parsed {
        Ok(Value::Object(mut object)) => {
            let capability = object
                .remove("capability")
                .and_then(|value| value.as_str().map(str::to_string));
            let arguments = object.remove("arguments").unwrap_or_else(|| json!({}));
            match capability {
                Some(capability) => (capability, arguments, None),
                None => (
                    String::new(),
                    Value::Null,
                    Some("capability request must include a string `capability`".to_string()),
                ),
            }
        }
        Ok(_) => (
            String::new(),
            Value::Null,
            Some("capability request must be a JSON object".to_string()),
        ),
        Err(error) => (
            String::new(),
            Value::Null,
            Some(format!("capability request is not valid JSON: {error}")),
        ),
    };

    let result = if let Some(message) = request_error {
        ToolResult::failure(ToolError::new(ErrorCode::InvalidArgument, message).retryable(false))
    } else {
        let Some(permission) = HostCapabilities::required_permission(&capability) else {
            return write_capability_response(
                memory,
                caller,
                out_ptr,
                out_cap,
                &ToolResult::failure(
                    ToolError::new(
                        ErrorCode::NotFound,
                        format!("unknown capability `{capability}`"),
                    )
                    .retryable(false),
                ),
            );
        };
        if !caller.data().granted_permissions.contains(permission) {
            return write_capability_response(
                memory,
                caller,
                out_ptr,
                out_cap,
                &ToolResult::failure(
                    ToolError::new(
                        ErrorCode::PermissionDenied,
                        format!("missing permission `{permission}` for capability `{capability}`"),
                    )
                    .retryable(false),
                ),
            );
        }
        if HostCapabilities::is_write_capability(&capability)
            && (out_cap < 0 || (out_cap as usize) < MIN_WRITE_RESPONSE_CAPACITY)
        {
            return -2;
        }
        let Some(capabilities) = caller.data().capabilities.clone() else {
            return write_capability_response(
                memory,
                caller,
                out_ptr,
                out_cap,
                &ToolResult::failure(
                    ToolError::new(
                        ErrorCode::Unavailable,
                        "host capabilities are not configured for this plugin",
                    )
                    .retryable(false),
                ),
            );
        };
        let dispatch_result = match capabilities.lock() {
            Ok(mut guard) => guard.dispatch(&capability, arguments),
            Err(_) => ToolResult::failure(
                ToolError::new(ErrorCode::Unavailable, "host capability lock poisoned")
                    .retryable(false),
            ),
        };
        dispatch_result
    };

    write_capability_response(memory, caller, out_ptr, out_cap, &result)
}

fn write_capability_response(
    memory: Memory,
    caller: &mut Caller<'_, HostState>,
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

fn validate_metadata(metadata: &PackageMetadata) -> Result<(), WasmPluginError> {
    let diagnostics = validate_package(metadata, None);
    if has_errors(&diagnostics) {
        let details = diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .map(|d| format!("{}: {} ({})", d.path, d.message, d.code))
            .collect::<Vec<_>>()
            .join("; ");
        return Err(WasmPluginError::InvalidContract(details));
    }
    if metadata.manifest.runtime != Runtime::Wasm {
        return Err(WasmPluginError::NotWasm);
    }
    Ok(())
}

fn validate_tool_result(result: &ToolResult) -> Result<(), String> {
    match (result.ok, result.data.is_some(), result.error.is_some()) {
        (true, _, true) => Err("ToolResult with ok=true must not include error".to_string()),
        (false, _, false) => Err("ToolResult with ok=false must include error".to_string()),
        _ => Ok(()),
    }
}
