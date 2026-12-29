use std::collections::HashSet;
use std::fs;
use std::path::{Component, Path};
use std::sync::{Arc, Mutex};

use assistant_capabilities::HostCapabilities;
use assistant_contract::protocol::{FIELD_ARGUMENTS, FIELD_CAPABILITY, FIELD_TOOL};
use assistant_contract::{
    has_errors, validate_package, Capability, ErrorCode, PackageMetadata, Permission, Plugin,
    Runtime, Severity, ToolError, ToolResult,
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
    granted_permissions: HashSet<Permission>,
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

    fn call_impl(&mut self, tool: &str, arguments: Value) -> Result<ToolResult, ToolError> {
        if !self.metadata.tools.iter().any(|item| item.name == tool) {
            let id = &self.metadata.manifest.id;
            let available = self
                .metadata
                .tools
                .iter()
                .map(|item| item.name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            return Err(ToolError::new(
                ErrorCode::NotFound,
                format!("unknown tool `{tool}`. Available `{id}` tools: {available}."),
            )
            .with_hint(format!(
                "use one of the listed tools or call `{id}_help` for usage; do not invent tool names."
            ))
            .retryable(false));
        }

        let request = json!({
            (FIELD_TOOL): tool,
            (FIELD_ARGUMENTS): arguments,
        });
        let request_bytes = serde_json::to_vec(&request)
            .map_err(|error| failed_error(format!("request encode: {error}")))?;
        if request_bytes.len() > self.config.max_request_bytes {
            return Err(failed_error(format!(
                "request is {} bytes, exceeding limit {}",
                request_bytes.len(),
                self.config.max_request_bytes
            )));
        }
        let request_len = i32::try_from(request_bytes.len())
            .map_err(|_| failed_error("request length does not fit i32"))?;

        self.store
            .set_fuel(self.config.fuel_per_call)
            .map_err(|error| failed_error(format!("set fuel: {error}")))?;

        let request_ptr = self
            .alloc
            .call(&mut self.store, request_len)
            .map_err(|error| failed_error(format!("alloc trapped: {error}")))?;
        if request_ptr < 0 {
            return Err(failed_error(format!(
                "alloc returned negative pointer {request_ptr}"
            )));
        }
        let request_start = request_ptr as usize;
        let request_end = request_start
            .checked_add(request_bytes.len())
            .ok_or_else(|| failed_error("request buffer pointer overflow"))?;
        {
            let memory = self.memory.data_mut(&mut self.store);
            if request_end > memory.len() {
                return Err(failed_error(format!(
                    "alloc returned out-of-bounds buffer {request_start}..{request_end} (memory {})",
                    memory.len()
                )));
            }
            memory[request_start..request_end].copy_from_slice(&request_bytes);
        }

        let packed = self
            .call_tool
            .call(&mut self.store, (request_ptr, request_len))
            .map_err(|error| failed_error(format!("call_tool trapped: {error}")))?;
        let packed = packed as u64;
        let response_ptr = (packed >> 32) as u32;
        let response_len = (packed & 0xffff_ffff) as u32;
        if response_len as usize > self.config.max_response_bytes {
            return Err(failed_error(format!(
                "response is {} bytes, exceeding limit {}",
                response_len, self.config.max_response_bytes
            )));
        }
        let response_start = response_ptr as usize;
        let response_end = response_start
            .checked_add(response_len as usize)
            .ok_or_else(|| failed_error("response buffer pointer overflow"))?;
        let response_bytes = {
            let memory = self.memory.data(&self.store);
            if response_end > memory.len() {
                return Err(failed_error(format!(
                    "call_tool returned out-of-bounds buffer {response_start}..{response_end} (memory {})",
                    memory.len()
                )));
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
            .map_err(|error| failed_error(format!("invalid ToolResult JSON: {error}")))?;
        validate_tool_result(&result).map_err(failed_error)?;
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
            Err(error) => ToolResult::failure(error),
        }
    }

    fn set_granted_permissions(&mut self, permissions: &[String]) {
        self.store.data_mut().granted_permissions = permissions
            .iter()
            .filter_map(|permission| Permission::parse(permission))
            .collect();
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
    let (capability_name, arguments, request_error) = match parsed {
        Ok(Value::Object(mut object)) => {
            let capability = object
                .remove(FIELD_CAPABILITY)
                .and_then(|value| value.as_str().map(str::to_string));
            let arguments = object.remove(FIELD_ARGUMENTS).unwrap_or_else(|| json!({}));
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
        ToolResult::failure(
            ToolError::new(ErrorCode::InvalidArgument, message)
                .with_hint("send a JSON object with string `capability` and object `arguments`; fix the plugin host call.")
                .retryable(false),
        )
    } else {
        let Some(capability) = Capability::parse(&capability_name) else {
            return write_capability_response(
                memory,
                caller,
                out_ptr,
                out_cap,
                &ToolResult::failure(associate_unknown_capability(&capability_name)),
            );
        };
        let permission = capability.required_permission();
        if !caller.data().granted_permissions.contains(&permission) {
            return write_capability_response(
                memory,
                caller,
                out_ptr,
                out_cap,
                &ToolResult::failure(
                    ToolError::new(
                        ErrorCode::PermissionDenied,
                        format!(
                            "missing permission `{permission}` for capability `{capability}`; the call was not executed."
                        ),
                    )
                    .with_hint(format!(
                        "ask the user to grant `{permission}` in the plugin permission settings; do not retry this call."
                    ))
                    .retryable(false),
                ),
            );
        }
        if capability.is_write()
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
                        "host capabilities are not configured for this plugin.",
                    )
                    .with_hint("tell the user the plugin host is not configured; do not retry.")
                    .retryable(false),
                ),
            );
        };
        let dispatch_result = match capabilities.lock() {
            Ok(mut guard) => guard.dispatch(capability, arguments),
            Err(_) => ToolResult::failure(
                ToolError::new(ErrorCode::Unavailable, "host capability lock poisoned.")
                    .with_hint("tell the user the assistant capability service failed; do not retry in a loop.")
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

fn failed_error(message: impl Into<String>) -> ToolError {
    ToolError::new(ErrorCode::Failed, message)
        .with_hint("tell the user the plugin call failed; do not retry the same call unless the message says so.")
        .retryable(false)
}

fn associate_unknown_capability(capability: &str) -> ToolError {
    let known = [
        Capability::TimersCreate,
        Capability::TimersList,
        Capability::TimersGet,
        Capability::TimersCancel,
        Capability::NotesList,
        Capability::NotesSearch,
        Capability::NotesGet,
        Capability::NotesCreate,
        Capability::NotesAppend,
    ]
    .into_iter()
    .map(|item| item.as_str())
    .collect::<Vec<_>>()
    .join(", ");
    ToolError::new(
        ErrorCode::NotFound,
        format!("unknown capability `{capability}`. Known capabilities: {known}."),
    )
    .with_hint(
        "use a known capability or fix the plugin SDK call; do not retry the same capability.",
    )
    .retryable(false)
}

fn validate_tool_result(result: &ToolResult) -> Result<(), String> {
    match (result.ok, result.data.is_some(), result.error.is_some()) {
        (true, _, true) => Err("ToolResult with ok=true must not include error".to_string()),
        (false, _, false) => Err("ToolResult with ok=false must include error".to_string()),
        _ => Ok(()),
    }
}
