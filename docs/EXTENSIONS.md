# Extensions (English PoC, release 64+)

The Sailfish Assistant PoC no longer uses an LLM or MCP tool-calling prompt in the app. One shared Rust rule parser lives in the app; extensions supply declarative English rules and optionally a sandboxed WASM action binary.

## Package layout

Extensions are directories under `~/.local/share/sailfish-assistant/extensions/<id>/` (built-in `core-en` is compiled into the app):

```text
extensions/hello-example/
  extension.toml       # id, name, version, description, runtime, optional entry + actions
  commands.en.toml     # English parsing rules (optional)
  extension.wasm       # optional WASM action binary
```

Example `extension.toml`:

```toml
id = "hello-example"
name = "Hello Example"
version = "0.1.0"
description = "Example extension with rules and a WASM action."
runtime = "wasm"
entry = "extension.wasm"
actions = ["hello_greet"]
permissions = []
```

Example `commands.en.toml`:

```toml
locale = "en"

[[commands]]
name = "hello"
action = "hello_greet"
patterns = [
  "(say hello|hello) [to {name:rest}]",
  "greet {name:rest}",
]
arguments = { name = "{name|world}" }
reply = "{result.message}"
```

Pattern syntax (shared parser):

- literal words, case-insensitive
- alternatives: `(write|create|make)`
- optional words/phrases: `[a|the]`, `[to {title:rest}]`
- slots: `{name}` (one word), `{name:rest}` (remaining words), `{name:duration}` (`5 seconds`, `half an hour` → `{seconds: N}`), `{name:number}` (`10` or `ten`)
- argument bindings map slots to action arguments: `"{duration.seconds}"`, `"{title|Timer}"` (fallback after `|`)
- reply template can use `{result....}` fields from action data; otherwise a built-in formatter is used for built-in actions

Built-in actions available to any rule pack:

`timers_create`, `timers_list`, `timers_get`, `timers_cancel`, `notes_create`, `notes_list`, `notes_search`, `notes_get`, `notes_append`, `notes_read_latest`, `system_time`, `system_date`, `system_reply`.

## WASM action ABI

A WASM extension exports:

- `memory`
- `alloc(len: i32) -> i32`
- `dealloc(ptr: i32, len: i32)`
- `invoke(req_ptr: i32, req_len: i32) -> i64`

Request JSON:

```json
{"action":"hello_greet","arguments":{"name":"Alice"}}
```

Response JSON is a `ToolResult`-shaped envelope:

```json
{"ok":true,"data":{"message":"Hello, Alice!"}}
```

or `{"ok":false,"error":{"code":"failed","message":"..."}}`. The host enforces a Wasm fuel budget (`10,000,000`), 1 MiB request limit, 4 MiB response limit, bounds checks and envelope validation. Host capability imports/permissions are not yet exposed to extension WASMs in this PoC.

## Build/install the example

```bash
./examples/wasm-extension-example/build_package.sh
mkdir -p ~/.local/share/sailfish-assistant/extensions/hello-example
cp examples/wasm-extension-example/package/* ~/.local/share/sailfish-assistant/extensions/hello-example/
# restart the assistant app; Extensions page lists core-en and hello-example
```

Try: `say hello to Alice` → action `hello_greet` in the example WASM → `Hello, Alice!`.
