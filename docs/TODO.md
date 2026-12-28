# TODO

## Documentation / contract

- [ ] Choose final project name / app id (current working name: Sailfish Assistant; directory `sailfish-assistant`)
- [ ] Finalize `MCP_CONTRACT.md` v0.1 and freeze it as `docs/contracts/0.1.md`:
  - [ ] manifest JSON/TOML schema and validation rules
  - [ ] exact risk-class encoding and required tool annotations
  - [ ] host capability registry for v0.1 (`timers.*`, `notes.*`)
  - [ ] permission naming and grant flow
  - [ ] help tool schema and generated doc format
  - [ ] build-emitted tool metadata format for static validation
  - [ ] multi-version support matrix and deprecation policy
- [ ] Define `mcp-lint` rules and CLI (`check`, `docs`, later `new`/`test`)
- [ ] Design install-time conformance badge UI/state model:
  - [ ] pass/fail/warnings, contract version, runtime, architecture compatibility shown separately
  - [ ] result tied to package hash; host-local validation before enable
  - [ ] `mcp-lint --format json` result schema
- [ ] Write ADR for WASM host ABI and runtime choice (`wasmi` vs `wasmtime`)

## Stage 1 — PC text prototype

- [ ] Choose local LLM model/runtime for PC tests (non-thinking instruct with tool calling)
- [ ] Set up Cargo workspace:
  - [ ] core (conversation loop, tool registry, policy, confirmations)
  - [ ] model adapter (replaceable, plus deterministic fake model for tests)
  - [ ] plugin host / runtime abstraction
  - [ ] CLI frontend
- [ ] Implement `timers` MCP plugin:
  - [ ] manifest + contract metadata
  - [ ] tools: `timers_help`, `timers_create`, `timers_list`, `timers_get`, `timers_cancel`
  - [ ] PC timer backend (fake/test)
  - [ ] Sailfish timed backend later
- [ ] Implement `notes` MCP plugin over plain `.txt` files:
  - [ ] configured notes root, safe paths, atomic writes
  - [ ] tools: `notes_help`, `notes_list`, `notes_search`, `notes_get`, `notes_create`, `notes_append`
  - [ ] size limits and truncation
- [ ] Tool-call loop tests:
  - [ ] valid calls
  - [ ] malformed arguments → structured error → limited retry
  - [ ] confirmation required / denied / ambiguous
  - [ ] destructive action blocked without host confirmation
  - [ ] prompt-injection content in tool output cannot bypass policy/confirmation
- [ ] End-to-end demo on PC: “set a timer for 5 minutes” and “save a note …”

## Stage 2 — Plugin tooling

- [ ] Rust MCP plugin SDK: typed tool definitions, generated schema + docs + `<resource>_help`
- [ ] `mcp-lint check` and `mcp-lint docs`
- [ ] WASM plugin loader + host capability bridge prototype
- [ ] Native fallback manifest/runtime support
- [ ] Example community plugin template

## Stage 3 — Sailfish OS

- [ ] Sailfish frontend (QML/Silica or chosen UI)
- [ ] Sailfish timed backend for timers
- [ ] RPM packaging / `mbuild` script
- [ ] Test on Xperia 10 IV (aarch64) and PC
- [ ] Permissions/confirmation UI and settings
- [ ] Voice later: local STT (whisper.cpp or similar) + TTS (piper or similar)
- [ ] More MCP plugins: alarms, calendar, email, system notifications, etc.

## Open questions

- [ ] final app/project name and package id (remember Sailfish `APPLICATION` identifiers must avoid hyphens)
- [ ] default notes directory on Sailfish and how it maps to the Notes app's `.txt` files
- [ ] local LLM runtime/model choice and speed on Xperia 10 IV
- [ ] exact permission sheet UX and how capability grants are stored/revoked
- [ ] whether/when to support non-Rust plugin authoring via WASM languages
