# WASM Plugin ABI v0 (prototype)

Status: prototype for Stage 2, implemented in `crates/assistant-wasm` using `wasmi`.

This is the low-level module ABI for WASM plugins. Tool metadata (names, schemas, descriptions, permissions) is still build-generated `PackageMetadata` validated by `mcp-lint`; the `.wasm` module only executes tool calls.

## Required exports

The module must export linear memory as `memory` and three functions:

```text
alloc(len: i32) -> i32
dealloc(ptr: i32, len: i32) -> ()
call_tool(req_ptr: i32, req_len: i32) -> i64
```

No host imports are allowed in ABI v0. Host capability imports (timers, notes, etc.) will be added in the next ABI revision; v0 is currently sufficient to prove sandboxed loading, dispatch, result validation, and fuel metering.

## Call protocol

1. Host serializes:

```json
{"tool":"notes_get","arguments":{"id":"Shopping"}}
```

as UTF-8 JSON bytes.
2. Host sets a fresh per-call fuel budget (default 1,000,000; configurable).
3. Host calls `alloc(req_len)` and writes the request bytes to memory at the returned pointer.
4. Host calls `call_tool(req_ptr, req_len)`.
5. The plugin returns a packed `i64`:

```text
result_ptr = (packed >> 32) & 0xffffffff
result_len = packed & 0xffffffff
```

6. Host reads `result_len` bytes at `result_ptr`, parses them as a `ToolResult` JSON envelope, and checks envelope consistency (`ok=true` must not carry `error`; `ok=false` must carry `error`).
7. Host calls `dealloc(result_ptr, result_len)` and `dealloc(req_ptr, req_len)` (best effort).

`call_tool` returns a `ToolResult` envelope, e.g.:

```json
{"ok":true,"data":{"note":{"id":"Shopping","body":"milk"}}}
```

```json
{"ok":false,"error":{"code":"not_found","message":"note not found","retryable":false}}
```

## Limits and failure behavior

- Requests larger than 1 MiB are rejected before entering WASM.
- Responses larger than 4 MiB are rejected.
- Returned pointer/length ranges are bounds-checked against linear memory.
- Fuel is reset per tool call; an infinite loop or a trap returns a structured `failed` `ToolResult` and leaves the plugin callable for later calls.
- Invalid/non-UTF-8 JSON or a malformed envelope becomes a structured `failed` error.
- Module instantiation rejects missing exports and (for now) any imports.

## Host-side metadata checks

`WasmPlugin` validates the package metadata with the same contract validator as `mcp-lint` before loading, and requires `runtime = "wasm"`. A package directory must contain `manifest.entry` (e.g. `notes.wasm`) inside the package directory; absolute paths and `..` components are rejected.

## Not yet implemented

- Host capability imports (calling back into the assistant for timers/notes/etc.)
- WASI
- Plugin SDK/export macros
- Native fallback loader
- Real compiled community plugin package (`mcp.toml` + metadata + wasm)
