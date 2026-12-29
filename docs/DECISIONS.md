# Decisions

Chronological decision log for the new Sailfish Assistant project. Status values: `Accepted`, `Proposed`, `Superseded`.

## D-001 — Fresh start
- **Status:** Accepted
- **Date:** 2026-12-29
- **Decision:** Start a new project and design from scratch. The old `glas` architecture/decisions are not carried forward as constraints.
- **Why:** Old project accumulated coupling between UI, model runtime, skills, and voice; a clean design is simpler and focused.

## D-002 — Fully local assistant for Sailfish OS
- **Status:** Accepted
- **Decision:** The assistant runs fully locally by default: local LLM, local STT/TTS later, local plugins, no cloud dependency.
- **Why:** Privacy, offline use, and independence from external services.

## D-003 — Text-only core first
- **Status:** Accepted
- **Decision:** Build the core with a text interface first on PC; add voice only after the tool-call loop and plugin boundary are reliable.
- **Why:** Deterministic testing, faster iteration, fewer moving parts in the first vertical slice.

## D-004 — First MCP plugins: timers and notes
- **Status:** Accepted
- **Decision:** The first two capabilities are `timers` (create/list/get/cancel via Sailfish timed) and `notes` (plain `.txt` files: list/search/get/create/append; no delete in v1). System notifications are not part of the MVP.
- **Why:** Both are local, low-risk, useful, and easy to demonstrate on PC and phone.

## D-005 — WASM primary, native binaries fallback
- **Status:** Accepted
- **Decision:** Community MCP plugins are written in statically typed Rust and compiled to WebAssembly as the primary format: one artifact works on all host architectures, runs sandboxed, and accesses the OS only through host capabilities. Native per-architecture binaries are an optional fallback.
- **Why:** Avoids the multi-architecture packaging problem; improves sandboxing and permission enforcement.
- **Consequence:** WASM plugins cannot call arbitrary OS/shell/network APIs; missing capabilities must be added to the host intentionally.

## D-006 — Manifest declares runtime and architecture support
- **Status:** Accepted
- **Decision:** Every plugin package has a manifest declaring contract version, runtime (`wasm`/`native`), entry point or per-arch binaries, supported architectures, and permissions. The host checks compatibility before install/load and gives a clear error.
- **Why:** Users must know whether a plugin works on their device; native fallback must not fail cryptically.

## D-007 — Strict contract core, extensible edges
- **Status:** Accepted
- **Decision:** Shared MCP contract is strict (manifest, naming, shared arguments, error/result envelopes, permissions, annotations, versioning). Domain-specific resources/fields and additive growth are allowed within the contract.
- **Why:** The model must see a consistent tool vocabulary across community MCPs, while the ecosystem must still be able to grow.

## D-008 — Tool naming and vocabulary
- **Status:** Accepted (v0.1)
- **Decision:** Tool names are `<resource>_<verb>` where `<resource>` is the plugin manifest id. Standard verbs v0.1: `help`, `list`, `get`, `search`, `create`, `update`, `append`, `delete`, `cancel`, `send`. New verbs require a contract revision.
- **Why:** Predictable names/tool calls for local models and simpler validation.

## D-009 — MCP validates calls; host enforces policy
- **Status:** Accepted
- **Decision:** The MCP plugin validates argument shapes, semantics, and preconditions before any side effect, returning structured errors. The host/core enforces permissions, confirmations, and limits; the LLM is never trusted to validate or authorize.
- **Why:** Small local models produce malformed or guessing calls; errors must be deterministic and recoverable.

## D-010 — Confirmations are risk-based, not blanket
- **Status:** Accepted
- **Decision:** Not every MCP or tool requires a confirmation. Read-only calls need none; routine writes are allowed under a granted capability without a per-call prompt by default; destructive/external/irreversible actions require confirmation; persistent permission grants, revocations, and plugin installation are host-UI-only. Voice may confirm low/medium-risk actions if policy requires, but never grants permissions or approves destructive actions.
- **Why:** Avoid confirmation fatigue while keeping meaningful safety gates.

## D-011 — `mcp-lint` as contract compiler
- **Status:** Accepted
- **Decision:** Build `mcp-lint` as a strict validator/generator, analogous to the `.qui` compiler: naming/schema/manifest/permission/annotation checks, hard errors vs style warnings, and generation of typed glue and documentation.
- **Why:** Community plugins need a single enforceable contract and good diagnostics.

## D-012 — Documentation generated from Rust source
- **Status:** Accepted
- **Decision:** Tool docs are generated from Rust doc comments, derived JSON Schemas, examples, and error definitions. Each plugin exposes a standard `<resource>_help` tool (read-only, generated payload) for detailed on-demand usage docs; `mcp-lint docs` emits Markdown for developers.
- **Why:** Avoids docs drifting from code; keeps `tools/list` descriptions concise while giving the LLM an on-demand help path (`email_help`, etc.).

## D-013 — Permission grant UX
- **Status:** Accepted
- **Decision:** Installing a plugin and granting/revoking its capabilities happens through a trusted host permission sheet, only while the device is unlocked. Plugins declare permissions from a known host capability list; the LLM cannot change permissions.
- **Why:** Voice and model output are not authentication and can be spoofed or prompt-injected.

## D-014 — PC-first prototype
- **Status:** Accepted
- **Decision:** Prototype the core and plugins on PC with Rust; keep host capabilities abstract so phone-specific backends (timed, Sailfish filesystem paths) plug in later.
- **Why:** Faster iteration and testability; Rust/WASM runs the same on PC and Sailfish.

## D-015 — WASM runtime candidate
- **Status:** Proposed
- **Decision:** Evaluate `wasmi` as the embedded WASM runtime for its small footprint, pure-Rust portability, and suitability for low-frequency tool calls; compare with `wasmtime` if needed.
- **Why:** Runtime must build and run on Sailfish aarch64 (and ideally armv7hl) without heavy dependencies.

## D-016 — Architecture inspirations
- **Status:** Accepted (reference)
- **Decision:** Use Home Assistant Assist (pipeline, tool registry, explicit exposure, MCP), Rhasspy/Wyoming (replaceable local voice services), and OpenVoiceOS/Mycroft (community plugin lifecycle lessons) as references. Do not copy their full complexity.
- **Why:** Proven concepts without inheriting a large platform.

## D-017 — Incremental contract versioning with multi-version host support
- **Status:** Accepted
- **Decision:** Version the MCP contract incrementally (`0.1`, `0.2`, `0.3`, …). A plugin declares one exact contract version in its manifest. The host keeps validators/adapters for all active contract versions and supports them concurrently, so old plugins continue working while new plugins target newer versions. Frozen specs are snapshotted under `docs/contracts/<version>.md`. Removing a version requires explicit deprecation, an announced support window, and a migration path.
- **Why:** Community plugins must not break every time the contract grows; new features and old packages need to coexist.

## D-018 — MCP role and transport boundary
- **Status:** Accepted
- **Decision:** The assistant core is the MCP host. Tool discovery/calls follow MCP tool concepts (`tools/list`, `tools/call`, JSON Schema, annotations, structured content). WASM plugins implement that interface through the Rust SDK/host ABI rather than necessarily running as separate JSON-RPC stdio servers; native fallback plugins may use standard stdio MCP transport. The core sees one uniform plugin interface regardless of runtime.
- **Why:** Keeps MCP compatibility and a single tool model without pretending an in-process WASM module is a network server.

## D-019 — Defense in depth and untrusted inputs
- **Status:** Accepted
- **Decision:** Treat LLM output, tool results (notes/email/calendar text), and community plugins as untrusted. The host capability layer re-validates arguments and boundaries independently of plugin validation. Tool output cannot grant permissions or bypass confirmation. Native fallback plugins are marked as having weaker isolation than WASM plugins.
- **Why:** MCP validation protects tool ergonomics; only host-side policy/sandboxing protects the user.

## D-020 — `mcp-lint` conformance badge on plugin install
- **Status:** Accepted
- **Decision:** Before enabling a downloaded/plugged-in MCP package, the host runs the `mcp-lint` contract checks locally and shows a conformance badge derived from that package (e.g. `mcp-lint ✓ · contract 0.1 · WASM (all architectures)`), separate from device-architecture compatibility and security warnings. Failed packages show diagnostics and are disabled/refused. The badge is computed from package contents/hash, never self-asserted, and certifies contract conformance only — not a security audit or trustworthiness.
- **Why:** Users can see whether a community plugin is well-formed and compatible for a given contract version before granting anything; keeping it clearly separate from permission/risk prompts avoids “lint passed = safe” confusion.

## D-021 — Reference plugins run in-process during Stage 1
- **Status:** Accepted (prototype detail)
- **Decision:** The first `timers` and `notes` plugins are implemented as in-process Rust plugins implementing the same `Plugin` trait that a future WASM/native host adapter will use. Their generated metadata declares the target `wasm` runtime so contract/lint tooling is exercised now; the actual WASM loader/ABI and artifact packaging come in Stage 2. `tools/list` metadata is the same in both cases.
- **Why:** Gets the text-only core, contract, policy, and reference capabilities testable on PC before investing in the WASM runtime integration.

## D-022 — Local OpenAI-compatible HTTP adapter as first real LLM backend
- **Status:** Accepted
- **Decision:** Add an adapter for local OpenAI-compatible `/v1/chat/completions` servers with tool-calling support (e.g. llama.cpp server / local Ollama-compatible endpoint). It accepts only loopback plain HTTP endpoints (`127.0.0.1`, `localhost`, `[::1]`) to preserve the fully-local rule by construction. It sends the full transcript and tool schemas as function tools, maps the first returned tool call to `ModelAction::CallTool`, and passes malformed tool-argument JSON through as a string so the plugin rejects it with a structured error and the model can retry.
- **Why:** Allows real local-model testing on PC without committing to an embedded runtime yet; the `Model` trait keeps the adapter replaceable.

## D-023 — WASM runtime prototype based on `wasmi` with ABI v0
- **Status:** Accepted (prototype)
- **Decision:** Use `wasmi` as the embedded WASM interpreter for the first plugin runtime prototype (`crates/assistant-wasm`). ABI v0 loads a module with exported `memory`, `alloc`, `dealloc`, `call_tool`; requests/responses are JSON over linear memory; fuel metering is enabled per tool call; no host imports are allowed yet. Package metadata is validated with the same contract validator before loading. The ABI is documented in `docs/WASM_ABI.md`.
- **Why:** Proves sandboxed plugin loading, dispatch, ToolResult validation, bounds checks and runaway-loop protection early while keeping the runtime pure-Rust/portable. Host capability imports and a Rust SDK are the next ABI revision.

## D-024 — Embedded LLM inference deferred until after the PC/plugin prototype
- **Status:** Accepted
- **Decision:** For now local models run in an external local OpenAI-compatible server (llama.cpp server / Ollama-compatible) reached over loopback HTTP. Embedded inference (`llama-cpp-2` bindings or pure-Rust `candle`, evaluated for PC and Sailfish aarch64) is a separate Stage 3 milestone behind the existing `Model` trait.
- **Why:** Keeps PC prototyping fast and model-agnostic; the adapter boundary means an embedded backend can be added later without touching plugins or policy code.

## D-025 — Shared host capabilities crate and WASM capability import
- **Status:** Accepted
- **Decision:** Move timer/notes implementations into `assistant-capabilities` (`TimerStore`, `NotesStore`, `HostCapabilities`), shared by built-in plugins and the WASM host bridge. WASM modules access them through imported `sailfish.capability(req_ptr, req_len, out_ptr, out_cap) -> i32` using JSON request/response with `ToolResult` envelopes. The host enforces effective granted permissions (via `Plugin::set_granted_permissions` called by the registry), requires a minimum output buffer before write capabilities, and returns structured `permission_denied`/`not_found` results. Built-in plugin behavior and the public metadata schemas are unchanged.
- **Why:** One implementation of OS capabilities, real sandboxed plugin access to timers/notes, defense-in-depth permission enforcement, and no behavior drift between built-in and WASM plugins.

## D-026 — WASM SDK and package directory layout
- **Status:** Accepted
- **Decision:** Provide `assistant-wasm-sdk` with an `export_plugin!(handler)` macro (generates `alloc`/`dealloc`/`call_tool` exports), `host::call`/`call_with_capacity` capability helper, and contract re-exports. A real example package lives under `examples/wasm-example-plugin` (`package/{mcp.toml,metadata.json,example_plugin.wasm}`) and is built by `build_package.sh`. `mcp-lint` accepts a package directory: it parses `mcp.toml`, checks equality with `metadata.json`'s manifest, and verifies declared artifact paths exist inside the package (WASM entry or native bins). Default per-call WASM fuel is raised to 10,000,000 to allow generated help/docs while still trapping runaway loops.
- **Why:** Makes community plugin development practical in Rust without hand-writing ABI exports, gives `mcp-lint` a real package-install unit, and proves the full WASM capability path end-to-end with a compiled artifact.

## D-027 — Shared package inspection and CLI install flow
- **Status:** Accepted
- **Decision:** Package inspection lives in `assistant-contract::package` and is shared by `mcp-lint` and the host/CLI: it loads `mcp.toml` + `metadata.json` + artifacts, runs the contract validator, checks artifact presence/safety, computes a deterministic SHA-256 package hash, checks architecture compatibility, and formats the host badge. `mcp-lint check --format json` exposes hash/arch/badge. `assistant-cli` accepts repeatable `--install-package <dir>`: it prints the badge/diagnostics/hash, refuses invalid/incompatible packages, prompts per requested permission (or grants all with `--yes`), loads a `WasmPlugin` with shared `HostCapabilities`, and registers it with the granted permission subset.
- **Why:** One implementation of validation/badge semantics for linter and host; downloaded packages are inspected before enable, permissions are explicit, and the install flow is testable end-to-end without duplicating logic.
- **Not yet:** native fallback installation, persistent install registry on disk, GUI permission sheet.

## D-028 — Shared capability state and session persistence
- **Status:** Accepted
- **Decision:** `HostCapabilities` stores `Arc<Mutex<TimerStore>>` and `Arc<Mutex<NotesStore>>`. Built-in `TimersPlugin`/`NotesPlugin` can be constructed from those same shared stores (`from_store`), so built-ins and the WASM capability bridge operate on identical state. `Core::with_persistence(dir)` loads/stores `transcript.json` and `audit.json` atomically; successful turns persist automatically. `assistant-cli --state-dir <dir>` enables persistence. Added an explicit prompt-injection regression test: malicious text in tool output followed by a dangerous tool proposal still requires confirmation and denial blocks execution.
- **Why:** Avoids split-brain state between built-ins and sandboxed plugins, keeps conversation/audit history across CLI runs, and locks in the trust-boundary behavior with a test.

## D-029 — Native fallback plugin loader
- **Status:** Accepted (prototype)
- **Decision:** `assistant-native` implements the native fallback as a per-call child process speaking one JSON request on stdin and one `ToolResult` JSON envelope on stdout; exit 0 means stdout is authoritative, non-zero/timeout is a structured failure. Response size limit 4 MiB, default 10 s timeout with process kill. Manifest `bins[host_arch]` selects the executable; missing arch/artifact is rejected. Native plugins are explicitly unsandboxed; tool permissions and risk confirmation still gate calls centrally. Added `examples/native-example-plugin` (`x86_64`) and native install support in `assistant-cli`.
- **Why:** Completes the native fallback path for integrations WASM capabilities cannot cover, while keeping the protocol small, documented (`docs/NATIVE_PLUGIN_ABI.md`) and clearly separated from WASM sandboxing.

## D-030 — Persistent package registry and grants
- **Status:** Accepted
- **Decision:** `assistant-contract::package::InstallRegistry` stores installed package records (`id`, `version`, `contract`, `runtime`, canonical path, SHA-256 package hash, granted permissions) in `--state-dir/packages.json`. CLI installs upsert records; later runs re-inspect the package, require the same package hash, filter grants to still-valid manifest permissions, and register the plugin without prompting. `--list-packages` and `--uninstall-package <id>` manage records. Hash mismatch or invalid package is skipped with a warning until reinstalled.
- **Why:** Completed installs survive restarts and cannot silently change contents or gain permissions; package management is available headlessly before any GUI exists.
- **Not yet:** per-package update flow/re-prompt on hash change, GUI permission sheet.

## D-031 — Proc-macro plugin authoring SDK
- **Status:** Accepted
- **Decision:** Add `assistant-wasm-sdk-macros` with `#[assistant_plugin(...)]` on an inline module containing `#[tool(...)]` handler functions. The macro generates metadata (manifest, strict schemas, risk/annotations, auto `<id>_help`), a dispatcher, and WASM exports; handlers are typed `fn(args: T) -> ToolResult` with `T: DeserializeOwned + JsonSchema`. Tool `description` can come from doc comments; manifest attributes (`id`, `name`, `version`, `description`, `license`, `entry`, `contract`, `architectures`, `permissions`) and tool attributes (`name`, `description`, `risk`, `permissions`, `read_only`, `destructive`, `idempotent`, `open_world`) are parsed strictly. The example WASM plugin was rewritten to use the macro; lower-level `export_plugin!`/`host` helpers remain available.
- **Why:** Removes manual metadata/dispatch boilerplate, keeps generated docs/schemas derived from Rust source, and makes community plugin authoring much simpler.

## D-032 — Multi-version contract registry and frozen v0.1 snapshot
- **Status:** Accepted
- **Decision:** Validation is dispatched through `ContractRegistry` (`BTreeMap<&'static str, ContractValidator>`). `default_contract_registry()` registers `0.1`; future versions are added as separate validators and old versions stay registered. Unknown package versions fail with `unsupported_contract`; unsupported requested target versions add `unsupported_target_contract` while still reporting package-level mismatches. `inspect_package_with_registry` allows host/linter/tests to pass an explicit registry. The v0.1 specification is frozen at `docs/contracts/0.1.md` (with implementation appendix: permissions, manifest fields, error codes, capability names).
- **Why:** Makes incremental contract versioning real in code rather than only policy text; future 0.2/0.3 plugins can coexist with 0.1 packages without breaking old ones.

## D-033 — Timer backend abstraction and Sailfish `timed` backend
- **Status:** Accepted
- **Decision:** `TimerStore` delegates to a `TimerBackend` trait. `MemoryTimerBackend` remains the PC default; `TimedBackend` uses `timedclient-qt5` via an injectable `CommandRunner`. Create uses `-b'TITLE=Dismiss' -e'APPLICATION=<app>;TITLE=<title>;ticker=<sec>'` and parses `cookie is <N>`; ids are `timed:<cookie>`; list/get parse `--info` blocks filtered by `APPLICATION`; cancel uses `-c<cookie>` and checks `deleted = true`. Titles containing `;`, `'`, or control characters are rejected. CLI flags: `--timer-backend memory|timed`, `--timed-app-id <id>` (default `sailfish_assistant`). Verified live on Xperia 10 IV (create/list/cancel, no leftover timed events).
- **Why:** Sailfish needs real OS alarms/timers while PC tests stay deterministic; injectable runner gives fast unit tests and the live phone check confirms command/protocol compatibility.

## D-034 — Embedded llama.cpp backend behind optional feature
- **Status:** Accepted (PC prototype)
- **Decision:** Add `assistant_llm::embedded::EmbeddedLlamaModel` behind the optional `embedded-llama` feature using `llama-cpp-2` (bindings to llama.cpp). Default workspace builds stay light; `assistant-cli` exposes it via `--llama-model <gguf> --llama-n-ctx --llama-max-tokens --llama-threads` when built with `--features embedded-llama`. It uses the GGUF model's chat template (ChatML fallback), a strict JSON action protocol (`tool_call`/`reply`), greedy sampling, and per-call contexts. Tested on PC with `Qwen2.5-0.5B-Instruct Q4_K_M` (491 MB); debug build created a timer through the tool loop. Small-model quality/tuning remains open; the Sailfish RPM does not yet include the embedded feature.
- **Why:** Provides the Rust-library inference path alongside the external local HTTP server adapter, without forcing a C++/CMake dependency on all builds or breaking the `Model` abstraction.

## D-035 — Sailfish headless RPM packaging
- **Status:** Accepted
- **Decision:** `mbuild.sh` + `rpm/sailfish-assistant.spec` build an aarch64 RPM with the sailo-rs Sailfish 5.2.0.15 Docker image, installing `/usr/bin/sailfish-assistant` and docs. Release grows per build. Verified by installing/extracting the binary on Xperia 10 IV and exercising timed backend, notes, and WASM package install; full instructions in `docs/SAILFISH.md`.
- **Why:** Makes the non-GUI assistant runnable and testable on real Sailfish hardware without waiting for a GUI app shell.

## D-036 — Typed contract names and protocol constants
- **Status:** Accepted
- **Decision:** Replace raw string matches and protocol field keys with typed values centrally: `Permission`, `Verb` and `Capability` enums in `assistant-contract::names` (with `as_str`/`parse`/serde round-trip tests and capability→permission mapping), `BuiltinTool` enum in `assistant-plugins`, `TimerBackendArg`/`TimerBackendKind` enums in the CLI (clap `ValueEnum`), `OutputFormat` enum in `mcp-lint`, shared `protocol` field constants for plugin request envelopes, and local constants for Sailfish timed output, embedded action JSON keys and OpenAI response fields. Validation uses `Verb` for tool-name checks instead of suffix literals.
- **Why:** Makes the Rust compiler enforce exhaustiveness and catches typos in contract/protocol names at compile time; round-trip tests keep `as_str`/`parse`/serde in sync. Building the WASM target caught a shadowed host import (`capability` parameter vs extern fn) that host-only checks missed.

## D-037 — Notes MCP plugin uses Jolla Notes SQLite database only
- **Status:** Accepted
- **Decision:** Replace the plain-text file notes backend with a Sailfish Jolla Notes backend. The notes plugin (`notes` id, same `notes_*` tool names) now reads/writes the Jolla Notes QML LocalStorage SQLite database at `<HOME>/.local/share/com.jolla/notes/QML/OfflineStorage/Databases/8b63c31a7656301b3f7bcbbfef8a2b6f.sqlite` (the hash is `MD5("silicanotes")`), overridable with `--notes-db <path>`. Schema is the app's `notes(pagenr INTEGER, color TEXT, body TEXT)` table. If the DB is missing, the backend creates it plus the matching `.ini` metadata (`Version=3`); existing DBs are validated before use. `notes_create` takes only `body` (Jolla Notes has no title; first line is used as display title), inserts at `pagenr=1` like the app and shifts existing pages, and cycles the app's 9-color palette. `notes_append` updates only `body` and preserves `pagenr`/`color`. IDs are numeric SQLite rowids. SQLite busy timeout is 5 seconds; the bundled SQLite (`rusqlite` `bundled`) avoids extra phone runtime dependencies.
- **Why:** The user's real notes already live in Jolla Notes (29 notes on the test phone); a separate `.txt` store would make the assistant unable to read or add real notes. Using the app's schema and page/color rules keeps both apps interoperable; testing on a copied DB verified existing notes are preserved, and a live read-only check verified the real DB remains unchanged.

## D-038 — Sailfish Silica GUI app and icon packaging
- **Status:** Accepted
- **Decision:** Add a standalone `gui/` workspace crate (`harbour-sailfish-assistant`) using the vendored Sailfish `qmetaobject-sfos-rs` + `sailors` stack, with QML/Silica pages under `qml/` (chat, model settings, about, cover). `AppBridge` owns the Rust `Core`, registers built-in `timers` (Sailfish `TimedBackend`) and `notes` (Jolla Notes SQLite), loads persisted installed packages, and supports dev commands plus a configurable loopback OpenAI-compatible server or optional embedded GGUF. The existing `sailfish-assistant` RPM now ships both `sailfish-assistant` CLI and `harbour-sailfish-assistant` GUI, desktop entry, QML, and icons.
- **Why:** The user expects a real launcher application with its icon; keeping the GUI in a separate Cargo workspace avoids needing Qt on the host while the single RPM keeps one install/update path and shared core/plugin code.

## D-039 — Launcher icon generator
- **Status:** Accepted
- **Decision:** `tools/gen-icon.py` generates the 86/108/128/172 px launcher icons and SVG using the shared standard Sailfish leaf silhouette, a random gradient palette chosen per build (random seed unless `--seed` is given), and a white AI spark (large four-point sparkle + small companion sparkle) glyph. `mbuild.sh` runs it before every build; `--no-icon` skips regeneration. The app is named/iconed `harbour-sailfish-assistant` in the desktop entry and hicolor icon theme.
- **Why:** Matches the user's requested visual identity and keeps the icon fresh per build while preserving the standard Sailfish shape.

## D-040 — Launch GUI through Sailfish generic booster
- **Status:** Accepted
- **Decision:** `harbour-sailfish-assistant.desktop` sets `X-Nemo-Application-Type=generic` and `X-Nemo-Single-Instance=yes` with `Exec=harbour-sailfish-assistant`. The GUI binary keeps the `main` export and `RUSTFLAGS` dynamic-symbol linker flags needed by the launcher stack, but is launched through `booster-generic` rather than `booster-silica-qt5`.
- **Why:** On the Xperia 10 IV / SFOS 5.2.0.23 test phone, `invoker --type=silica-qt5` consistently segfaulted the full Rust/Qt binary after QML construction (glibc `getpwuid_r`/EGL path with corrupt stack), including when bridge work was isolated or skipped. The same binary launched directly or via `invoker --type=generic` runs reliably, renders the real Silica UI, initializes timers/notes/packages, and is registered as the topmost window. Generic application type is a standard Sailfish desktop-entry declaration (used by other third-party apps on the device), so no launcher behavior is lost.

## D-041 — Downloadable model catalog with on-device inference and voice
- **Status:** Accepted; deterministic `IntentModel` routing superseded by D-043, restored as explicit fast path by D-044
- **Decision:** Replace the developer-facing server URL/port model form with a user-facing **Models & voice** page backed by `assistant-models::CATALOG` (curated, pinned Hugging Face URLs). The catalog lists on-device assistant models, Whisper speech-recognition models, and Piper speech voices. Downloads use system `curl` in background threads with progress/cancel, store files under `~/.local/share/sailfish-assistant/models/<id>/`, and reuse existing read-only models from `harbour-opencode` (same filename or known shared mapping). No raw server URL, port, or GGUF path is shown in the UI.
- **On-device LLM:** Add `assistant-llm` feature `candle` using pure-Rust `candle-core`/`candle-transformers` + GGUF tokenizer, greedy JSON-action generation for Qwen2/Llama architectures, run in a background bridge worker so the UI stays responsive. `IntentModel` runs `assistant-intents` before the LLM so simple timer/note commands work reliably in Russian and English even with no model or a weak 0.5B model.
- **Voice:** Add `assistant-voice` (parec recording → 16 kHz WAV, `whisper-cli` with FUTO `--audio-ctx` patch, `piper` synthesis), bundle helper binaries under `/usr/libexec/harbour-sailfish-assistant`, and expose hold-to-talk recording + speaker buttons/auto-speak in the GUI. Voice models use the same catalog/downloader with shared read-only lookup.
- **Why:** The previous app leaked backend plumbing into settings and silently ran only an English dev stub; the user's Russian timer requests failed. A curated download list gives one-tap setup, offline privacy, and a direct path from download to use while reusing the proven STT/TTS/model-download patterns from the existing Sailfish apps.
- **Superseded in part (D-043, restored D-044):** `assistant-intents`/`IntentModel` deterministic routing was removed in D-043, then restored in D-044 as an explicit, documented and tested command fast path alongside the model. On-device model catalog, candle runtime, and voice remain accepted.

## D-042 — Actionable tool-call errors and deterministic note fallbacks
- **Status:** Actionable errors kept; deterministic note fallbacks restored as part of explicit fast path by D-044
- **Decision:** Host tool-call errors should be clear, human- and model-readable, and actionable: state what went wrong and, when known, how to fix it; an unknown-tool error lists available tool names and tells the model to use a listed tool or explain the unsupported action rather than inventing a tool. `PluginRegistry::call` and `Core::dispatch_tool` implement this host behaviour, and the model prompt tells the LLM not to invent tool names and to retry only when the error permits it. **Correction:** actionable error wording is host implementation policy for now, not an edit to frozen contract v0.1. The earlier change that edited `docs/contracts/0.1.md` in place was reverted (frozen snapshots are immutable per D-017/D-032); if made normative it goes into contract 0.2.
- **Deterministic fallbacks:** `assistant-intents` now recognizes read-latest-note phrasings broadly by stems (including «Прочитаем мне последнюю заметку»), reads the newest note via `notes_list` → `notes_get` in `IntentModel`, and answers note-delete requests locally with a clear “deleting notes is not supported yet; I can create/append/search/read” explanation instead of sending them to the slow model. These paths avoid the on-device LLM for common actions; free-form requests still use the local candle model, whose speed on the phone is a separate runtime/design optimization target.
- **Why:** A user read-note request fell through a narrow exact-phrase check into the slow 0.5B LLM and produced a hallucinated answer; a delete-notes request called the nonexistent `notes_delete` and only received a bare `unknown tool` string, leading the model to give a poor generic apology. Actionable errors fix the tool boundary; the deterministic routing part was later rejected as architecture drift (D-043) because phrase lists cannot cover natural language and created two competing controllers.

## D-043 — Model- and MCP-driven interaction; no hardcoded phrase routing
- **Status:** Superseded in part by D-044 (explicit deterministic command fast path restored; model-facing tool catalog, generated help and actionable errors remain accepted)
- **Decision:** Natural-language understanding is owned by the selected LLM through the documented loop: `User → Core → Model (given the tool catalog) → proposed tool call/reply → Core policy/validation → MCP plugin → ToolResult → model → user`. No hidden keyword/phrase parser or deterministic router may sit in front of or beside the model to approximate natural-language flow. `assistant-intents` and `IntentModel` are removed from the runtime; `DevModel`/`DemoModel`-style scripted models are test/demo fixtures only (`assistant-cli --demo`), never a user-facing fallback. If no assistant model is loaded, the GUI states that and points to Models & voice. `notes_delete` remains absent in v1; the model learns this from the actual tool list/help and reacts to the actionable unknown-tool error rather than a hardcoded phrase rule.
- **Model-facing MCP interface:** Core passes every registered tool with its resource id, flat MCP name `<resource>_<verb>`, description, and strict JSON Schema. Model adapters render the catalog grouped by resource (`resource → tools → arguments`, the visible tree) and include rules to call `<resource>_help` whenever unsure. Weak-model protocol variants such as MCP-style `{"tool":"<name>","arguments":{...}}` are accepted alongside the canonical JSON action shape; invalid arguments still go through strict schema validation. `<resource>_help` is generated from metadata/schema and provides per-tool descriptions, argument summaries (required/optional, types, constraints, field docs), an example argument object, the full JSON Schema, and error/recovery guidance; filtering to an unknown tool returns a structured actionable error listing available tools. Help Markdown is unwrapped from JSON in model context so a small model can read it.
- **Actionable MCP errors:** Every tool misuse produces the contract error envelope with `code`, `message`, `field` when identifiable, `retryable`, and a concrete `Hint:` describing how to recover. `parse_tool_args` validates arguments against the strict schema before deserialization (non-object, unknown field with allowed list, missing required field with description, wrong type, enum/minimum/minLength) and names the calling tool/help tool. Plugins list their available tools on unknown tool calls. Host/Core unknown-tool errors list tools grouped by resource and tell the model to use `<resource>_help` or explain the action is unsupported without inventing tools. Permission and confirmation failures tell the model not to retry and what to tell the user. Capability/semantic errors include field-specific hints (lookup ids via list/search, valid ranges, shorten oversized body, etc.). Frozen `docs/contracts/0.1.md` is not edited; actionable error wording remains host implementation policy to be made normative in contract 0.2 if adopted.
- **Why:** Keyword rules and staged fallbacks are brittle, miss natural phrasings, hide model/runtime quality problems, and create two competing controllers that drift from ARCHITECTURE. A limited-capability LLM can only act reliably if the interface is explicit (tool catalog + schemas + on-demand help) and errors teach recovery. This keeps the design strict: the LLM proposes, Core/plugins validate and explain, and policy still decides.

## D-044 — Explicit deterministic command fast path restored alongside the LLM
- **Status:** Superseded by D-046 (shared Rust rule engine replaces assistant-intents/IntentModel)
- **Decision:** Restore `assistant-intents` + `IntentModel` as a **documented, explicit, first-class fast path** in the GUI for supported commands in Russian/English: timer create/list/get/cancel/help, note create/append/list/search/get/help, read-latest-note, deterministic unsupported-note-delete reply, and quick local time/date queries. Recognized commands still go through Core's normal policy/validation and real MCP tools; only free-form requests are delegated to the selected on-device LLM. With no model loaded, supported commands still work and free-form gets an explicit no-model reply (the `DevModel` compact-command fallback remains for offline dev use; `assistant-cli --demo` remains an explicit fixture).
- **Why:** The model-only experiment failed on the Xperia 10 IV: Qwen2.5 0.5B took ~80 s for one compacted prompt and ~220 s in the user's log, chose the wrong tool and invented arguments, ignored clear MCP error hints, and answered Greek due to earlier STT-poisoned history. A programmed command layer gives immediate, predictable, offline behavior for the commands users actually rely on, while LLM/MCP still handle open-ended requests and validation. The D-043 model-facing interface (resource-grouped tool catalog, generated `<resource>_help`, schema-aware field/hint errors) remains intact for free-form turns.
- **Trade-off:** Coverage is finite and defined by explicit intents/tests (not universal natural language); new commands require adding an intent. This is intentionally visible in project docs rather than pretending to be general NLU. Free-form LLM quality/latency remains a separate benchmark/model task; future replacement of the hand-written matcher with a grammar/intent engine or constrained decoding can keep the same explicit boundary.
- **Prompt visibility:** `docs/LLM_PROMPT.md` records the exact ChatML system prompt/tool catalog and per-turn wrapper shown to the LLM for free-form requests.

## D-045 — English-only command PoC and live Extensions catalog
- **Status:** Superseded by D-046 for the GUI PoC (English-only scope and Extensions catalog retained)
- **Decision:** Scope the first working PoC to English only (English deterministic command grammar, English recognition default, English replies; other languages deferred). Keep the programmable fast path primary (D-044) and extend the GUI with a pull-down **Extensions** page showing all loaded MCP plugins/tools discovered from `PluginRegistry` (built-ins + installed packages in `packages.json`). Every loaded plugin's tools still feed the optional LLM catalog/`<resource>_help` automatically for free-form requests, but no prompt generation is required when no LLM is used.
- **Bug fix:** Word-boundary matching for read-last-note (`bread` must not match `read`), check explicit create intent before read-last-note, and support article variants (`write a note to ...`, `write the note ...`, `create a note ...`). Missing article variants and substring matching caused note-creation commands to read existing notes instead of creating new ones.
- **Library evaluation (for the grammar path):** Hassil (Home Assistant Intent Language) is the closest fit for declarative English intent/slot templates and dynamic per-plugin sentences; Duckling Rust crate fits duration/date/number slot extraction; Vosk grammar/PocketSphinx JSGF fit constrained command ASR but not arbitrary note bodies; Speech-to-Phrase (OHF-Voice) is active but limited to fixed phrases/wildcards and heavier NeMo stack; voice2json/Rhasspy and Snips NLU are archived/stale and only references. Next PoC step: consider replacing the hand-written English matcher with declarative templates (Hassil-style) plus Duckling for durations, while keeping Whisper (English) for STT.

## D-046 — Shared Rust rule parser + extension rules/WASM actions; LLM/MCP removed from PoC app
- **Status:** Accepted; extension packaging/uniformity superseded in part by D-047
- **Decision:** Release 64 replaces the app's LLM/MCP path with one shared Rust command-rule engine (`assistant-extensions`) compiled into the assistant app. Extensions are directories under `~/.local/share/sailfish-assistant/extensions/<id>/` providing declarative English `commands.en.toml` rules and optionally a sandboxed WASM action binary (`extension.wasm`) with its ABI. Built-in `core-en` rules are embedded in the app for timers, notes, time/date and unsupported delete replies. The rule engine matches all loaded rules in one pass (specificity + order), binds typed slots (`word`, `rest`, `number`, `duration`), validates arguments via strict types, invokes built-in actions or WASM actions, and renders deterministic replies. The GUI no longer links or loads `assistant-llm`/candle, `assistant-core` model loop, `assistant-plugins`/Registry, `assistant-wasm` MCP runtime, `assistant-intents`, or `assistant-native`; the app binary shrinks (~28 MB → ~25 MB RPM) and needs no prompt generation. Legacy crates remain in the workspace for future/optional use/CLI experiments, but are not part of the PoC app. Example `examples/wasm-extension-example` shows rules + WASM action (`say hello to Alice` → `Hello, Alice!`). Extensions page lists loaded rules/extensions and command patterns. English-only still; Whisper is the STT and Piper TTS remains.
- **Why:** User experience: phone CPU cannot run the local LLM fast/reliably (80–220 s turns, wrong tool calls); MCP protocol itself added no compute savings. A single native Rust parser is microseconds, deterministic, offline, user-extensible via data rules, and optional WASM actions provide capability extension with sandboxed fuel/limits. Passwords/permissions/audit can later be reattached to the simpler action ABI; no host capability imports available in PoC yet.

## D-047 — Uniform extensions + install/delete controls
- **Status:** Accepted
- **Decision:** Every extension (including the bundled English command set) is a normal directory package under `~/.local/share/sailfish-assistant/extensions/<id>/` with `extension.toml`, optional `commands.en.toml`, and optional `extension.wasm`. On first launch the app seeds `core-en` from embedded files into that directory and writes a marker; after that it is indistinguishable in storage/API/UI from downloaded extensions and can be deleted (marker prevents re-seeding). Extensions page lists all uniformly (runtime/actions/commands/errors) and provides Delete per extension plus Install from local path, downloaded `.zip`/`.tar.gz`, or `http(s)` URL (downloaded via `curl`, extracted via `unzip`/`tar`, validated before atomic install, then runtime reloaded). Install/delete run off the UI thread where needed with a notice/status property.
- **Why:** User wants pluggable extensions that are all equal and manageable on-device; seeding built-in as a package removes special cases, makes deletion/install uniform, and lets third-party packages ship both rules and optional WASM actions without app updates.

## D-048 — Separate built-in extensions + options drawer below prompt panel
- **Status:** Accepted
- **Decision:** Split the monolithic seeded `core-en` extension into three uniform built-in extension packages matching the design: `timers` (create/list/cancel/get, 5 rules), `notes` (create/list/search/get/read-latest/unsupported-delete, 6 rules), and `time` (time/date questions, 2 rules). On upgrade, remove legacy `core-en` dir + marker and seed the three packages once, then never re-seed deleted ones. Main chat options menu moves off the page/content pulley menu into a bottom drawer directly under the prompt input panel: a small draggable/tappable “Options” handle under the input expands upward (pushing input panel/list up) to reveal Extensions, Models & voice, About, New chat.
- **Why:** User expects built-in extensions in the same design units as downloaded ones (timers, notes, time) rather than one monolith, and wants the pull-up options menu under the prompt input panel for easier reachability.
## D-049 — Scored approximate rule matching + notes append/extend grammar
- **Status:** Accepted
- **Decision:** Keep exact template matching as the first pass, then add a conservative best-fit fallback in `assistant-extensions`: rules compile to an NFA/DP graph and are scored by literal coverage with token penalties (`extra` 0.5, filler 0.25, missing literal 1.0, typo/stem/homophone partial credit), threshold 76% confidence, exact wins first, and ambiguous different actions within 4% return no match. Rest slots can appear mid-pattern so `add {body} to note {id}` / `extend note {id} with {body}` capture middle text. Log approximate matches with percentage. Add built-in action `notes_append_latest` and notes rules for append/extend (by id or last note, body before/after anchor, `add into a/the last note`, `extend a/an/the last note with`, line/text forms), read-by-id variants, search aliases with stripped `for/about`, `my` article forms, and marker-generation built-in rule refresh that only updates directories still present (deleted built-ins stay deleted).
- **Why:** ASR output drops/adds fillers/articles, changes plurality and occasionally misrecognizes words (`node` for `note`); requiring 100% exact template token matches caused turns to fall through to “I don't know”. Weighted scoring improves natural phrase tolerance while exact matches and conservative thresholds/ambiguity rejection prevent random text from firing destructive or wrong actions. A graph DP avoids combinatorial optional expansion, keeping fallback lookups fast on the phone.
## D-050 — Clarify missing/ambiguous command arguments instead of showing tool errors
- **Status:** Accepted
- **Context:** On the phone, “Append the note to create application.” matched a notes template with `id="to"` and displayed the raw `notes_append failed: argument id must be a positive numeric Jolla Notes note id. Hint: call notes_list...` message.
- **Decision:** Any matched command whose action fails with `invalid_argument`, `missing_field`, or `not_found` for a missing/invalid/unknown argument becomes a clarification turn, not a technical error reply. The runtime remembers pending clarification state and offers candidates: notes list recent `[id] title` for note id errors, active timers list `[id] title (Ns)` for timer id errors, and prompts for missing body/query/duration/title or any generic field (applies to all built-in and extension templates). The next user reply resolves the pending value: numeric id, unique phrase search over note bodies, `last note`/`last timer`, timer title/id, duration parser, free text for body/query, or raw value for a generic field. Ambiguous phrase matches ask again with the candidate list; `cancel`/`never mind` clears it; a new command abandons the pending clarification and executes normally. Missing values during argument rendering also return a generic clarification instead of leaking an error. Also strips a leading optional `to`/`with` before append bodies (`append last note to buy the milk` appends `buy the milk`, not `to buy the milk`) and salvages an invalid non-stopword id token into the body when clarifying.
- **Why:** The assistant should ask a natural question and let the user select the exact note/timer/value, never expose contract hints or guess a target. Applying the rule generically keeps every present and future template consistent. Approximate matching stayed fast (~0–22 ms turns observed on phone).
## D-051 — Confirmed note deletion with session context; handle last unhandled requests
- **Status:** Accepted
- **Context:** Latest phone transcript ended with unhandled delete requests: `Delay this note.` (ASR for delete) returned unknown; `delete this note.` and `delete last edited note.` returned the old unsupported reply. `append the note with the pick up the keys.` also kept the article `the` in the pending body.
- **Decision:** Add real Jolla Notes deletion (`NotesStore::delete` by rowid) through built-in action `notes_delete`, always gated by explicit yes/no confirmation (`Delete note ID ("title")? Say yes to confirm or no to cancel.`). Rules cover numeric id, `this/current/recent note`, `last edited/changed/updated note`, `last/latest/newest note`, `delete it`, and phrase deletion (`delete note containing/about/with/where it says <phrase>`). Runtime tracks session-local `recent_note_id` (set by create, read/get, append) and `last_edited_note_id` (set by create/append); deleted ids clear matching context. Phrase searches with multiple matches list candidates and ask which note, then confirm; no match replies clearly. `delay` is accepted as an ASR variant of delete because confirmation protects against accidental deletion. Add `append the note with the <body>` grammar to strip the article before the pending append body; append leading `to`/`with` already stripped. No unhandled requests remain from the latest transcript.
- **Why:** The user asked to extend intents for the last unhandled requests. Deletion is destructive, so confirmation and context tracking prevent accidental removal while making `delete this note`, `delete last edited note`, and `Delay this note` resolve naturally. Existing notes stay safe unless the user explicitly confirms after seeing the exact note id/title.
## D-052 — Listen on app open, relative date/time rules, Sailfish Clock timers/alarms
- **Status:** Accepted; listen-on-open removed by D-053
- **Decision:** Add persisted `listen_on_open` (default on; switch in Models & voice plus chat pull-up menu) that starts microphone capture from `AppBridge::init` when a speech-recognition model is available; pressing/releasing the mic button still stops and sends. Add relative date/time rules and pure-Rust calendar/clock parsing in `assistant-extensions/src/datetime.rs`, reusing the existing `parse_number`/`parse_duration` logic: tomorrow/yesterday, day after/before, in/after a week, in a few/a couple months, days/weeks/months/years, ago/from now, next/last units, plus relative time (`in 2 hours`, `30 minutes ago`). Add `wake_up` rules and built-in action `timers_wake` accepting durations (`wake me up in 40 minutes`, `after an hour`, combinations) or clock phrases (`6 am`, `6 pm`, `6 in morning`, `6 in evening`, `6:30 pm`, word numbers, noon/midnight). Durations create countdown timers; clock phrases create one-shot clock alarms for the next occurrence.
- **Sailfish Clock integration:** Change `TimedBackend` to create events in `nemoalarms` format (`type=countdown` + trigger/ticker attrs for timers; `type=clock` + recurrence/singleShot for alarms, matching Nemo.Alarms `AlarmObject.save()` exactly) with an extra lowercase `creator=sailfish_assistant` attribute. Clock app shows them in Timers/Alarms tabs; assistant list/get/cancel filter `APPLICATION=nemoalarms` + creator tag so only its own events are controlled. Added `TimerBackend/TimerStore::create_alarm` (memory fallback countdown). Updated Whisper English prompt vocabulary.
- **Why:** User asked for listen-on-open and broader date/time/alarm phrasing; phone verification showed old `APPLICATION=sailfish_assistant` ticker events never appeared in Sailfish Clock. Matching Clock's own event shape makes assistant timers/alarms first-class in Clock while retaining safe ownership tagging; pure-Rust date math avoids Sailfish's missing `date -d` and keeps command turns fast.
## D-053 — Remove listen on app open; push-to-talk only
- **Status:** Accepted
- **Decision:** Remove the automatic listen-on-open feature completely: no `listen_on_open` config field, no bridge property/setter or `init` recording hook, no Models & voice switch, no chat menu item. Microphone capture starts only when the user holds the microphone button. Existing config files containing the old field are read normally (unknown field ignored). Relative date/time rules, wake-up alarms, and Sailfish Clock integration from D-052 remain unchanged.
- **Why:** User explicitly rejected auto-listen on launch as awful; silent microphone capture on every app open is surprising and should not be a launch behavior. Push-to-talk stays predictable.
## D-054 — Compositional rule language: lexicons/macros, typed slots, host validation
- **Status:** Accepted
- **Decision:** Keep the parser on the Rust host and make skill rules declarative and modular. `commands.en.toml` now supports top-level `[lexicons]` (named word/phrase classes referenced with `@name`) and `[macros]` (named pattern fragments), expanded once at compile/load time into the same literal/alternative/optional/slot graph (no runtime overhead). Add host typed parsers for `{slot:date}` (relative dates → days/months/years), `{slot:clock}` (clock phrases → hour/minute/period) and `{slot:time_offset}` (relative time → signed seconds), alongside number/duration/word/rest. Built-in `time`, `timers` and `notes` rules and the example extension were rewritten to use lexicons/macros/typed slots, with typed slots weighted higher than generic `rest` fallbacks. Host actions (`system_date`, `system_time`, `timers_wake`) accept typed objects as well as fallback strings. Validation rejects extensions at install/load with file/command/pattern context for syntax errors, undefined/recursive/empty macros or lexicons, lexicon+macro name collisions, unknown slot types, duplicate commands, unknown actions, or WASM errors; Rust compiler checks the host parser/actions, runtime checks data packages. Add tests for macro expansion/validation, typed slots, and rejected installs.
- **Why:** Enumerating every phrasing as long templates is brittle; reusable lexicons/macros and typed parsers express one intent frame per command while retaining the blazing-fast deterministic matcher and fuzzy fallback. The modular boundary lets third-party skills ship data templates (and optional WASM actions) against a stable host parser, with clear install-time errors instead of silent rule drift.
## D-055 — External skills are self-contained: own WASM + own actions only
- **Status:** Accepted
- **Decision:** Enforce skill isolation at install and load. External extensions must declare `runtime = "wasm"`, provide a loadable WASM module via `entry` (conventionally `extension.wasm`), declare at least one non-empty own `actions` list, and every command pattern's action must be in that skill's own declared actions. They may not reference host built-in actions (`notes_*`, `timers_*`, `system_*`) or another extension's actions. Built-in IDs `timers`, `notes`, `time` are reserved for the bundled rules-only packages and cannot be installed externally; those built-ins are validated against per-package allowed host actions (timers_* / notes_* / system_time+system_date respectively). Lexicons/macros are parsed per skill file, so skills cannot modify each other's phrases. No cross-skill dependency or shared action namespace layer is introduced.
- **Why:** User decision: a developer skill should only provide phrases for its own intent plus the binary executing it; referencing others' actions would require dependency checking/version resolution and violate simplicity/isolation. Self-contained skills are easier to validate deterministically and safer for destructive built-ins.
## D-056 — Add latest command-history cases; numeric-id slot; new-note clarification follow-up
- **Status:** Accepted
- **Decision:** From the latest phone transcript add: `created to do list` → create a To-do list note; `add note to write ...` creates a new note instead of stealing append clarification (append-by-id patterns now require `{id:digits}`, append-unspecified only matches verb `append`); `write to/about <text>` and ASR `right to ...` create notes; date questions `what/which day/date ...` via question-word lexicon and `date_day_what` macro; pending note clarification accepts `New one` / `new note` / `None of them` — for pending append with a body it creates a new note with that body, otherwise cancels. Add reusable `digits` slot kind to the host parser for numeric identifiers.
- **Why:** Eliminates the remaining unknown/wrong turns from the latest command history while keeping templates small and self-contained; `digits` prevents free-text words like `to` from being mistaken for note ids and is reusable by any skill needing numeric ids.
## D-057 — Cancel hints and punctuation-tolerant cancellation for every clarification state
- **Status:** Accepted
- **Decision:** Every pending clarification prompt now tells the user how to cancel when it doesn't already mention cancellation (`Say "cancel" to stop.`). Any pending state (note id, timer id, body, query, duration, generic field, delete confirmation) accepts punctuation-normalized cancel answers: `cancel`, `cancel that/it/this`, `never mind`, `forget it`, `stop`, `skip`, `abort`, `no`/`nope/no thanks`, `leave it`, `don't/do not`, `dismiss`, etc., returning `Okay, cancelled.` and clearing pending context. Unrelated answers still re-ask/resolve normally; new commands still abandon pending context.
- **Why:** User asked that cancellation while asking for clarification also be provided. A consistent cancel hint plus broad cancel answers across all pending states prevents users from being trapped in clarification loops and makes voice/ASR answers with punctuation or short synonyms work reliably.
## D-058 — Fix verbose note creation body leak (“and write there …”) and specificity scoring
- **Status:** Accepted
- **Context:** `Create a new note, and write there to buy the groceries.` was fuzzy-matched by the old create-note template skipping `new`, so `and write there to buy the groceries` became the note body.
- **Decision:** Extend `note_create` pattern to `@create_verb @opt_article_no_my [new] note [and] [write] [there|it|down|in it] [to|about|that] {body:rest}`, so verbose create instructions consume `new` and instruction words before the body (`buy the groceries`). Refine rule specificity scoring to `required_literals*100 + slot_weight*10 + total_literals*5 + required_literal_chars` so optional words (new/and/write/there) don't overpower required anchors and typed slots like `{id:digits}`; reorder-independent (example greeting `to` pattern now wins over generic rest capture). Added tests for verbose create, `create a new note to …`, `and write in it …`, numeric-id append competing with create, and example greeting.
- **Why:** Prevent instruction words from polluting note bodies and keep pattern selection deterministic as macros/optional wording grow; existing note 42 created before this fix is not mutated automatically.
## D-059 — Handle latest usage cases: verbose create/append wording, STT markers, normalized phrase delete, bulk-confirm delete
- **Status:** Accepted
- **Decision:** From the latest transcript: (1) note_create consumes `that/this/there/it/down/in it` after optional `and write`; (2) bodyless note commands (`write a note.`) ask `What should I write in the note?` via pending body clarification instead of unknown; (3) append-unspecified handles `append it to the note to <body>` and `append the note and write <body>` with instruction/articles stripped; append-by-id `extend` pattern requires `{id:digits}` so it no longer grabs instruction words; (4) STT cleans known non-speech bracket markers (`[no audio]`, `[BLANK_AUDIO]`, etc.) while preserving non-marker parentheses; (5) note search/delete phrase matching normalizes articles and common inflections (`buying the bicycle` → `buy bicycle`) and matches contiguous normalized tokens, so `delete note about buying the bicycle` finds `buy a bicycle`; (6) when multiple delete matches are listed, `all of them` / `both of them` requests a single confirmation listing all ids/titles and deletes them together after `yes`.
- **Why:** These were the remaining real usage failures in the transcript; they improve natural spoken commands while preserving confirmation safety for destructive bulk deletion.
## D-060 — Versioned Rules Language v1 with compiler validation, AST and docs
- **Status:** Accepted
- **Decision:** Formalize `commands.en.toml` as Sailfish Rules Language v1 (`language_version = 1`; host `RULE_LANGUAGE_VERSION = 1`; mismatched version rejected). Compiler now validates argument bindings statically against captured slot names/kinds and typed fields (duration/time_offset `seconds`, date `days/months/years`, clock `hour/minute/second/period`) with fallbacks `|default` allowed; added public checker APIs (`check_rules_source`, `check_extension_dir`), JSON AST (`rules_ast` with source + expanded literal/alt/optional/slot nodes), and `rulesc` CLI (`check`, `ast`, `language`, `--json`/`--compact`; packaged in RPM). Added complete spec/tutorial/tooling reference `docs/RULES_LANGUAGE.md` (grammar, slot capture shapes, isolation rules, matching semantics, AST schema, error behavior, LLM authoring checklist). Built-in/example rule files declare `language_version = 1`; builtin refresh generation 10.
- **Why:** Goal is to let people/LLMs construct templates consistently with the exact host parser version. Explicit version contract + static compiler diagnostics + machine-readable AST + one-page language reference makes drafts checkable before install and keeps skills data-only and isolated.
## D-061 — Template tester: `rulesc match` for raw sentences and sentence lists
- **Status:** Accepted
- **Decision:** Add `rulesc match [--json] [--exact-only] <commands.en.toml | extension-dir> [sentence...]` as an online-regex-style template checker. With sentence args it tests one sentence; with no args it reads newline-separated sentences from stdin and reports per-line `MATCH`/`NO MATCH` with command name, action, captures, exact/fuzzy kind and confidence. `--exact-only` disables fuzzy fallback; `--json` emits `{rules, exact_only, all_matched, results:[...]}`. Exit 0 only if all sentences matched. `RuleMatch` now includes matched `command` name; `CompiledRules` public wrapper exposes exact/fuzzy matching. Mirrored `nl-ast match`/`test` in standalone project.
- **Why:** User wants to paste raw sentences or a list and see which template fits, like a regex tester. Shows exact vs fuzzy and captures so template authors/LLMs can validate phrasings immediately.
