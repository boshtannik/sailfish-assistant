use std::fs;
use std::path::{Component, Path};

use assistant_contract::{
    has_errors, validate_package, ErrorCode, PackageMetadata, Plugin, Runtime, Severity, ToolError,
    ToolResult,
};
use serde_json::{json, Value};
use thiserror::Error;
use wasmi::{Engine, Instance, Linker, Memory, Module, Store, TypedFunc};

const DEFAULT_FUEL_PER_CALL: u64 = 1_000_000;
const DEFAULT_MAX_REQUEST_BYTES: usize = 1_048_576;
const DEFAULT_MAX_RESPONSE_BYTES: usize = 4 * 1024 * 1024;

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

/// WASM plugin ABI v0 prototype.
///
/// The module must export linear memory as `memory` and:
/// - `alloc(len: i32) -> i32` — allocate a buffer for the request JSON
/// - `dealloc(ptr: i32, len: i32)` — release a buffer
/// - `call_tool(req_ptr: i32, req_len: i32) -> i64` — read `{"tool","arguments"}` JSON,
///   return packed `(result_ptr << 32) | result_len` pointing at a `ToolResult` JSON envelope
///
/// v0 modules must not import host functions; capability host imports come next.
pub struct WasmPlugin {
    metadata: PackageMetadata,
    config: WasmPluginConfig,
    store: Store<()>,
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
        let path = package_dir.as_ref().join(relative);
        let bytes = fs::read(&path).map_err(|source| WasmPluginError::Io {
            path: path.display().to_string(),
            source,
        })?;
        Self::from_bytes(metadata, &bytes, config)
    }

    pub fn from_bytes(
        metadata: &PackageMetadata,
        wasm: impl AsRef<[u8]>,
        config: WasmPluginConfig,
    ) -> Result<Self, WasmPluginError> {
        validate_metadata(metadata)?;

        let mut engine_config = wasmi::Config::default();
        engine_config.consume_fuel(true);
        let engine = Engine::new(&engine_config);
        let module = Module::new(&engine, wasm.as_ref())
            .map_err(|error| WasmPluginError::Load(format!("module parse: {error}")))?;

        let mut store = Store::new(&engine, ());
        let linker: Linker<()> = Linker::new(&engine);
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

        // Best-effort release; a dealloc trap is reported only if it prevents returning data? Keep data.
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
