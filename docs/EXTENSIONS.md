# Extensions (English PoC, release 64+)

The Sailfish Assistant PoC no longer uses an LLM or MCP tool-calling prompt in the app. One shared Rust rule parser lives in the app; extensions supply declarative English rules and optionally a sandboxed WASM action binary.

## Package layout

All extensions use the same format and live as directories under `~/.local/share/sailfish-assistant/extensions/<id>/`. On first launch the app seeds three separate normal rules-only packages there — `timers`, `notes`, and `time` — (marker `.builtin-extensions.seeded` prevents re-seeding after user deletion; release-65/66 monolithic `core-en` is migrated away), so built-in and downloaded extensions appear and behave identically:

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

## Install and delete from the app

Open **Extensions** (pull-down menu on chat):

- Each loaded extension shows name/id/version, description, runtime, actions, command rules, and a **Delete extension** button (built-in `core-en` can be deleted too; the marker keeps it deleted). Deleting removes its directory and reloads all rules.
- Pull down → **Install extension…** accepts:
  - `/path/to/extension.zip` or `/path/to/extension.tar.gz` downloaded on the phone
  - an extracted package directory path
  - an `https://…` URL downloaded with `curl` (archive must be `.zip` or `.tar.gz`)
- The archive must contain `extension.toml` at its root or inside one top-level directory. Packages with duplicate ids/actions or invalid rules are rejected before install; errors appear on the Extensions page.
- Installed extensions load immediately on success and appear in the same list; rules participate in parsing immediately.

## Build/install the example

```bash
./examples/wasm-extension-example/build_package.sh
# produces examples/wasm-extension-example/hello-example.zip
# copy the zip to the phone and use Extensions → Install extension… with its path/URL,
# or manually extract package/* into ~/.local/share/sailfish-assistant/extensions/hello-example/
```

Try: `say hello to Alice` → action `hello_greet` in the example WASM → `Hello, Alice!`.
