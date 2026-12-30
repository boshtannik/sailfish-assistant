# Roadmap

Status: 2026-12-29. Legend: `[x]` done, `[~]` in progress / partial, `[ ]` planned.

**Current position:** Stages 0–2 complete; Stage 3 PC embedded prototype done (`llama-cpp-2`, feature-gated); Stage 4 Sailfish integration done: timed backend, Jolla Notes backend, WASM install, Sailfish Silica GUI with chat/settings/about and launcher icon, and RPM with GUI + CLI (tested on Xperia 10 IV). Remaining app work: packing/benchmarking larger downloadable models, real-model tuning (including on-device latency/tool-call reliability), language/voice picker polish. Extra MCP plugins (calendar, alarms, notifications, email, etc.) are explicitly out of scope until the assistant app itself is ready. Release 64 PoC uses a shared Rust rule engine + declarative English templates; since release 97 every extension (bundled and community) is a unified Rust-authored WASM package with embedded template (`rules_json`) and permission-gated host capabilities (D-046, D-073). No LLM/MCP is linked into the GUI app. Extensions page lists loaded packages/commands/actions; `docs/EXTENSIONS.md` documents the format. Legacy LLM/MCP crates remain for optional/CLI/future experiments only. English-only PoC; grammar-library evaluation (Hassil/Duckling/larger engines) remains optional future work. Local models run on-device in the GUI via pure-Rust **candle** (downloaded Qwen2.5 GGUF) or via a **local OpenAI-compatible HTTP server** in the CLI; optional embedded llama.cpp remains for PC.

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
- [x] Built-in `notes` plugin backed by the Sailfish Jolla Notes SQLite database (`notes` table; list/search/get/create/append with `pagenr`/`color` preservation)
- [x] Scripted test/demo fixture only (`assistant-cli --demo`); GUI/tool commands use explicit deterministic fast path (D-044)
- [x] Local OpenAI-compatible HTTP LLM adapter (loopback-only, function tools, tool-result transcript mapping)
- [~] Benchmark/tune real local models: PC embedded Qwen2.5-0.5B debug run works (tool call → timer; ~25 s/turn incl. load); tuning/larger model + HTTP server benchmark still open
- [x] Persist transcript/audit to disk (`transcript.json`/`audit.json`, CLI `--state-dir`)
- [x] Explicit prompt-injection regression test (tool output cannot bypass policy)
- [x] CLI/package install flow validating a downloaded package, showing badge/hash, prompting permissions and registering the WASM plugin

## Stage 2 — WASM plugin runtime and tooling  ← done

- [x] `wasmi` runtime prototype (`crates/assistant-wasm`): load module, call tool, parse `ToolResult`, fuel metering, trap isolation
- [x] WASM ABI v0 prototype (`docs/WASM_ABI.md`): exported `memory`, `alloc`, `dealloc`, `call_tool`
- [x] Host capability imports/bridge for WASM plugins (`sailfish.capability`), shared `assistant-capabilities` backends for timers/notes, effective-grant permission checks
- [x] WASM SDK helper crate: `export_plugin!` macro, host capability helper, contract re-exports (`assistant-wasm-sdk`)
- [x] Real compiled Rust→WASM example plugin package (`examples/wasm-example-plugin`, 468 KB wasm + metadata + `mcp.toml`)
- [x] `mcp-lint check/docs/badge` supports package directories (`mcp.toml` + `metadata.json` + artifact; mismatch/missing artifact rejected)
- [x] Host/CLI package install flow: load package dir, validate with same checks, show badge/hash, grant permissions, register plugin
- [x] Share capability state between built-in plugins and WASM host bridge (`Arc<Mutex<TimerStore/NotesStore>>`)
- [x] Persistent install registry / saved grants on disk (`packages.json`, `--list-packages`, `--uninstall-package`)
- [x] Native fallback loader (per-architecture binaries, JSON stdio protocol, timeout/limits) + example native package
- [x] Proc-macro/derive SDK (`#[assistant_plugin]` + `#[tool]`) and example plugin rewritten to use it
- [x] Multi-version contract/validator registry (`ContractRegistry`, default 0.1; test registry with 0.2 coexisting)

## Stage 3 — On-device / embedded LLM backend  ← in progress

Current state: local models run via an **external local OpenAI-compatible server** over loopback HTTP (CLI), via the optional **embedded `llama-cpp-2` backend** (`--features embedded-llama`, PC-verified), or on-device in the GUI via **candle** (`qwen2.5-0.5b-instruct` downloaded/shared). The LLM model-facing tool interface is in place (D-043) and documented in `docs/LLM_PROMPT.md`; the explicit deterministic command fast path handles common commands without the model (D-044). Reliable free-form tool-calling/latency on the Xperia 10 IV still needs benchmarking/tuning (Qwen2.5 0.5B candle turn measured ~80 s with the ~755-token compacted prompt, and 220 s in one phone log); embedded Sailfish aarch64 packaging is still open.

- [x] Decide inference backend: external local HTTP server (default) + optional `llama-cpp-2` embedded backend (`embedded-llama` feature); candle kept as future pure-Rust option
- [x] Implement embedded `Model` adapter behind the existing `Model` trait (`EmbeddedLlamaModel`, JSON action protocol, chat template fallback)
- [~] Benchmark on PC and Xperia 10 IV: PC debug prototype measured; embedded on-device/aarch64 packaging + systematic benchmark still open
- [ ] Model selection + prompt/tool-format tuning for small non-thinking instruct models (0.5B works for simple timer create; follow-up turns need tuning/larger model)

## Stage 4 — Sailfish OS integration  ← app + GUI done; remaining app tasks open

- [x] Sailfish `timed` backend for timers (`timedclient-qt5`, live-tested on Xperia 10 IV)
- [x] Jolla Notes SQLite backend (`--notes-db`; default path on Sailfish; tested against Jolla Notes database)
- [x] Headless + GUI RPM packaging and `mbuild.sh` (`sailfish-assistant-0.1.0-96.aarch64.rpm`, installed on Xperia 10 IV; Sailfish defaults auto-detected)
- [ ] On-device embedded LLM runtime packaging (PC feature works; aarch64 cross-build/packaging open; HTTP adapter works on Sailfish)
- [x] Sailfish Silica GUI (`harbour-sailfish-assistant`): chat UI, explicit deterministic command fast path (D-044) + LLM free-form tool loop with on-device candle model, Models & voice, About/Cover, launcher icon + desktop entry (installed and visually verified on Xperia 10 IV via generic booster)
- [ ] Sailfish permission/confirmation UI for dangerous tools (current built-in tools need no per-call sheet)
- [x] Voice: local STT (`whisper-cli`) and TTS (`piper`) with downloadable models, hold-to-talk and spoken replies

## Stage 5 — Community ecosystem  ← core tooling done, distribution/future features open

- [x] Plugin authoring guide (`docs/PLUGIN_AUTHORING.md`), reference example packages, conformance CLI (`mcp-lint`)
- [x] WASM SDK + proc macros + compiled Rust example package; native fallback example package
- [ ] Plugin distribution (OpenRepos etc.), package store/catalogue and compatibility matrix
- [ ] Multi-version contract migration examples and deprecation tooling (beyond contract 0.1)
