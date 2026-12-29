# Native Fallback Plugin Protocol

Status: prototype, implemented in `crates/assistant-native`.

Native fallback plugins are per-architecture executable files declared in `mcp.toml`:

```toml
runtime = "native"
architectures = ["x86_64", "aarch64"]
bins = { x86_64 = "bin/x86_64/plugin", aarch64 = "bin/aarch64/plugin" }
```

The host selects `bins[host_arch]`, verifies it is a regular file inside the package directory, and refuses packages without a binary for the current architecture.

## One process per tool call

The host spawns the executable with stdin/stdout/stderr piped.

- **stdin:** one JSON object, then EOF:

```json
{"tool":"notes_get","arguments":{"id":"Shopping"}}
```

- **stdout:** one `ToolResult` JSON envelope, e.g.:

```json
{"ok":true,"data":{"message":"hello"}}
```

or

```json
{"ok":false,"error":{"code":"not_found","message":"not found","retryable":false}}
```

- **exit code:** `0` means stdout is authoritative. Non-zero exit is a host-level failure; stderr is included (truncated) in the failure message.
- **stderr:** diagnostic logs, not protocol data.

Host limits:

- timeout: 10 seconds by default (configurable; process is killed on timeout)
- max response: 4 MiB
- response must be a valid `ToolResult` envelope (`ok=true` must not have `error`; `ok=false` must have `error`)
- unknown tool names are rejected before spawning the executable

## Security

Native plugins are **not sandboxed by the host**; they can access the OS and network directly. They are a fallback for capabilities the WASM host-capability bridge cannot cover. Tool-level permission checks and risk confirmation in the core still apply before a native executable is spawned, but native code must be trusted by the user (the install UI should label this clearly).

## Example

`examples/native-example-plugin` builds a small `x86_64` package with `native_example_help` and `native_example_get`. It is intended only as a protocol demonstration on PC, not as a cross-platform plugin.
