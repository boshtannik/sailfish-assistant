# Roadmap

Status: 2026-12-29. Legend: `[x]` done, `[~]` in progress / partial, `[ ]` planned.

**Current position:** Stage 2 nearly complete — WASM + native fallback plugins, host capability bridge, shared state, SDK, compiled example packages, package inspection/badge/hash, persistent install registry/grants and CLI package management work. Remaining non-GUI work: derive/proc-macro SDK, multi-version contract registry/snapshot, real local model benchmarking / embedded backend, Sailfish timed backend + packaging. The local LLM is currently reached through a **local OpenAI-compatible HTTP server**, not an embedded inference library.

## Stage 0 — Foundation and contracts

- [x] Fresh design, decisions log, architecture, glossary
- [x] MCP contract v0.1 draft (`docs/MCP_CONTRACT.md`)
- [x] Strict `mcp-lint` validation, generated docs, badge output (`check`, `docs`, `badge`, `--format json`)
- [x] Multi-version contract policy recorded (D-017; only 0.1 exists now)
- [x] Package layout `mcp.toml` + generated metadata (`metadata.json`) loading in `mcp-lint` (manifest equality + artifact checks)
- [x] Freeze contract v0.1 snapshot under `docs/contracts/0.1.md`
- [x] Host/CLI package-dir loading and install-time badge in the running assistant

## Stage 1 — PC text prototype  ← mostly done

- [x] Cargo workspace: contract, core, plugins, LLM adapter, `mcp-lint`, CLI
- [x] Text-only core, transcript + audit log, bounded tool loop
- [x] Risk-based confirmations and host-side permission checks
- [x] Built-in `timers` plugin (in-memory PC backend)
- [x] Built-in `notes` plugin (plain `.txt`, list/search/get/create/append, path confinement, atomic write)
- [x] Dev text model + scripted end-to-end demo
- [x] Local OpenAI-compatible HTTP LLM adapter (loopback-only, function tools, tool-result transcript mapping)
- [ ] Benchmark/tune a real local model server with timers + notes
- [x] Persist transcript/audit to disk (`transcript.json`/`audit.json`, CLI `--state-dir`)
- [x] Explicit prompt-injection regression test (tool output cannot bypass policy)
- [x] CLI/package install flow validating a downloaded package, showing badge/hash, prompting permissions and registering the WASM plugin

## Stage 2 — WASM plugin runtime and tooling  ← in progress

- [x] `wasmi` runtime prototype (`crates/assistant-wasm`): load module, call tool, parse `ToolResult`, fuel metering, trap isolation
- [x] WASM ABI v0 prototype (`docs/WASM_ABI.md`): exported `memory`, `alloc`, `dealloc`, `call_tool`
- [x] Host capability imports/bridge for WASM plugins (`sailfish.capability`), shared `assistant-capabilities` backends for timers/notes, effective-grant permission checks
- [x] WASM SDK helper crate: `export_plugin!` macro, host capability helper, contract re-exports (`assistant-wasm-sdk`)
- [x] Real compiled Rust→WASM example plugin package (`examples/wasm-example-plugin`, 353 KB wasm + metadata + `mcp.toml`)
- [x] `mcp-lint check/docs/badge` supports package directories (`mcp.toml` + `metadata.json` + artifact; mismatch/missing artifact rejected)
- [x] Host/CLI package install flow: load package dir, validate with same checks, show badge/hash, grant permissions, register plugin
- [x] Share capability state between built-in plugins and WASM host bridge (`Arc<Mutex<TimerStore/NotesStore>>`)
- [x] Persistent install registry / saved grants on disk (`packages.json`, `--list-packages`, `--uninstall-package`)
- [x] Native fallback loader (per-architecture binaries, JSON stdio protocol, timeout/limits) + example native package
- [x] Proc-macro/derive SDK (`#[assistant_plugin]` + `#[tool]`) and example plugin rewritten to use it
- [x] Multi-version contract/validator registry (`ContractRegistry`, default 0.1; test registry with 0.2 coexisting)

## Stage 3 — On-device / embedded LLM backend  ← planned

Current state: models run in an **external local server** (llama.cpp server / Ollama-compatible) reached over loopback HTTP. The Rust code only implements the adapter/client.

- [ ] Decide inference backend for PC + Sailfish aarch64:
  - `llama-cpp-2` (Rust bindings to llama.cpp; broad GGUF support, native build)
  - pure-Rust `candle` backend (model-specific code; previously ran on Xperia 10 IV in an old project)
  - external local server process (current adapter; simplest, already works)
- [ ] Implement embedded `Model` adapter or sidecar runner behind the existing `Model` trait
- [ ] Benchmark on PC and Xperia 10 IV (latency, RAM, tokens/s, tool-call reliability)
- [ ] Model selection + prompt/tool-format tuning for small non-thinking instruct models

## Stage 4 — Sailfish OS integration  ← planned

- [ ] Sailfish UI (QML/Silica or chosen frontend) + permission/confirmation sheet
- [ ] Sailfish `timed` D-Bus backend for timers
- [ ] Notes directory mapping/configuration on Sailfish
- [ ] On-device local LLM runtime integration / packaging
- [ ] RPM packaging and `mbuild` integration
- [ ] Voice later: local STT (whisper.cpp etc.) and TTS (piper etc.)

## Stage 5 — Community ecosystem  ← planned

- [ ] Plugin distribution (OpenRepos etc.), template repo, author docs, conformance CLI
- [ ] More capabilities: alarms, calendar, email, system notifications, etc.
- [ ] Community plugin catalogue and compatibility matrix
- [ ] Multi-version contract migration examples and deprecation tooling
