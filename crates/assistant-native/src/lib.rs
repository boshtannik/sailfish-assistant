use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use assistant_contract::package::safe_relative_path;
use assistant_contract::protocol::{FIELD_ARGUMENTS, FIELD_TOOL};
use assistant_contract::{
    has_errors, validate_package, ErrorCode, PackageMetadata, Plugin, Runtime, Severity, ToolError,
    ToolResult,
};
use serde_json::{json, Value};
use thiserror::Error;

const DEFAULT_TIMEOUT_MS: u64 = 10_000;
const DEFAULT_MAX_RESPONSE_BYTES: usize = 4 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct NativePluginConfig {
    pub timeout: Duration,
    pub max_response_bytes: usize,
}

impl Default for NativePluginConfig {
    fn default() -> Self {
        Self {
            timeout: Duration::from_millis(DEFAULT_TIMEOUT_MS),
            max_response_bytes: DEFAULT_MAX_RESPONSE_BYTES,
        }
    }
}

#[derive(Debug, Error)]
pub enum NativePluginError {
    #[error("package failed contract validation: {0}")]
    InvalidContract(String),
    #[error("package runtime is not native")]
    NotNative,
    #[error("package has no native binary for architecture `{0}`")]
    MissingBinary(String),
    #[error("invalid native binary path `{0}`")]
    InvalidBinaryPath(String),
    #[error("native binary `{path}` is missing or not a regular file")]
    BinaryNotFound { path: String },
}

/// Native fallback plugin: spawns the per-architecture executable for each tool call.
///
/// Protocol (one process per call):
/// - stdin: `{"tool":"<name>","arguments":{...}}`
/// - stdout: a `ToolResult` JSON envelope
/// - exit code 0 means stdout is authoritative; non-zero is a host-level failure
/// - stderr is diagnostic text included (truncated) in failure messages
///
/// Native plugins are not sandboxed by the host (they can access the OS directly);
/// they are a fallback for cases the WASM capability bridge cannot cover.
pub struct NativePlugin {
    metadata: PackageMetadata,
    binary: PathBuf,
    config: NativePluginConfig,
}

impl NativePlugin {
    pub fn from_package_dir(
        metadata: &PackageMetadata,
        package_dir: impl AsRef<Path>,
        host_arch: &str,
        config: NativePluginConfig,
    ) -> Result<Self, NativePluginError> {
        let diagnostics = validate_package(metadata, None);
        if has_errors(&diagnostics) {
            let details = diagnostics
                .iter()
                .filter(|d| d.severity == Severity::Error)
                .map(|d| format!("{}: {} ({})", d.path, d.message, d.code))
                .collect::<Vec<_>>()
                .join("; ");
            return Err(NativePluginError::InvalidContract(details));
        }
        if metadata.manifest.runtime != Runtime::Native {
            return Err(NativePluginError::NotNative);
        }
        let Some(bin_text) = metadata.manifest.bins.get(host_arch) else {
            return Err(NativePluginError::MissingBinary(host_arch.to_string()));
        };
        let Some(relative) = safe_relative_path(bin_text) else {
            return Err(NativePluginError::InvalidBinaryPath(bin_text.clone()));
        };
        let binary = package_dir.as_ref().join(relative);
        let is_regular_file = fs::symlink_metadata(&binary)
            .map(|meta| meta.file_type().is_file())
            .unwrap_or(false);
        if !is_regular_file {
            return Err(NativePluginError::BinaryNotFound {
                path: binary.display().to_string(),
            });
        }
        Ok(Self {
            metadata: metadata.clone(),
            binary,
            config,
        })
    }

    pub fn binary(&self) -> &Path {
        &self.binary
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
        let request = serde_json::to_vec(&json!({
            (FIELD_TOOL): tool,
            (FIELD_ARGUMENTS): arguments,
        }))
        .map_err(|error| failed_error(format!("request encode: {error}")))?;

        let mut child = Command::new(&self.binary)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| failed_error(format!("spawn `{}`: {error}", self.binary.display())))?;

        if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(&request)
                .map_err(|error| failed_error(format!("write request: {error}")))?;
        }

        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| failed_error("native plugin stdout unavailable"))?;
        let stderr = child
            .stderr
            .take()
            .ok_or_else(|| failed_error("native plugin stderr unavailable"))?;
        let stdout_reader = thread::spawn(move || {
            let mut reader = stdout;
            let mut buf = Vec::new();
            let _ = reader.read_to_end(&mut buf);
            buf
        });
        let stderr_reader = thread::spawn(move || {
            let mut reader = stderr;
            let mut buf = Vec::new();
            let _ = reader.read_to_end(&mut buf);
            buf
        });

        let start = Instant::now();
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) => {
                    if start.elapsed() > self.config.timeout {
                        let _ = child.kill();
                        let _ = child.wait();
                        let _ = stdout_reader.join();
                        let _ = stderr_reader.join();
                        return Err(failed_error(format!(
                            "native plugin timed out after {} ms",
                            self.config.timeout.as_millis()
                        )));
                    }
                    thread::sleep(Duration::from_millis(5));
                }
                Err(error) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(failed_error(format!("wait for native plugin: {error}")));
                }
            }
        };

        let stdout = stdout_reader.join().unwrap_or_default();
        let stderr = stderr_reader.join().unwrap_or_default();
        if stdout.len() > self.config.max_response_bytes {
            return Err(failed_error(format!(
                "native plugin response is {} bytes, exceeding limit {}",
                stdout.len(),
                self.config.max_response_bytes
            )));
        }
        if !status.success() {
            let stderr_text = String::from_utf8_lossy(&stderr);
            return Err(failed_error(format!(
                "native plugin exited with {status}: {}",
                truncate(stderr_text.trim(), 500)
            )));
        }
        let result: ToolResult = serde_json::from_slice(&stdout)
            .map_err(|error| failed_error(format!("invalid ToolResult JSON: {error}")))?;
        validate_tool_result(&result).map_err(failed_error)?;
        Ok(result)
    }
}

impl Plugin for NativePlugin {
    fn metadata(&self) -> PackageMetadata {
        self.metadata.clone()
    }

    fn call(&mut self, tool: &str, arguments: Value) -> ToolResult {
        match self.call_impl(tool, arguments) {
            Ok(result) => result,
            Err(error) => ToolResult::failure(error),
        }
    }
}

fn failed_error(message: impl Into<String>) -> ToolError {
    ToolError::new(ErrorCode::Failed, message)
        .with_hint("tell the user the native plugin failed; do not retry the same call unless the message says so.")
        .retryable(false)
}

fn validate_tool_result(result: &ToolResult) -> Result<(), String> {
    match (result.ok, result.data.is_some(), result.error.is_some()) {
        (true, _, true) => Err("ToolResult with ok=true must not include error".to_string()),
        (false, _, false) => Err("ToolResult with ok=false must include error".to_string()),
        _ => Ok(()),
    }
}

fn truncate(text: &str, max_chars: usize) -> String {
    let mut chars = text.chars();
    let truncated = chars.by_ref().take(max_chars).collect::<String>();
    if chars.next().is_some() {
        format!("{truncated}…")
    } else {
        truncated
    }
}
