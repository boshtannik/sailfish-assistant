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

Modules that only do local computation may have no imports. To access OS capabilities (timers, notes, etc.) a module can import the host capability function described below.

## Call protocol

1. Host serializes:

```json
{"tool":"notes_get","arguments":{"id":"1"}}
```

as UTF-8 JSON bytes.
2. Host sets a fresh per-call fuel budget (default 10,000,000; configurable — enough for generated help/docs inside a plugin while still trapping runaway loops).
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
{"ok":true,"data":{"note":{"id":"1","body":"milk"}}}
```

```json
{"ok":false,"error":{"code":"not_found","message":"note not found","retryable":false}}
```

## Host capability import

Modules may import one host function:

```wat
(import "sailfish" "capability"
  (func $cap (param req_ptr i32) (param req_len i32)
             (param out_ptr i32) (param out_cap i32) (result i32)))
```

The plugin writes a JSON request at `req_ptr`/`req_len`:

```json
{"capability":"notes.get","arguments":{"id":"1"}}
```

The host writes a `ToolResult` JSON envelope to `out_ptr`/`out_cap` and returns the number of bytes written, or a negative host-level error:

- `-1` — invalid pointer, out-of-bounds memory, or broken host-side encoding
- `-2` — output buffer too small (`out_cap < response length`; write capabilities require at least 65,536 bytes before any side effect is attempted)

Capability names and required permissions:

| Capability | Required permission |
|---|---|
| `timers.create`, `timers.cancel` | `timers.write` |
| `timers.list`, `timers.get` | `timers.read` |
| `alarms.wake`, `alarms.cancel` | `alarms.write` |
| `alarms.list`, `alarms.get` | `alarms.read` |
| `notes.create`, `notes.append` | `notes.write` |
| `notes.list`, `notes.search`, `notes.get` | `notes.read` |

The host checks permissions against the **effective granted** permission set of the registered plugin (not just what the plugin's manifest declares). If a grant is missing, the host still writes a normal `ToolResult` failure (`permission_denied`) into the output buffer. Unknown capabilities return a `not_found` envelope. Read capabilities may return large JSON (e.g. a 1 MiB note body); plugins should allocate an output buffer large enough (up to the host's 4 MiB response limit).

## Limits and failure behavior

- Requests larger than 1 MiB are rejected before entering WASM.
- Responses larger than 4 MiB are rejected.
- Returned pointer/length ranges are bounds-checked against linear memory.
- Fuel is reset per tool call; an infinite loop or a trap returns a structured `failed` `ToolResult` and leaves the plugin callable for later calls.
- Invalid/non-UTF-8 JSON or a malformed envelope becomes a structured `failed` error.
- Module instantiation rejects missing exports and (for now) any imports.

## Host-side metadata checks

`WasmPlugin` validates the package metadata with the same contract validator as `mcp-lint` before loading, and requires `runtime = "wasm"`. A package directory must contain `manifest.entry` (e.g. `notes.wasm`) inside the package directory; absolute paths and `..` components are rejected.

## SDK and compiled example

`crates/assistant-wasm-sdk` provides:

- `#[assistant_plugin(...)]` proc-macro attribute for an inline module of `#[tool(...)]` handlers (`crates/assistant-wasm-sdk-macros`):
  - generates `metadata()` with strict JSON Schemas, permissions, risk annotations and auto-generated `<id>_help`
  - generates the tool dispatcher and WASM ABI exports
  - handler signature: `fn handler(args: MyArgs) -> ToolResult` where `MyArgs: DeserializeOwned + JsonSchema`
  - tool attributes: `name`, `description` (or doc comment), `risk`, `permissions`, `read_only`, `destructive`, `idempotent`, `open_world`
- lower-level `export_plugin!(handler)` macro generating `alloc` / `dealloc` / `call_tool` exports
- `host::call(capability, arguments)` / `host::call_with_capacity(...)` for the `sailfish.capability` import
- re-exports of contract helpers/types (`help_response`, `parse_tool_args`, `HelpArgs`, `strict_schema`, `ToolResult`, `ToolError`, etc.); generated help includes arguments/examples/error guidance, and argument errors include field + hint

`examples/wasm-example-plugin` is a real Rust-compiled WASM package (`example` plugin) written with the proc macro: `example_get` (`notes.get`), `example_append` (`notes.append`) and auto-generated `example_help`. It builds to `package/example_plugin.wasm` + `package/metadata.json` + `mcp.toml`; `mcp-lint check <package-dir>` validates manifest/metadata match and artifact presence.

## Not yet implemented

- WASI
- Native fallback loader
- Multiple/async capability calls or streaming; v0 capability calls are synchronous request/response
- General proc-macro derive SDK (current SDK is an export/capability helper + manual metadata function)
