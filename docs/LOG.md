# Log

## 2026-12-29 — Project initialized

- Created working directory `/home/jack/w/sailfish-assistant` (working name; rename later if needed).
- Started fresh design for a fully local Sailfish OS assistant, separate from archived `glas` design.
- Agreed scope and architecture direction in discussion:
  - fully local by default; text-only core first on PC
  - MVP capabilities: `timers` + `notes` (plain `.txt` notes; not system notifications)
  - community MCP plugins in statically typed Rust, primarily WASM, architecture-independent; native binaries as fallback
  - manifest declares runtime/architecture/permissions; host checks compatibility
  - strict shared MCP contract (`<resource>_<verb>`, standard args, envelopes, error codes, risk annotations) with extensible edges
  - MCP validates calls; host enforces permissions/policy
  - risk-based confirmations, not blanket per-MCP questioning; grants/revokes/plugin install UI-only; voice allowed only for low/medium-risk confirmations
  - `mcp-lint` as strict contract validator/generator, analogous to the `.qui` compiler
  - docs/help generated from Rust doc comments + schemas + examples; `<resource>_help` meta-tool (e.g. `email_help`)
- Created initial docs:
  - `README.md`
  - `docs/ARCHITECTURE.md`
  - `docs/MCP_CONTRACT.md`
  - `docs/DECISIONS.md`
  - `docs/LOG.md`
  - `docs/TODO.md`
- No code written yet; no git repository initialized/committed yet.

## 2026-12-29 — Fresh-eyes documentation review

Reviewed the docs as a new project member and adjusted:

- Added `docs/GLOSSARY.md` and a “How to read the docs” hierarchy to `README.md` (decisions vs normative contract vs architecture vs work queue/history).
- Clarified MCP role/transport: the core is the MCP host; WASM plugins use the SDK/host ABI with MCP-compatible tool metadata, while native fallback plugins may use standard stdio MCP transport.
- Added trust boundaries: LLM output, tool output, and plugins are untrusted; host capabilities independently validate arguments/boundaries; native fallback has weaker isolation.
- Recorded incremental contract versioning and multi-version host support (D-017, `MCP_CONTRACT.md` §8): plugins declare one exact version; the host keeps older validators/adapters concurrently; frozen specs live in `docs/contracts/<version>.md`.
- Clarified `mcp-lint`: validates build-emitted tool metadata statically, can run runtime conformance, and ships validators for every supported contract version.
- Promoted D-008 (tool naming/vocabulary) to Accepted for v0.1.
- Added D-018 (MCP transport boundary) and D-019 (defense in depth).
- Added D-020 and documented the install-time `mcp-lint` conformance badge: host validates downloaded/plugged-in packages locally and displays a package-derived badge (contract conformance only, not a security audit), separate from architecture compatibility and permission/risk UI.

## 2026-12-29 — Stage 1 Rust workspace and PC text prototype started

- Initialized Cargo workspace at the repo root with five crates:
  - `assistant-contract` — manifest/tool/result/error contract types, `schemars`-derived strict schemas, package validation, generated help/Markdown docs
  - `assistant-core` — `Model` trait + `ScriptedModel`, transcript + audit log, plugin registry, risk-based confirmation policy (no prompt for writes, confirmation for dangerous/destructive), bounded tool loop
  - `assistant-plugins` — `timers` (in-memory PC backend) and `notes` (plain `.txt` files; list/search/get/create/append; path confinement; atomic writes; no delete)
  - `mcp-lint` — `check`, `docs`, `badge` commands, `--contract`, `--format json`; validates generated metadata and checks strict schemas/names/annotations/permissions/help tool
  - `assistant-cli` — interactive text CLI + scripted demo using a deterministic dev model (no real LLM yet)
- Added `export_metadata` binary in `assistant-plugins` to emit generated package metadata JSON for `mcp-lint`.
- Verified: `cargo test --workspace` (26 tests passing across contract/core/plugins/mcp-lint/CLI), `cargo clippy --workspace --all-targets -- -D warnings`, and end-to-end demo (`assistant-cli --demo`) plus `mcp-lint check/docs/badge` on exported metadata.
- Built-in reference plugins run in-process for the prototype while declaring the target `wasm` runtime metadata; actual WASM packaging/runtime and real local LLM adapter are still TODO.
- Added `.gitignore` (`/target/`, `/notes-data/`).

## 2026-12-29 — Local OpenAI-compatible LLM adapter

- Added `crates/assistant-llm`:
  - `OpenAiLocalModel` implements `Model` against a local OpenAI-compatible `/v1/chat/completions` server with function/tool calling
  - loopback-only validation (`http://127.0.0.1`, `localhost`, `[::1]`) — non-local endpoints rejected by construction
  - transcript conversion: user/assistant messages, assistant tool_calls + `role: tool` results with matching ids, tool schemas passed as function definitions
  - parses tool calls and plain replies; malformed tool-argument JSON is forwarded as a string so plugin validation returns `invalid_argument` and the model can retry
  - configurable base URL, model, timeout, temperature, max tokens, system prompt
- Added `--llm-model` / `--llm-url` flags to `assistant-cli`; dev model remains the default for interactive/demo use.
- Added 4 local mock-server tests for request shape, tool-call parsing, tool-result transcript conversion, malformed arguments and loopback restriction.
- Verified with an end-to-end mock local server through the CLI (tool call → timer → final reply).
- `cargo test --workspace` now 30 tests passing; `cargo clippy --workspace --all-targets -- -D warnings` clean.

## 2026-12-29 — Roadmap + WASM runtime prototype (`assistant-wasm`)

- Added `docs/ROADMAP.md` with staged checklist and current position (end of Stage 1 + first slice of Stage 2).
- Added `crates/assistant-wasm` using `wasmi`:
  - loads package metadata (validated via contract) + `.wasm`/WAT module from bytes or package directory
  - ABI v0: exported `memory`, `alloc`, `dealloc`, `call_tool`; JSON request/response over linear memory
  - bounds checks, request/response size limits, `ToolResult` JSON + envelope validation
  - fuel metering per call (default 1,000,000); infinite loop/trap returns structured `failed` and plugin remains callable
  - missing exports/imports rejected at load; runtime must be `wasm`
- Added `docs/WASM_ABI.md` and D-023/D-024.
- 7 WASM tests passing, including integration through `Core` + `PluginRegistry`; full workspace tests: 37 passing.
- Not yet: WASM SDK/macros, package-dir loading in `mcp-lint`/host install flow, native fallback.

## 2026-12-29 — WASM host capability bridge (timers/notes)

- Added `crates/assistant-capabilities`: shared `TimerStore`, `NotesStore`, `HostCapabilities`, and argument types/schemas; dispatch for `timers.*` and `notes.*` capabilities with required-permission mapping.
- Refactored `assistant-plugins` (`TimersPlugin`, `NotesPlugin`) to call the shared capability stores; existing metadata/tool behavior and tests preserved.
- Extended `Plugin` trait with `set_granted_permissions` (default no-op); `PluginRegistry::register` now supplies effective grants to plugins that enforce host capabilities.
- Extended `assistant-wasm` with the `sailfish.capability` import (`req_ptr, req_len, out_ptr, out_cap -> bytes written`):
  - checks effective granted permission for the requested capability, returns structured `permission_denied`/`not_found` envelopes
  - dispatches to shared `HostCapabilities` (notes/timers)
  - validates memory bounds; write capabilities require >= 64 KiB output capacity before any side effect
  - keeps ABI v0 exports unchanged; modules without capability calls still work
- Added 3 WASM capability tests: note read through WASM/core integration, permission grant enforcement, unknown capability envelope.
- Full workspace: **40 tests passing**, clippy clean. Updated `docs/WASM_ABI.md`, roadmap, decisions (D-025), README, TODO.

## 2026-12-29 — WASM SDK, compiled example plugin, package directory validation

- Added `crates/assistant-wasm-sdk`:
  - `export_plugin!(handler)` macro generating `alloc` / `dealloc` / `call_tool`
  - `host::call` / `host::call_with_capacity` wrapping the `sailfish.capability` import
  - re-exports contract types/helpers
- Added `examples/wasm-example-plugin`: Rust `cdylib` compiled to `wasm32-unknown-unknown`, with `example_help` (generated docs), `example_get` (`notes.get`), `example_append` (`notes.append`); `build_package.sh` produces `package/mcp.toml`, `metadata.json`, `example_plugin.wasm` (~353 KB).
- `mcp-lint` now validates package directories: parses `mcp.toml`, checks manifest equality with `metadata.json`, verifies artifact/bins paths stay relative and exist. Single-file metadata validation still works.
- Tested compiled example package through `assistant-wasm` + `PluginRegistry` + `Core`: reads note, appends note, generates help docs, and denies calls without grant.
- Raised default WASM fuel per call from 1,000,000 to 10,000,000 (generated help/docs at runtime exceeded 1M; runaway-loop test still traps with low configured fuel).
- Full workspace: **44 tests passing** (1 doc test ignored), clippy clean. Updated docs/README/roadmap/decisions (D-026)/TODO.

## 2026-12-29 — Shared package inspection and CLI package install flow

- Moved package loading/inspection into `assistant-contract::package`:
  - loads package dirs (`mcp.toml` + `metadata.json` + artifact) or standalone metadata JSON
  - checks manifest equality, artifact safety/existence, contract validation
  - computes deterministic SHA-256 package hash
  - checks host architecture compatibility and formats host badge
  - `mcp-lint` now uses this shared code; `check --format json` includes hash/arch/badge
- Added `assistant-cli --install-package <dir>` (repeatable) + `--yes`:
  - prints badge, hash, diagnostics; refuses invalid or architecture-incompatible packages
  - prompts per requested permission without `--yes`, or grants all with `--yes`
  - loads `WasmPlugin` with shared `HostCapabilities` and registers it with the exact granted subset
  - native fallback packages are refused for now (clear message)
- Added CLI tests for automated grant and interactive per-permission prompt (deny read, grant write).
- Full workspace: **46 tests passing**, clippy clean, fmt clean. Updated docs/README/roadmap/decisions (D-027)/TODO.

## 2026-12-29 — Shared capability state, session persistence, prompt-injection test

- Refactored `HostCapabilities` to hold `Arc<Mutex<TimerStore>>` and `Arc<Mutex<NotesStore>>`; built-in `TimersPlugin::from_store` / `NotesPlugin::from_store` share the exact stores used by the WASM capability bridge. CLI now wires timers and notes stores into both built-ins and the host bridge.
- Added `Core::with_persistence(dir)` + `Core::persist()` (atomic JSON files `transcript.json` and `audit.json`), auto-persist on successful turns, reload history on startup; CLI flag `--state-dir`.
- Added prompt-injection regression test: malicious tool output followed by `demo_delete` proposal is still blocked by confirmation denial.
- Added shared-state test (built-in timer created then listed/cancelled via host capability dispatch).
- Updated docs/README/TODO/roadmap. Workspace tests now 49 passing (verified below).

## 2026-12-29 — Persistent package registry/grants + native fallback loader

- Added `InstallRegistry`/`InstalledPackage` in `assistant-contract::package`: JSON `packages.json` load/save (atomic), upsert/remove/get.
- Extended `assistant-cli`:
  - `--install-package` now supports both WASM and native packages; persists `InstalledPackage` records (canonical path, package hash, contract, runtime, granted permissions) when `--state-dir` is set
  - startup loads persisted packages, re-inspects, requires unchanged package hash, filters grants to manifest permissions, and registers them without prompting
  - new flags `--list-packages`, `--uninstall-package <ID>`; hash mismatch/invalid package skipped with warning
- Added `crates/assistant-native`: per-call process loader for per-arch binaries with JSON stdin / `ToolResult` stdout protocol, 10 s timeout, 4 MiB response cap, exit-status/stderr reporting, unknown-tool short-circuit; documented in `docs/NATIVE_PLUGIN_ABI.md`.
- Added `examples/native-example-plugin` (`x86_64` package) and native package check in `mcp-lint` tests / CLI install tests.
- Full workspace: **57 tests passing**, clippy clean, fmt clean. Updated docs/README/decisions (D-029/D-030)/TODO/roadmap.

## 2026-12-29 — Proc-macro plugin authoring SDK

- Added `crates/assistant-wasm-sdk-macros` (proc-macro crate) and re-exported `assistant_plugin` from `assistant-wasm-sdk`:
  - `#[assistant_plugin(id, name, version?, description?, license?, entry?, contract?, architectures?, permissions?)]` on an inline module
  - `#[tool(name?, description? (or doc comment), risk, permissions?, read_only?, destructive?, idempotent?, open_world?)]` on typed handler functions `fn(args: T) -> ToolResult`
  - generates `metadata()` with strict schemas + auto `<id>_help`, dispatcher, and WASM ABI exports via `export_plugin!`
  - strict attribute parsing; unit tests for parser and module generation
- Rewrote `examples/wasm-example-plugin` using the macro (no manual metadata/dispatch), rebuilt package (`example_plugin.wasm` ~367 KB) and validated with `mcp-lint`.
- `assistant-wasm-sdk` now re-exports `HelpArgs` and `help_response`; depends on schemars/serde for generated help schema/docs.
- Full workspace: **60 tests passing**, clippy clean, fmt clean. Updated docs (D-031/WASM_ABI/roadmap/TODO/LOG).

## 2026-12-29 — Multi-version contract registry + frozen v0.1 snapshot

- Added `ContractRegistry` / `ContractValidator` in `assistant-contract::validate`:
  - `default_contract_registry()` registers v0.1; `validate_package` dispatches through it
  - unknown package contract → `unsupported_contract`; unsupported `--contract` target → `unsupported_target_contract` plus validation mismatches
  - `inspect_package_with_registry` lets host/linter/tests pass explicit registries
  - test registers a fake 0.2 alongside 0.1 and verifies both validate independently / unknown 9.9 rejected
- Froze v0.1 spec at `docs/contracts/0.1.md` with implementation appendix (manifest fields, permissions/capabilities, tool metadata, error codes, ABI links); linked from `docs/MCP_CONTRACT.md`.
- Updated roadmap/TODO/decisions (D-032)/README references.

## 2026-12-29 — Sailfish timed backend, headless RPM, live phone test, embedded llama.cpp

- Refactored timers onto a `TimerBackend` trait (`MemoryTimerBackend`, new `TimedBackend` using `timedclient-qt5` via injectable `CommandRunner`); added `--timer-backend memory|timed` and `--timed-app-id`.
- Added Sailfish headless packaging: `rpm/sailfish-assistant.spec` + `mbuild.sh` using sailo-rs Sailfish 5.2.0.15 image; rebuilt final `sailfish-assistant-0.1.0-5.aarch64.rpm` (~1.66 MB) with Sailfish auto defaults (timed backend, `~/Documents/AssistantNotes`, `~/.local/share/sailfish-assistant`), installed via `devel-su rpm -Uvh` on phone.
- Tested aarch64 binary live on Xperia 10 IV (Sailfish 5.2.0.23): timed create (`timed:209`) → list → cancel with 0 leftover events; plain-text note file write; WASM example package validation/install with persisted `packages.json`/hash/grants.
- Added optional `embedded-llama` feature to `assistant-llm` using `llama-cpp-2`:
  - `EmbeddedLlamaModel`: GGUF loading via llama.cpp, chat template (ChatML fallback), greedy decoding, strict JSON `tool_call`/`reply` protocol, tolerant parsing for common small-model variants
  - CLI flags `--llama-model`, `--llama-n-ctx`, `--llama-max-tokens`, `--llama-threads` (feature-gated)
  - downloaded Qwen2.5-0.5B-Instruct Q4_K_M (491 MB) and verified a real tool call (timer create) on PC; debug run measured ~25 s incl. load; follow-up turn quality of 0.5B remains weak → tuning/larger model open
- Added timed backend fake-runner tests + embedded parser/system-prompt tests; docs `docs/SAILFISH.md`.
- Workspace tests: **63 passing** default; embedded llm tests 7 passing with feature. Clippy clean (default + embedded).
- Added `docs/PLUGIN_AUTHORING.md` and linked it from README; Stage 5 authoring/conformance tooling marked done.
- Verified both RPM release 4 and headless binary on Xperia 10 IV; cleaned up test files/events from phone afterwards.
- Commit `d968d17` pushed (timed backend, RPM packaging, embedded llama.cpp, docs).

## 2026-12-29 — Typed contract names and protocol constants (RPM 0.1.0-6)

- Added `Permission`, `Verb`, `Capability` enums in `assistant-contract::names` with `as_str`/`parse`, serde renames, capability→permission mapping, and round-trip tests (this caught `Verb` serde serializing as `Help` instead of `help`; fixed with `rename_all = "lowercase"`).
- Added `BuiltinTool` enum for built-in plugin tool dispatch and CLI dev model calls; `TimerBackendArg`/`TimerBackendKind` enums in CLI (clap `ValueEnum` rejects raw invalid values); `OutputFormat` enum in `mcp-lint`.
- Added shared `assistant_contract::protocol` field constants (`tool`, `arguments`, `capability`) for WASM/native ABI envelopes; extracted constants for Sailfish `timedclient-qt5` output, embedded llama action JSON keys, OpenAI adapter response fields, and strict-schema field names. Validation now uses `Verb` for dangerous/help tool checks instead of suffix literals.
- Built WASM example package against the new SDK, which surfaced a shadowed host import in `assistant-wasm-sdk` (`capability` parameter vs extern fn); renamed parameter and added wasm32-target clippy check.
- Rebuilt example package (`example_plugin.wasm`, hash `e1023a859fff`) and `sailfish-assistant-0.1.0-6.aarch64.rpm`; installed release 6 on Xperia 10 IV and refreshed the persisted example package record on phone.
- Tests: **66 passing** default; 7 embedded-llm tests with feature; clippy clean default, wasm32 target, and embedded feature.

## 2026-12-29 — Jolla Notes SQLite backend for notes MCP (RPM 0.1.0-7)

- Rewrote `assistant-capabilities::notes::NotesStore` to use only Sailfish Jolla Notes storage via `rusqlite` (bundled SQLite):
  - default path `~/.local/share/com.jolla/notes/QML/OfflineStorage/Databases/8b63c31a7656301b3f7bcbbfef8a2b6f.sqlite` (`MD5("silicanotes")`), `--notes-db <path>` override; creates missing DB + `.ini` (`Version=3`) with exact `notes(pagenr, color, body)` schema; validates existing schema.
  - list/search/get ordered by `pagenr`; IDs are numeric SQLite rowids; title derived from first line of `body`; 5s SQLite busy timeout.
  - create takes `body` only, inserts at top (`pagenr=1`) shifting existing pages like Jolla Notes, cycles the app's 9-color palette; append updates `body` only and preserves `pagenr`/`color`; max 1 MiB body, empty/whitespace validation.
- Updated built-in notes plugin metadata/schemas, CLI (`--notes-db`, dev command `note new <text>`, demo, help), host capability constructor, WASM/native/CLI tests, and docs.
- Verified against a copy of the phone's real Jolla Notes DB (29 notes, rowid max 43): list/get worked, create inserted rowid 44 at pagenr 1 shifting all existing pages, append preserved page/color, and all existing rows/colors/text were unchanged; live phone DB default read verified 10-note list with unchanged DB hash.
- Rebuilt example package? No source change; rebuilt RPM `sailfish-assistant-0.1.0-7.aarch64.rpm` (~2.3 MB, bundled SQLite) and installed on Xperia 10 IV.
- Tests: **69 passing** default (3 new Jolla Notes backend tests); embedded-llm tests pass; clippy clean default/wasm32/embedded.

## 2026-12-29 — Sailfish GUI app, launcher icon and RPM with app

- Added standalone `gui/` workspace (`harbour-sailfish-assistant`) using vendored `qmetaobject-sfos-rs` + `sailors`, with QML/Silica pages (`qml/`):
  - chat page with persisted conversation, send/Enter handling, busy/error states, pull-down New chat / Model settings / About;
  - Model settings (loopback OpenAI-compatible server URL/model, built-in dev model);
  - cover page using the app icon, About page with version and dev commands.
- `AppBridge` initializes `Core` with Sailfish `TimedBackend`, Jolla Notes `NotesStore`, shared `HostCapabilities`, persisted state in `~/.local/share/sailfish-assistant`, and installed packages from `packages.json`. Added `Core::clear_history` for New chat.
- Added deterministic dev model in GUI with friendly tool-result formatting (`timer 300 Tea`, `note new ...`, `notes`, `notes search ...`, etc.).
- Added `tools/gen-icon.py`: standard Sailfish leaf silhouette + random gradient palette per build + white AI spark glyph (large four-point sparkle + small companion); outputs 86/108/128/172 PNGs and SVG. `mbuild.sh` regenerates icon on every build (`--no-icon` skips), prints seed/gradient, and bumps RPM Release.
- Extended `sailfish-assistant` RPM to ship both `sailfish-assistant` CLI and `harbour-sailfish-assistant` GUI, QML, icon at datadir, hicolor icons, and `harbour-sailfish-assistant.desktop` (Name "Sailfish Assistant", Icon `harbour-sailfish-assistant`). Added Qt/Sailfish BuildRequires/Requires and `%check` for GUI main symbol.
- Updated README/docs/DECISIONS D-038/D-039.
## 2026-12-29 — GUI launch fix, on-device UI verification and final package

- Replaced the temporary debug QML with the full Silica pages and restored the clean `AppBridge`/main entry (custom file logger, app version, model status, dev model, full core/plugins init).
- Debugged `booster-silica-qt5` crash: isolated bridge init, plugin registration, core persistence and QML completion; the full Rust/Qt binary crashed in silica booster even with minimal QML, while direct execution and `invoker --type=generic` ran reliably. Added `X-Nemo-Application-Type=generic` and `X-Nemo-Single-Instance=yes` to the desktop entry (D-040) and kept the standard launcher icon/name.
- Updated chat input layout for a compact Send button, cleaned debug logs and restored full QML on device. Rebuilt final `sailfish-assistant-0.1.0-46.aarch64.rpm` with a freshly generated random-gradient AI-spark icon; spec changelog release now tracks `mbuild.sh` bumps.
- Installed on Xperia 10 IV via `devel-su rpm -Uvh`; verified RPM files (CLI + GUI, QML pages, desktop entry, 86/108/128/172 hicolor icons), topmost window PID, and captured a real device screenshot showing the Sailfish Silica chat UI with dev model status and input controls. Existing 29 Jolla Notes rows and `packages.json` example record preserved; test transcripts and `/tmp` artifacts cleaned.
- Final checks: root workspace tests 70 passing, embedded-llama tests 7 passing, fmt/clippy clean; GUI standalone crate builds in Sailfish image.
## 2026-12-29 — Models & voice UX, on-device LLM, deterministic intents and voice pipeline (RPM 0.1.0-52)

- Replaced the developer-facing Model settings (server URL/port/model) with **Models & voice**. Added `assistant-models` with a curated catalog of pinned downloadable models: Qwen2.5 0.5B/1.5B Instruct (GGUF), Whisper Small / Small Q5 / Tiny Q5 (STT) and Piper Russian Ruslan/Irina + English Lessac voices (TTS). Model downloads run in background threads via system `curl` with progress/cancel, store under `~/.local/share/sailfish-assistant/models/<id>/`, and reuse existing read-only models from `harbour-opencode` (including differently named Whisper FUTO files and multi-file Piper voices). UI exposes Download/Use/Remove, in-use state, shared-storage label and a "Speak replies aloud" switch.
- Added `assistant-intents`: deterministic Russian/English command parser routing common timer and note requests (`поставь таймер на 5 секунд`, `таймер 15 минут`, `Note buy chips`, `создай заметку ...`, lists/cancel/search/append/help). `IntentModel` wraps the selected model so these commands bypass the LLM completely, including the post-tool reply; this fixes the observed conversation where "Поставьте таймер на 5 секунд." and "поставь таймер на 5 секунд." fell through the old English dev stub.
- Added `assistant-llm` feature `candle`: pure-Rust on-device GGUF inference for Qwen2/Llama architectures with GGUF tokenizer, ChatML prompt with tool schemas, greedy JSON action parsing, bounded context and `max_tokens=96`. The GUI loads the selected model in `init` (shared Qwen2.5 0.5B reused on the test phone) and runs turns on a background thread so the QML UI stays responsive; no server URL/port is needed by the app.
- Added `assistant-voice` + GUI voice: `parec` push-to-talk recording, `whisper-cli` transcription (FUTO `--audio-ctx` patch, 16 kHz WAV padding/fallback), `piper` synthesis, speaker icon on assistant answers and automatic spoken replies; RPM bundles helpers under `/usr/libexec/harbour-sailfish-assistant` and `qt5-qtmultimedia` runtime.
- Build/cache: persistent host Cargo cache/target, cached `whisper.cpp-aarch64` and `piper-aarch64`, excluded host `gui/target` and old RPM artifacts from build context, cargo `-j 2`; `mbuild.sh` keeps the random-gradient AI-spark icon regeneration per build.
- Verified on Xperia 10 IV (SFOS 5.2.0.23): release 52 installed; Models & voice screen rendered (screenshot) with shared Qwen2.5 0.5B, Whisper Small and Ruslan voice marked in use; main chat UI with mic/send/speaker controls rendered; on-device Qwen2.5 0.5B loaded; end-to-end deterministic `Note buy chips` smoke created note id 1, returned "Note created (id 1)." and produced a piper WAV; piper TTS output resampled to 16 kHz transcribed by bundled `whisper-cli` as "Постав тайна на 5 минут."; timer tool created events on phone (user confirmed they rang; all test typed events cancelled and phone test artifacts cleaned). Real user transcript/Jolla Notes (29 notes) and `packages.json` preserved.
- Tests: default workspace **84 passing**; embedded-llama **7 passing**; candle feature unit tests 2 passing; `cargo fmt` and clippy clean; GUI host check and Sailfish release RPM build clean (only rpmlint warnings for stripped/piper RPATH). Updated README/docs/DECISIONS D-041/architecture/roadmap/TODO.
## 2026-12-29 — Voice note request fix, auto STT language and faster LLM prompt (RPM 0.1.0-53)

- Diagnosed the reported "note to buy bread hangs for a minute": the request came through the microphone; Whisper was pinned to the phone locale (`ru`) so English speech became garbled Russian, missed `assistant-intents`, and was auto-sent to the 0.5B LLM, whose long full-schema prompt/max-token generation took minutes.
- Default STT now uses Whisper `auto` language detection (`stt_lang` empty = auto); added STT lifecycle/outcome logging without logging transcript content. Expanded deterministic note phrasing (`заметка …`, `заметку …`, `запомни …`, `запиши …`, `сделай/напиши/сохрани заметку …`, `Note to …`; strips leading `to/о/про`). Verified on phone: English piper voice → 16 kHz → whisper auto yields `Note to buy bread.`; Russian voice timer phrase yields timer wording recognized by the parser.
- Sped up candle free-form generation: compact one-line tool signatures instead of full JSON schemas, prompt cap 768 tokens, `max_tokens=64`, and early stop as soon as a complete JSON action object is balanced. Added unit test for early JSON detection and broader note parser cases.
- Rebuilt/installed release 53 on Xperia 10 IV; app running with Qwen2.5 0.5B + Whisper FUTO + Ruslan shared models; existing 29 notes, transcript, packages preserved; all test timer events cancelled, temp artifacts cleaned. Host default workspace 84 tests passing, embedded-llama 7, candle 3; fmt/clippy clean.
## 2026-12-29 — TTS stop, language-matched replies/voices, wider voice catalog, fast auto STT (RPM 0.1.0-55)

- Added stop-speaking control: QML shows a stop button while `MediaPlayer` is playing and calls `bridge.stop_speech()`, which increments a TTS generation counter (cancels pending synthesis results, deletes cancelled WAVs) and stops playback; starting dictation also cancels speech.
- Replies now follow the command language: deterministic tool results are localized to Russian or English based on the user's message (e.g. `Таймер установлен: …`, `Заметка создана (id 1).`), and the candle system prompt instructs the model to answer in the user's language. Fixed note body extraction for `Запиши в заметке купить хлеб.` → body `купить хлеб.` (extra prefix stripped; added tests).
- TTS now auto-selects the voice matching the detected reply language; shared model lookup covers both `harbour-opencode/models` and `harbour-translate/models`. Expanded voice catalog from 3 to 15 entries across 14 languages (ru, en, de, fr, es, it, pt, pl, uk, fi, nl, el, sv, cs), all pinned to immutable HF revisions and validated for piper 1.2 compatibility. Added recognition-language selector in Models & voice (Auto + 14 languages); Whisper itself is multilingual and the LLM is prompted to reply in the command language.
- Fixed slow voice recognition after switching to Auto: patched `whisper-cli`/whisper.cpp so `audio_ctx` is applied before language detection (`audio_ctx_before_detect`) and the encoder output from detection is reused for transcription (`reuse_detect_encoding`). Measured on Xperia 10 IV: `-l auto` dropped from ~20.5 s to ~4.1 s (same as fixed `-l ru`, ~3.8 s). Also added STT lifecycle logging (no transcript content logged).
- Verified on Xperia 10 IV: release 55 installed; Russian and English deterministic notes reply in matching language and synthesize with Russian/English shared voices (two WAVs); Models & voice page rendered with new language selector and voices; tests 85 default, 7 embedded-llama, 3 candle + 4 local-model tests passing; fmt/clippy clean; app running with shared Qwen2.5 0.5B/Whisper FUTO models. Existing user transcript and Jolla Notes preserved; test artifacts/events cleaned.
## 2026-12-29 — Deterministic "read last note" (RPM 0.1.0-56)

- User's voice request to read the latest note fell through to the slow LLM path. Added `assistant-intents::is_read_last_note` (Russian/English phrasings such as `прочитай последнюю заметку`, `озвучь последнюю заметку`, `read my last note`, plus reading a note without an id) and a deterministic two-step router in `IntentModel`: `notes_list` → pick first (newest) note id → `notes_get` → reply with the note body; localized empty-notes reply. No model call is made.
- Verified on device in an isolated test home: note `купить хлеб.` created (id 1), `Прочитай последнюю заметку.` returned `купить хлеб.` through `notes_list` + `notes_get` with a piper WAV generated; phone QML restored and real app relaunched with release 56; real notes/transcript preserved. Default workspace tests now 86 passing; assistant-intents 7 tests; fmt/clippy clean.
## 2026-12-29 — Read-note phrasing, auto-scroll, actionable tool errors (RPM 0.1.0-57)

- Fixed the read-note miss: STT gave «Прочитаем мне последнюю заметку.»; the stem matcher missed `прочитаем` and fell into the slow 0.5B LLM, which hallucinated `Заметка: Таймер (5 с, …)`. `is_read_last_note` now matches broad read stems (`прочита`, `почита`, `зачита`, `озвуч`, etc.) and runs `notes_list` → `notes_get` deterministically, replying with the note body. Note-delete phrases now get a deterministic localized “not supported yet; I can create/append/search/read” response instead of invoking the LLM.
- Chat UX: auto-scroll to the newest message on message count/content-height/list-height changes and when listening/transcribing/speaking rows change input-panel height, so dictation no longer leaves the view scrolled up.
- Tool errors: clarified contract requirement (MCP_CONTRACT + frozen 0.1 snapshot) that error messages must be actionable; `Core::dispatch_tool` and `PluginRegistry::call` unknown-tool errors now list available tools and instruct the model to use a listed tool or explain the unsupported action rather than inventing one. Updated candle system prompt accordingly. Added core test assertions; docs D-042.
- Verified release 57 on phone in isolated test home: «Прочитаем мне последнюю заметку.» routed notes_list → notes_get → `купить хлеб.` with TTS WAVs; delete request returned the deterministic unsupported explanation; real app relaunched with release 57, real transcript/notes preserved, test artifacts cleaned. Tests: 86 workspace passing (core 11, intents 7), fmt/clippy clean.
## 2026-12-29 — Sticky-bottom scroll and design correction (RPM 0.1.0-58)

- Chat scroll is now sticky-bottom by design: `stickToBottom` starts true; new messages, thinking/recognition rows and content-height changes follow the bottom only while sticky. User drag/flick sets free-scroll and suppresses auto-scroll; returning to the bottom re-enables sticky. New chat resets sticky.
- Reverted the in-place edit to the frozen `docs/contracts/0.1.md` snapshot (and kept `MCP_CONTRACT.md` v0.1 aligned): actionable tool-error wording is host implementation policy (D-042 correction), not a mutation of frozen v0.1; any normative change belongs in contract 0.2.
- Design review finding: implementation drifted from ARCHITECTURE/DECISIONS. The intended model-first tool-calling pipeline (Core → local LLM → validated tools → result back to LLM) was replaced in practice by a brittle keyword router (`IntentModel`/`assistant-intents`) hiding an unbenchmarked/slow 0.5B Candle runtime. Shipped on-device model did not meet the documented reliable-tool-calling requirement or the open Stage 3/4 benchmark/tuning gates; there is no wall-clock limit/cancel on generation; notes-delete is explicitly out of v1 and destructive confirmation UI is still open. Remaining design fix: choose and benchmark a real local runtime/model with constrained reliable tool calling and timeouts, remove the keyword router from the primary model path (keep only an explicit offline-command mode if wanted), and reconcile docs/roadmap with actual scope.
## 2026-12-29 — Model-first tool interface, generated help/actionable errors, keyword router removed (RPM 0.1.0-61)

- Architecture correction (D-043): removed the `assistant-intents` crate and `IntentModel` wrapper from GUI/runtime. Natural-language requests are handled only by the selected LLM through Core's model/tool loop; with no model loaded the GUI returns an explicit “No assistant model is loaded…” reply. CLI interactive runs require `--llm-model`/`--llama-model`; `--demo` is an explicit scripted fixture only. Updated README/ARCHITECTURE/DECISIONS/ROADMAP/TODO/SAILFISH/PLUGIN_AUTHORING/WASM_ABI/GLOSSARY; frozen contract snapshot untouched (actionable error rules are host policy, 0.2 candidate).
- Model-facing MCP interface: `ToolSpec` now carries the resource id; prompt builders render the flat `<resource>_<verb>` catalog grouped by resource (`resource → tools → arguments`) with concise types/required/constraints and rules to consult `<resource>_help`. `<resource>_help` payloads now include calling guidance, error-recovery guidance, per-tool argument summaries (required/optional, types, constraints, doc comments), example arguments and full schema; unknown help filters return actionable `not_found` errors listing available tools. Markdown help is unwrapped from JSON in model context; Candle/embedded parsers accept MCP-style `{"tool":...,"arguments":{...}}` variants in addition to canonical JSON actions.
- Actionable errors: `parse_tool_args` validates arguments against the strict schema before deserialization and returns `field`, `retryable: true`, and `Hint:` for non-object args, unknown fields (with allowed list), missing required fields, wrong types, enum/minimum/minLength violations, naming the tool and its help tool. Built-in plugin/capability semantic errors include field-specific hints (id lookup via list/search, valid ranges, oversized body, timer service failures). Plugin unknown tools/help filters list available tools; host/Core unknown-tool errors list available tools grouped by resource plus help hint and forbid inventing tool names; permission/confirmation failures say not to retry; WASM/native/internal failures carry hints.
- Prompt size/perf: measured host tokenizer prompt at 1085 tokens initially; compacted instructions/catalog (dropped field descriptions from prompt, kept them in help) to 755 tokens. Phone turn measurement (release 60, Qwen2.5 0.5B, fake home) finished in ~80.5 s and produced an MCP-style tool JSON with an extra field — confirming the model-first path runs but on-device latency/tool-call reliability remains the open benchmark target.
- Verification: workspace tests 86 passing; embedded-llama and candle feature tests passing; clippy/fmt clean; host GUI check clean; rebuilt compiled WASM example package (468 KB). On Xperia 10 IV: release 61 installed/running (pid logged/topmost window), shared Qwen2.5 0.5B + Whisper Small + Ruslan selected; isolated no-model smoke sent the timer phrase and got the explicit no-model reply with no tool call/timer created; real Jolla Notes count preserved at 31; `timedclient-qt5 --info` confirmed no `sailfish_assistant` test events (only user nemoalarms/calendar entries). Test QML restored and temporary phone artifacts removed.
## 2026-12-29 — Deterministic command fast path restored; LLM prompt documented (RPM 0.1.0-62)

- User's real phone transcript exposed the model-only failure: `Запиши "Купить покрышки".` was sent to Qwen2.5 0.5B, which called `timers_create` with invented `{"text":...}`; MCP correctly returned `invalid_argument`/`field=text`/hint, but the model ignored it and replied in Greek nonsense; a time question answered with Greek text; app log showed a 219,781 ms model turn and Whisper auto-language produced Greek gibberish for a Russian voice clip. Fixed the immediate usability failure with D-044.
- Restored `assistant-intents` + GUI `IntentModel`/`DevModel` from `add12e4` as an **explicit documented fast path**: recognized Russian/English timer/note commands, read-last-note, unsupported note-delete explanation, and local time/date quick replies bypass the LLM and call real MCP tools through Core (deterministic localized replies, 0–10 ms). Added quote normalization for note bodies (`Запиши "Купить покрышки".` → `Купить покрышки`; guillemets supported) and quick-reply tests including hyphenated `Который сейчас-час.` normalization. Kept D-043 tool catalog/help/actionable errors for free-form requests; retained model timing logs.
- Documented exact LLM prompt in `docs/LLM_PROMPT.md`: prompt is built per free-form turn (not at model load), ChatML system + tool rules + resource-grouped catalog, transcript up to 1024 tokens, max_tokens=64. Inspected actual phone prompt (1012 tokens/4014 chars) confirming prior Greek/language-poisoned turns and tools were in context.
- Updated README/ARCHITECTURE/DECISIONS/TODO/ROADMAP/SAILFISH/GLOSSARY; D-043 marked superseded in part, D-041/D-042 restored parts, new D-044.
- Verification: workspace tests 94 passing (assistant-intents 8); embedded-llama/candle tests pass; fmt/clippy clean; host GUI check clean; release 62 built/installed/running on Xperia 10 IV (user phone config currently selects Qwen2.5 1.5B; fake-home smoke with shared symlinks selected 0.5B). Fake-home phone smoke with models present: time question → `Сейчас 08:38.`; note create correct body → `Заметка создана (id 1).`; read last note via `notes_list`+`notes_get` → body; delete → unsupported explanation; each turn 0–10 ms and no LLM generation. Real Jolla Notes preserved at 31; no `sailfish_assistant` timed events; phone smoke artifacts cleaned, QML restored.
## 2026-12-29 — English-only PoC, Extensions catalog, note fast-path bug fix (RPM 0.1.0-63)

- Scoped PoC to English only (D-045): English deterministic parser/replies, default recognition language `en` (migrates empty/auto config), English system prompt; other languages deferred. Kept Whisper STT and optional free-form LLM path.
- Added pull-down **Extensions** page listing live `PluginRegistry` plugins/tools (built-ins + installed packages from `packages.json`); `PluginRegistry::package_metadata_list` feeds `AppBridge.extensions_json`; bridge logs loaded extensions. Model prompt tool catalog remains dynamic for every loaded plugin automatically (no per-plugin code/prompt work needed when an LLM is used).
- Fixed observed fast-path bug from user logs: `write a note to buy the bread…` matched read-last-note because `bread`.contains(`read`) and article variant `write a note` was missing; it read an old note instead of creating one. Now read-last uses whole-word matching, explicit create/send/read order checks create first, and article variants (`write a note`, `create a note`, etc.) are supported; added tests for `bread` false positive and exact phrases.
- Researched non-LLM libraries: Hassil (active Apache-2.0 template intent parser used by Home Assistant), OHF Speech-to-Phrase (active constrained ASR, fixed phrases), Vosk (active, aarch64 library, grammar mode needs lgraph lookahead model), PocketSphinx (active, JSGF), Duckling Rust crate (active, duration/time entities), voice2json/Rhasspy and Snips NLU (archived/stale references), Rasa (too heavy). Recorded recommendation in D-045: English templates + Duckling for this PoC; plugin-supplied `intents/en.yaml` in future contract 0.2.
- Verified release 63 on Xperia 10 IV fake home (models present): exact user note phrases created bodies correctly (`buy the bread in the shop.`, `buy the bread and chips`), `read last note` returned newest body, `what time is it?` answered immediately; turns 3–14 ms, log loaded extensions notes (6 tools)/timers (5 tools). Installed release 63 on phone; real launch logs `example` (3 tools), `notes` (6), `timers` (5) extensions; real Jolla Notes preserved (29 present); no `sailfish_assistant` timed events; workspace tests 91 passing; feature tests, clippy/fmt, host GUI check clean.
## 2026-12-29 — Shared Rust rule engine + extension rules/WASM actions; LLM/MCP removed from GUI PoC (RPM 0.1.0-64)

- Implemented D-046 PoC architecture: new `assistant-extensions` crate with a shared Rust template/intent parser (`alternatives`, `[optional]`, `{slot}`, `{slot:rest}`, `{slot:number}`, `{slot:duration}`, argument bindings with fallback `{slot|default}`, reply templates), built-in actions (timers/notes/read-latest/time/date/reply), external extension loading (`extensions/<id>/extension.toml` + `commands.en.toml` + optional `extension.wasm`), and sandboxed WASM action ABI (`alloc/dealloc/invoke`, ToolResult envelope, 10M fuel, request/response limits). Added `examples/wasm-extension-example` with rules + checked-in 95 KB wasm (`say hello to Alice` → `Hello, Alice!`).
- Refactored GUI (`gui/src/bridge.rs`, Cargo deps): removed assistant-llm/candle, assistant-core/Core/Model loop, PluginRegistry/MCP plugins, native/WASM plugin runtimes, assistant-intents and `dev_model.rs`; added `ExtensionRuntime` storage, transcript persistence compatible with old transcript.json, Extensions JSON from runtime summaries, removed Assistant model UI rows. Media/voice models stay. No LLM prompt generation or MCP tool loop in the app binary; RPM shrank ~28 MB → ~25 MB. Removed obsolete `crates/assistant-intents`.
- Fixed rule engine during dev: parser handles alternatives inside optionals `[a|the]`; rest captures preserve original case; WASM example error helper shadowing fixed.
- Verification: workspace tests 92 passing (assistant-extensions 6 including WASM extension E2E); embedded-llama/candle legacy feature tests pass; clippy/fmt clean; host GUI check. On Xperia 10 IV release 64 fake home with example extension: `what time is it?` → `It is 10:01.`; `write a note to buy the bread in the shop.` → notes_create body exact → `Note created (id 1).`; `read last note` → `buy the bread in the shop`; `say hello to Alice` → WASM `hello_greet` → `Hello, Alice!`; `timers` → `No active timers.`; turns 1–15 ms (first WASM invoke ~134 ms); log loaded `core-en (builtin, 13 commands)` and `hello-example (wasm, 1 commands)`. Release 64 installed/running on real home (`core-en` loaded); real Jolla Notes untouched (29); no `sailfish_assistant` timed events; temp artifacts cleaned. Docs: `docs/EXTENSIONS.md`, D-046, README/ARCHITECTURE/SAILFISH/TODO/ROADMAP/LLM_PROMPT legacy note.
## 2026-12-29 — Uniform extensions, install/delete controls, voice/grammar usability pass (RPM 0.1.0-65)

- Reviewed user's real transcript/voice asks on release 64: exact text commands were fast and worked (`What time is it?`, both bread notes), but voice/STT produced `right to buy the bread and the store.` and varying time/date phrasings (`What time is now?`, `what the date tomorrow will be.`, `What the date is now?`) that missed grammar rules and returned "I don't know that command yet." Earlier entries 84–93 were old release-63 LLM/MCP behavior, not current PoC. Conclusion: usable for clear covered commands, not yet forgiving for STT errors/paraphrases; addressed with English Whisper initial prompt (command vocabulary via `--prompt`) and broader time/date rule patterns (`what [is] [the] time ...`, date/optional `now|today|tomorrow`, etc.).
- Implemented D-047: `core-en` is now seeded once as a normal extension directory (`extensions/core-en/extension.toml` + `commands.en.toml`, runtime `rules`, actions derived from commands, `.core-en.seeded` marker) and loaded through the same extension path as downloaded packages; summaries/UI show all extensions uniformly (`rules`/`wasm`, computed actions, commands, errors).
- Added extension management: Extensions page has per-extension Delete and pull-down **Install extension…** dialog accepting local directory, `.zip`/`.tar.gz`, or `http(s)` URL. Engine downloads via `curl`, extracts via `unzip`/`tar`, validates manifest/id/actions/rules/WASM before atomic install, reloads rules live, and removes installed dirs safely (canonical path check). Built-in core-en can be deleted too and stays deleted via marker. Added bridge `install_extension`/`delete_extension` async operation + Extensions status notice; tests for uniform built-in delete, directory install/remove, zip install; example build now also emits `examples/wasm-extension-example/hello-example.zip` (42 KB).
- Fixed extension runtime details: validated ids, duplicate action/id checks, eager no-reseed marker; CLI/Core capture rollback unrelated.
- Verification: workspace tests 95 passing (assistant-extensions 9 incl. zip/WASM); clippy/fmt clean; host GUI check. Release 65 built/installed/running on Xperia 10 IV; real home seeded `extensions/core-en` files + marker and log shows `core-en (rules, 12 actions, 13 commands)`; real Jolla Notes untouched (30); no `sailfish_assistant` timed events. Fake-home phone smoke: served `hello-example.zip` over local HTTP, installed via app URL install, log `Installed extension hello-example` + `hello-example (wasm, 1 actions, 1 commands)`, `greet Bob` → WASM `hello_greet` → `Hello, Bob!`; deleted via UI method, reload left only `core-en`, `greet Bob` → unknown; `what time is now?` and `what the date is now?` now answer correctly. Temp files/QML/server cleaned.
## 2026-12-29 — Fix Extensions page white screen (invalid Silica Dialog in Flickable) (RPM 0.1.0-66)

- User reported white screen again after release 65. Root cause: `ExtensionsPage.qml` declared a Silica `Dialog` as a child inside `SilicaFlickable` and used non-existent `title`/`acceptLabel`/`cancelLabel`/`separatorColor` properties; pushing Extensions caused QML page instantiation failure/blank page. Fixed by moving the install dialog into a `Component { Dialog { ... } }` at Page level, opened with `pageStack.push(installDialogComponent)`, using proper `DialogHeader { title; acceptText; cancelText }` and `canAccept`; removed invalid properties. Verified on Xperia 10 IV by launching app with ExtensionsPage as initial page and sample extension data: no QML errors, topmost window active; restored normal QML and launched release 66 cleanly (`core-en (rules, 12 actions, 13 commands)` loaded, notes untouched 30).
- Tests: workspace 95 passing; clippy/fmt clean; host GUI check; release 66 built/installed/running.
## 2026-12-29 — Options drawer under prompt input; split built-in timers/notes/time extensions (RPM 0.1.0-68)

- User clarified pull-up menu should appear **under the prompt input panel**, and built-in extensions should be separate design units (timers, notes, time), not one `core-en`. Release 67 briefly moved MainPage to a standard `PushUpMenu` attached above inputPanel; replaced in 68 with a custom bottom drawer inside the bottom dock Column: inputPanel on top, then `▴ Options` draggable/tappable handle and MenuItems below; expanding animates height, pushes input panel and message list up, closes when input gains focus/action chosen.
- Split seeded built-in extension rules from `rules/en-core.toml` into `timers` / `notes` / `time` packages (`{id}.extension.toml` + `{id}.commands.en.toml`). Seeding uses `.builtin-extensions.seeded`; migration removes old `core-en` dir + `.core-en.seeded` and seeds the three once. Extensions remain uniform `runtime=rules` with computed actions/commands and independent delete. Tests updated: all three seeded/uniform, deleting `time` leaves notes/timers and stays deleted after reload; workspace 95 passing.
- Verified on Xperia 10 IV: release 68 installed/running directly and via generic invoker; no QML errors; log `command extensions ready (3 loaded)` with `notes (rules, 6 actions, 6 commands)`, `time (rules, 2 actions, 2 commands)`, `timers (rules, 4 actions, 5 commands)`; real extensions dir had core-en removed and notes/time/timers + marker seeded; notes count 30 preserved; no `sailfish_assistant` timed events.
## 2026-12-29 — Fix bottom pull-up handle: remove Options label, visible line, reliable tap/drag (RPM 0.1.0-70)

- User reported the custom pull-up menu never opened; removed the `▴ Options` label and replaced the handle with a visible centered pill/line under the prompt panel plus a top separator. Added a small bottom safe margin so the handle sits off the extreme screen gesture edge. Fixed handle interaction: removed the duplicate release/click toggle that could cancel itself, switched drag tracking to local MouseArea coordinates, and support tap (onClicked) or drag (onPositionChanged) with `preventStealing: true`; menu items remain below the input panel and expand upward, pushing input panel/message list up.
- Diagnostics (temporary qml logging) confirmed geometry: page 2520, input panel 216 high, drawer handle 122 high, menu column 692 high; setting menuOpen expands the drawer correctly; removed debug logs/method afterward.
- Verified release 70 installed/running via direct and generic invoker launches; no QML errors; extensions still load split `notes`, `time`, `timers`; real notes 30 untouched; no assistant timed events.
## 2026-12-29 — Fix pull-up menu never opening: wrong `menuOpen` object binding (RPM 0.1.0-71)

- Root cause found: `menuOpen` was declared on `Page` (`page.menuOpen`) but all drawer bindings/click handlers referenced `app.menuOpen` (nonexistent property on root ApplicationWindow), so clicks did not change the bound property and the drawer height stayed collapsed. Replaced all 9 references with `page.menuOpen`; removed the always-visible drawer background when closed (now transparent except thin top separator + pill line) so only the pull-up line indicator shows under the input panel. Tapping/dragging the handle expands the menu below the prompt input panel (pushing input panel/message list up).
- Verified release 71 installed/running on Xperia 10 IV via generic invoker; log shows split extensions `notes (6 actions,6 commands)`, `time (2,2)`, `timers (4,5)`; notes 30 untouched; no test timed events. Tests 95 passing; clippy/fmt clean.
## 2026-12-29 — Remove custom bottom drawer; restore native PushUpMenu on chat list (RPM 0.1.0-72)

- User still could not open the custom bottom drawer; removed the entire added bottom panel/drawer (`menuOpen`, `bottomDock`, `optionsDrawer`, handle) and restored the native Sailfish `PushUpMenu` attached to the message list, which opens above the prompt input panel / under the message list (user-approved fallback). Input panel restored to original bottom-anchored layout; menu items remain Extensions, Models & voice, About, New chat.
- Verified release 72 installed/running via direct launch and generic invoker on Xperia 10 IV; no QML errors; log shows split extensions notes (6/6), time (2/2), timers (4/5); real Jolla Notes 30 untouched; no test timed events.
## 2026-12-29 — Approximate/best-fit rule matching + notes append/extend grammar (RPM 0.1.0-73)

- User asked for percentage/best-fit template matching instead of all-or-nothing exact matches, and confirmed append/extend phrasings like "add into a/the last note" and "extend an/the/a last note with ...". Added a two-pass matcher: exact templates first, then a conservative approximate fallback that compiles each template to an NFA/DP graph (no combinatorial optional expansion) and scores literal alignment with token penalties: extra tokens 0.5, filler words 0.25, missing required literal 1.0, typo/transposition/edit-distance, plural/verb stemming and common homophone partial credit; threshold 76%, exact wins, and different actions within 4% are rejected as ambiguous. Approximate matches log `approximate command match (NN%): ... -> action`. Rest slots now support middle-of-pattern capture/backtracking (`add {body:rest} to note {id:rest}`, `extend note {id:rest} with {body:rest}`).
- Added notes grammar/actions: append/extend by id and by last/latest/newest note (including `add ... into/to a/the/my last note`, `add into a/the last note <text>`, `extend a/an/the last note with/by <text>`, line/text/paragraph/item patterns); new built-in action `notes_append_latest` resolving the latest Jolla Notes row; expanded note search aliases (`search notes for`, `find note`, `notes about`, etc.), `read my last note`/`read note <id>` variants, list aliases, and create forms (`note that/about`, `remember that`, `write down`, `jot down`). Built-in seeded rule refresh uses marker generation `builtin-rules-2` and only updates existing package dirs so deleted built-ins stay deleted.
- Tests: workspace 100 passing (assistant-extensions 14 incl. fuzzy fillers/typos/rejection, mid-pattern rest captures, append/extend latest+id with typo `last node`, seed upgrade preserving deleted packages); clippy/fmt clean; host GUI check clean. Release 73 built/installed on Xperia 10 IV; seeded `notes` upgraded in place from 0.1.0 to 0.2.0 (`notes (rules, 8 actions, 8 commands)`, `.builtin-extensions.seeded` = `builtin-rules-2`), `time`/`timers` unchanged, real Jolla Notes 30 untouched, no test timed events.
## 2026-12-29 — Clarify missing/ambiguous note/timer ids across all templates (RPM 0.1.0-74)

- Reviewed the user's phone transcript: voice/text commands ran fast (4–22 ms turns), but “Append the note to create application.” and “Append the note to take the keys.” matched the append-by-id template with `id="to"` and returned raw contract errors (`notes_append failed: argument id ... Hint: call notes_list...`). “append last note to buy the milk.” also kept the leading “to” in the appended body.
- Implemented general clarification policy D-050: when an action reports invalid/missing/not-found argument, the runtime asks a natural question and remembers pending clarification for the next turn. Note-id errors list recent notes `[id] title` and accept a note id, unique phrase search over note bodies, or “last note”; timer-id errors list active timers and accept id/title; missing body/query/duration/title/generic fields prompt for that value (including external/WASM action fields). Ambiguous phrase matches ask again with candidates; cancel/never mind cancels; a new command abandons pending and runs normally. Invalid id tokens that are not stopwords are prepended back to the append body; append grammar strips optional leading `to`/`with` before the body (`append last note to buy the milk` → appends `buy the milk`).
- Tests: workspace 102 passing (assistant-extensions 16; added observed-transcript clarification flow: unique phrase answer, last-note answer, ambiguous `buy` re-ask then numeric id, cancel/new-command clearing, timer title follow-up). Clippy/fmt and host GUI check clean. Release 74 built/installed/running on Xperia 10 IV: topmost window OK, no QML errors, seeded `notes` upgraded in place to v0.3.0 via marker `builtin-rules-3` (`notes (rules, 8 actions, 8 commands)`), existing notes preserved (31, none modified by verification), no test timed events.
## 2026-12-29 — Confirmed note deletion + context tracking for last unhandled requests (RPM 0.1.0-75)

- Read the latest phone transcript: remaining unhandled requests were `Delay this note.` (Whisper ASR for delete, returned unknown), `delete this note.` and `delete last edited note.` (returned old “not supported yet” reply). `append the note with the pick up the keys.` was clarified but kept `the` in the body.
- Implemented D-051: `NotesStore::delete` (SQLite DELETE by rowid); built-in action `notes_delete`; delete rules for id, `this/current/recent note`, `last edited/changed/updated note`, `last/latest/newest note`, `delete it`, and phrase deletion (`containing/about/with/where it says ...`). Destructive delete always confirms with exact note id/title (`Delete note 45 ("buy the butter")? Say yes to confirm or no to cancel.`); `yes/confirm` executes, `no/cancel` aborts. Session context tracks `recent_note_id` (create/read/get/append) and `last_edited_note_id` (create/append), clearing deleted ids; ambiguous phrase matches ask which note first, missing context offers recent notes. `delay` is accepted as delete ASR alias behind the confirmation guard. Added `append the note with the <body>` pattern to strip leading article; pending append body no longer keeps `the`.
- Tests: workspace 104 passing (assistant-extensions 18; delete confirmation/cancel/context/ambiguous phrase/missing context, append-with-article cleanup). Clippy/fmt and host GUI check clean. Release 75 built/installed/running on Xperia 10 IV: topmost window OK, no QML errors, seeded notes upgraded in place to v0.4.0 via marker `builtin-rules-4` (`notes (rules, 8 actions, 12 commands)`), existing notes preserved (31, no verification mutation), no test timed events.
## 2026-12-29 — Listen on app open, relative date/time, wake-up alarms integrated with Sailfish Clock (RPM 0.1.0-76)

- Added **Listen when app opens**: persisted `listen_on_open` (default on) starts `parec` from `AppBridge.init` when an STT model is configured; mic press/release still sends; toggle switch in Models & voice and chat pull-up menu; UI hint updated.
- Added relative date/time rules and pure-Rust calendar math (`datetime.rs`): today/tomorrow/yesterday, day after/before, in/after a week, in a month, in a few/a couple months, days/weeks/months/years, ago/from now, next/last units; relative time `in 2 hours`, `30 minutes ago`; clear clarification on unknown date/time phrases. Reused existing `parse_number`/`parse_duration_text` instead of duplicating number parsing.
- Added wake-up/alarm rules (`wake_up` action `timers_wake`): `wake me up in 40 minutes`, `after an hour`, `after hour minutes`, combined durations, `wake me up in/at 6 am`, `6 pm`, `6 in morning`, `6 in evening`, `6:30 pm`, `six thirty pm`, noon/midnight, `set alarm for ...`; durations create timers, clock phrases create one-shot alarms. Duration parser accepts bare units (`hour`, `quarter hour`).
- Fixed Sailfish Clock integration: `TimedBackend` now creates `nemoalarms` events (`type=countdown` + ticker/triggerTime/timeOfDayWithSeconds for timers; `type=clock` + daily recurrence/singleShot/keepAlive for alarms) with lowercase `creator=sailfish_assistant` tag, matching QML Nemo.Alarms event layout verified on-device. Added `TimerBackend/TimerStore::create_alarm`; list/get/cancel filter `APPLICATION=nemoalarms` plus creator tag. Updated Whisper English prompt vocabulary.
- Tests: workspace 108 passing (datetime relative date/clock tests, wake/date/relative-time builtin rules, TimedBackend countdown+alarm event assertions, clarification tests). Clippy/fmt and host GUI check clean. Release 76 built/installed/running on Xperia 10 IV: seeded builtins upgraded via `builtin-rules-5` (`time` v0.2.0 4 commands, `timers` v0.2.0 5 actions/6 commands, `notes` v0.4.0 12 commands); log shows `listen_on_open: starting microphone` and `rec: started`; topmost window OK, no QML errors; existing notes preserved (29), no assistant timed events left behind.
## 2026-12-29 — Remove listen-on-open (push-to-talk only) (RPM 0.1.0-77)

- User rejected automatic listening on launch. Removed `listen_on_open` from Config/defaults, bridge property/setter and `init` auto-record hook, Models & voice switch, root QML property/function, and chat pull-up menu item. Restored mic hint to "Listening… release to send"; removed duplicate `onReleased`. Relative dates/times, wake-up alarms and Sailfish Clock integration remain from release 76.
- Verified release 77 installed/running on Xperia 10 IV: log has no `listen_on_open`/`rec: started`, no `parec` process, topmost window OK, no QML errors, existing notes preserved (29), no assistant timed events.
## 2026-12-29 — Compositional rule language refactor: lexicons/macros + typed slots (RPM 0.1.0-78)

- Refactored shared rule engine toward reusable intent frames: added top-level `[lexicons]` and `[macros]` with `@name` references in patterns, expanded at compile/load time with cycle/undefined/empty/collision validation. Added typed host slots `{slot:date}`, `{slot:clock}` and `{slot:time_offset}` backed by existing datetime/number/duration Rust parsers (typed slots weighted above generic rest fallbacks; fuzzy fallback also understands them). Rule `system_date`/`system_time`/`timers_wake` actions accept typed objects as well as fallback strings.
- Rewrote built-in `time`, `timers`, `notes` rules and example `hello-example` rules to use lexicons/macros and typed slots; rebuilt `hello-example.zip`. Added lexicons/macros validation/install rejection tests, typed slot tests, and full rule/action tests (workspace 111 passing). Contact: external skills remain data-only templates + manifest + optional WASM action; Rust compiler checks host parser, install/load validator checks skill packages with actionable errors; valid packages plug in live.
- Verified release 78 built/installed/running on Xperia 10 IV: seeded builtins upgraded via `builtin-rules-6` (`notes` v0.5.0 12 commands, `time` v0.3.0 4 commands, `timers` v0.3.0 5 actions/6 commands), topmost window OK, no QML errors, no auto-listen, existing notes preserved (30) and existing assistant-tagged Clock timers left untouched (2).
## 2026-12-29 — Enforce self-contained external skills: own WASM + own actions only (RPM 0.1.0-79)

- Implemented D-055: external skills must use `runtime = "wasm"`, ship/load a WASM action binary, declare non-empty own `actions`, and every command action must be declared by that same skill. Built-in actions/other skill actions are rejected; built-in IDs `timers`/`notes`/`time` are reserved (external install rejected). Bundled built-ins validated against per-package host action allowlists. Validation now runs before install copy (so inconsistent packages are rejected with a clear error instead of appearing as half-installed errors). Lexicons/macros remain scoped per skill file; no cross-skill dependency layer.
- Tests: workspace 112 passing (new tests for rules-only external rejection, reserved built-in ID, built-in action stealing, undeclared own action). Clippy/fmt and host GUI check clean. Release 79 built/installed/running on Xperia 10 IV: all three built-ins still load (`notes` 12 commands, `time` 4, `timers` 6), no auto-listen (`parec` absent), existing notes preserved (30) and existing assistant-tagged timers preserved (2).
## 2026-12-29 — Latest command-history cases: to-do list, what/which date/day, add-note create, clarification New one (RPM 0.1.0-80)

- Read latest phone transcript; remaining cases: `created to do list` unknown; `What is the day tomorrow?`, `Which day is tomorrow?`, `Which date is tomorrow?` unknown; `add note to write the article` / `Add note to write in the article` wrongly opened append clarification; follow-up `None of them` / `New one` searched those phrases as note text. Added `note_create_todo` (To-do list note), `write to/about` create pattern (also catches ASR `right to ...`), `what/which` question-word lexicon + `date_day_what` macro and patterns, new `{id:digits}` slot (append-by-id patterns require numeric digits; append-unspecified restricted to verb `append`) so `add note to ...` falls to note creation. Pending note clarification now maps `New one`/`new note`/`None of them` on a pending append-with-body to creating a new note with that body, otherwise cancels.
- Tests: workspace 113 passing (new history-case test covers all phrases plus pending New one and numeric-id append). Clippy/fmt and host GUI check clean. Release 80 built/installed/running on Xperia 10 IV: `builtin-rules-7` upgraded `notes` to v0.6.0 (13 commands), `time` v0.4.0, `timers` v0.3.0; app topmost no QML errors, push-to-talk only, existing notes preserved (30), existing assistant timers preserved (2). Updated rule copies in `~/Documents/sailfish-assistant-rules/`.
## 2026-12-29 — Cancel hint and cancellation variants for all clarification prompts (RPM 0.1.0-81)

- Added cancel guidance (`Say "cancel" to stop.`) to every clarification prompt that did not already mention cancellation (note/timer ids, body/query/duration/generic fields, delete note selection; delete confirmation already says `no to cancel`). Centralized pending prompts via `set_pending_ask`. Expanded cancellation detection using normalized phrase (punctuation-insensitive) across all pending states: `cancel`, `cancel that/it/this`, `never mind`, `forget it`, `stop`, `skip`, `abort`, `no/nope/no thanks`, `leave it`, `don't`, `dismiss`, returning `Okay, cancelled.` and clearing context. Pending append `New one`/`None of them` behavior preserved before cancellation check.
- Tests: workspace 114 passing (new clarification cancel test for note append/show, timer cancel, delete confirmation with `cancel.`/`never mind.`/`stop it`/`forget it.`/`cancel it.` and prompt hints). Clippy/fmt and host GUI check clean. Release 81 built/installed/running on Xperia 10 IV: builtins load normally, topmost window OK, no QML errors, push-to-talk only, notes (30) and assistant timers (2) preserved.
## 2026-12-29 — Fix "Create a new note, and write there to …" body leak; robust specificity scoring (RPM 0.1.0-82)

- User spotted latest transcript note body `and write there to buy the groceries` from `Create a new note, and write there to buy the groceries.`. Root cause: old create template fuzzy-matched with `new` skipped and captured trailing instruction phrase as body. Extended create pattern with optional `[new]`, `[and]`, `[write]`, `[there|it|down|in it]`, connector `[to|about|that]`; body now `buy the groceries`.
- Refined specificity scoring to prioritize required literals (100), weighted slots (10×), total literal structure (5), required chars; fixed side effects where new optional words let note_create steal `add note 1 to buy milk` and example `say hello to Alice` captured `to Alice`; required-digit slots now fixed (weight 5). Added regression tests covering verbose note creation, `create a new note to …`, `and write in it …`, numeric-id append vs create, and example greeting.
- Tests: workspace 114 passing; clippy/fmt/host GUI check clean. Release 82 built/installed/running on Xperia 10 IV: `builtin-rules-8` upgrades notes to v0.7.0, app topmost no QML errors, push-to-talk only, notes (28) and assistant timers (2) preserved; existing note with old text untouched.
## 2026-12-29 — Latest usage cases: write-that/append-and-write, STT markers, normalized phrase delete, all-of-them delete (RPM 0.1.0-83)

- Latest transcript fixes: `Create a note and write that to buy groceries.` now creates body `buy groceries` (optional that/this/there instruction words); `append the note and write a 2-by bicycle.` and `Append it to the note to buy a bicycle.` strip instruction words and store clean bodies; `write a note.` asks for body instead of unknown; STT strips bracketed non-speech markers (`[no audio]`, `[BLANK_AUDIO]`) so they cannot enter note bodies. Notes search/delete normalizes articles/gerunds (`delete note about buying the bicycle` → matches note `buy a bicycle`). Multiple delete matches now accept `All of them or both of them.` → confirmation listing all ids/titles → `Deleted notes: 1, 2.` after yes.
- Tests: workspace 116 passing (new latest-usage test covers all above, STT marker unit test, notes search behavior). Clippy/fmt and host GUI check clean. Release 83 built/installed/running on Xperia 10 IV: `builtin-rules-9` upgrades notes to v0.8.0 (14 commands), app topmost no QML errors, push-to-talk only, notes (30) and assistant timers (2) preserved; rule copies updated on phone.
## 2026-12-29 — Sailfish Rules Language v1: versioning, static compiler checks, AST, rulesc CLI, docs (RPM 0.1.0-85)

- Formalized rules DSL v1: `language_version = 1` in RulePack (host const/reject mismatch), static validation of argument bindings (`{slot}`/`{slot.field|default}`) against captured slot kinds and allowed fields, duplicate/conflict checks. Exposed `check_rules_source`, `check_extension_dir`, `rules_ast` (expanded AST with original source, score, literal/alt/optional/slot JSON nodes) and added `rulesc` CLI (`rulesc check`, `rulesc ast`, `--json`, `--compact`, `rulesc language`), packaged in RPM. Added `docs/RULES_LANGUAGE.md` full spec/tutorial/error/AST/LLM authoring reference; builtins/example declare `language_version = 1`; builtin generation 10.
- Tests: workspace 117 passing (language version mismatch, missing slot/field argument validation, AST structure via JSON, check_extension_dir example). Clippy/fmt and host GUI check clean. Release 85 built/installed/running on Xperia 10 IV (fixed stray `%files` line from failed release 84 build); rulesc packaged and checked against installed notes extension; builtins upgraded (`builtin-rules-10`), no QML errors, push-to-talk only, notes/timers preserved.
## 2026-12-29 — rulesc match template tester for single sentences/lists (RPM 0.1.0-86)

- Added `rulesc match [--json] [--exact-only] <rules-or-extension> [sentence...]`: single sentence args or newline-separated stdin list; reports `MATCH [exact/fuzzy NN%] ... -> command/action/captures` or `NO MATCH`; `--json` returns structured results; exit 0 only when all tested sentences match. Added matched `command` to RuleMatch and public `CompiledRules` wrapper. Mirrored stdin/list/exact-only support in separate `nl-ast match|test` project. Docs updated.
- Tests: workspace 117 passing; clippy/fmt/gui check clean. Release 86 built/installed/running on Xperia 10 IV; `/usr/bin/rulesc match` verified against built-in notes rules and JSON/list mode.
## 2026-12-29 — Rules Language v2 in assistant: guards, else, `[is]`, AST/checker updates (RPM 0.1.0-87)

- Ported the semantic layer from nl-ast into the assistant host (D-064): `RULE_LANGUAGE_VERSION = 2` accepting `1..=2`; v1 packs remain valid (including bundled built-ins/example) while v2 packs gain top-level `[is]`/`[definitions]`, per-command `if = '...'` guards (`all`/`any`/`not`, built-in comparisons/fact/contains/exists/is_null/is_empty, value calls, `$ref`/`$ref.field`), and optional `else` branches (own action/arguments/reply, message-only, or implicit silent empty no-op). Guard errors fail closed and expose `condition_error`; `RuleMatch` gains `condition`, `condition_error`, `branch`.
- Compiler/checker: static validation of guard syntax, undefined refs, slot fields, nested definition paths, `else` without `if`, empty else action, else arguments without action, and v1 rejection of v2 fields. AST (`rules_ast` / `rulesc ast`) now includes `definitions`, command `if` predicate nodes and `else`; `rulesc check` reports `definitions`/`guards`; `rulesc match` supports repeated `--fact name=value`, includes branch/guard fields in JSON and prints `branch=... guard=...`/`guard_error=...`.
- Runtime and host predicates: `HostPredicateProvider` adds read-only `file_exists(path)`; `RuntimePredicateProvider` adds read-only `note_exists(id)` and `timer_active(id)`/`timer_exists(id)`; runtime matching and pending-clarification checks use this provider. Selected branch executes normally (destructive `notes_delete` still confirms); empty/message-only branch returns reply without trace and GUI skips empty assistant bubbles. Extension policy validates `else.action` against built-in allowlists/external own actions and summaries include else actions.
- Tests: workspace 127 passing (new rulesc integration tests for v2 language/AST/facts/file_exists/v1 rejection; runtime guard tests for file_exists, else action switch, note_exists, timer_active, silent empty branch; policy tests for else actions). Clippy/fmt clean. Release 87 built/installed/running on Xperia 10 IV; details in SAILFISH.md.
## 2026-12-29 — `otherwise` alias, delete-that-note, multi-note delete from usage log (RPM 0.1.0-88)

- Latest usage log: after `Create a note to buy a bicycle.`, `delete that note.` asked which note instead of using the recent-note context, then `45 and 44.` was treated as an unknown note search. Added `delete that note` rule pattern, runtime `that` target alias to recent note, direct plural delete patterns (`delete notes 45 and 44`) and multi-id parsing for delete targets/pending answers: `45 and 44`, `45, 44`, `notes 45 and 44`. All ids are validated first; one combined `Delete notes ...` confirmation runs `notes_delete_many`; missing ids re-prompt without deleting. Added tests covering context delete, pending multi-id confirm/cancel, direct plural delete, and missing-id rejection.
- Added `otherwise` as accepted TOML alias for `else` (canonical AST/output stays `else`), plus tests for alias parsing/guard branch and boolean OR via `any(...)`. Documented design boundaries: `or if` = `any(...)`, multi-branch `otherwise if` needs recursive conditional AST (future), `is` is both verb/question marker and `[is]` definitions namespace; literal `is` remains matchable in patterns.
- Rules Language v2 remains `RULE_LANGUAGE_VERSION = 2`; built-in notes bumped to v0.9.0 and seed marker `builtin-rules-11`. Workspace tests 129 passing; clippy/fmt clean. Release 88 built/installed on Xperia 10 IV; verified rulesc on device, builtins refreshed to notes v0.9.0/`builtin-rules-11`, existing notes (31) and assistant timers (2) preserved, app loaded 3 extensions cleanly.
