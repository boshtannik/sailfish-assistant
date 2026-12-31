# Sailfish Assistant (working name)

A fully local assistant for Sailfish OS: a local LLM core with a text-first interface, extensible through community MCP plugins that safely control the phone through host capabilities.

**Status:** Sailfish Assistant app implemented and installed: Sailfish Silica GUI with chat, **English-only command PoC using a shared Rust rule parser/compiler and unified WASM extension packages** (D-046, D-073). Every extension — bundled `notes`, `time`, `timers`, `alarms` and community skills — is a self-contained Rust→WASM package (`extension.toml` + `extension.wasm`) whose template is written in Rust with `assistant-extension-sdk` builders (`RulePackBuilder`/`CommandBuilder`) and embedded in the WASM as `rules_json`; there are no TOML template files and no in-memory hard-coded built-in rules. WASM actions access host resources only through the permission-gated `sailfish.capability` import (notes/timers/alarms/system time+date; manifest permissions `notes.read`/`notes.write`/`timers.read`/`timers.write`/`alarms.read`/`alarms.write`/`system.read`). The GUI app no longer links or emits prompts for the LLM or MCP tool-calling loop; speech is on-device Whisper STT and Piper TTS; notes use Jolla Notes and timers/alarms use Sailfish `timed`; the Extensions page lists all loaded extensions uniformly (runtime `wasm`, actions, commands, permissions), with per-extension Delete plus Install from a local path, downloaded `.zip`/`.tar.gz`, or `http(s)` URL. Legacy LLM/MCP crates remain in the workspace for optional future experiments and the CLI, not in the GUI binary. Relative date/time queries and Sailfish Clock-compatible timers/wake-up alarms are included; voice is push-to-talk. Rules support reusable semantic lexicons/macros and typed date/clock/time-offset slots with install-time validation; bundled packages are seeded from embedded WASM package files and loaded through the same runtime as community packages. Clarification prompts include cancel hints and accept cancel phrases; borderline approximate matches ask “Did I understand you right?” yes/no, and ambiguous/unknown matches can offer `Did you mean…` choices. User-facing identifiers are human-friendly: notes by quoted first few words/title with creation-order disambiguation for duplicates, timers by name + live remaining duration (or human duration when unnamed), and separate wake-up alarms by set clock time; timers and alarms are separate extensions/packages and clarifications never mix them; raw database/timed ids and raw seconds stay internal. Rules Language v2 is versioned (accepting v1 packs), compiler-checked, exposes JSON AST (`rulesc check` / `rulesc ast`), has a sentence/list template tester (`rulesc match`), grammar diagnostics/preview (`rulesc grammar`, `rulesc generate`, `--permissive`), typed guards/`else`/definitions, shared standard lexicons (`@verb_good`/`@verb_bad`, `@prep_to`/`@prep_from`/`@prep_of`, `@prep` umbrella, etc.), opposite/converse checker hints (`rulesc check`), and host state predicates. `rulesc trace` prints an aligned layer-by-layer chart (raw input words, parsed tokens, bottom AST leaves/slots, higher group/optional layers, template) with per-node confidence, ambiguity and formula; `rulesc tui` is an interactive multi-template debugger over an examples file with the same aligned chart, candidate cycling, `[`/`]` horizontal pan, and an in-TUI legend toggled with `h`/`?`; see `docs/PARSER_DEBUGGER.md`. Documented in `docs/RULES_LANGUAGE.md`, `docs/EXTENSIONS.md` and `docs/EXPERIMENT_SEMANTIC_FEATURES.md`. aarch64 RPM `0.1.0-113` tested on Xperia 10 IV.
> **LLM note:** inference can run via an **external local OpenAI-compatible server** over loopback HTTP, or via the optional **embedded llama.cpp** backend (`--features embedded-llama`, PC-verified). Embedded Sailfish aarch64 packaging is not yet included in the RPM.

This is a clean start. The earlier `glas` design is not carried forward as an architectural constraint.

## Goals

- Fully local operation by default: no cloud dependency, no telemetry, no remote model requirement.
- Text-only core first, voice later.
- Extensible through community MCP plugins.
- Plugins are architecture-independent where possible (Rust → WebAssembly), with native binaries as a fallback.
- Safe by default: plugins request host capabilities, calls are validated by the plugin, and user confirmation is risk-based rather than blanket.

## MVP scope

1. Text-first core running on PC and inside the Sailfish Silica GUI.
2. Local LLM tool-calling loop (local HTTP server, optional embedded llama.cpp, or on-device candle in the GUI; scripted demo fixture only via `--demo`).
3. Two built-in/first-party MCP plugins:
   - `timers` — create, list, get, cancel countdown timers with live remaining time (Sailfish `timed` backend on phone)
   - `alarms` — set, list, get, cancel wake-up alarms (separate extension/package; Sailfish `timed` clock alarms)
   - `notes` — operate on Sailfish OS Jolla Notes SQLite notes: list, search, get, create, append (no delete in v1)
4. `mcp-lint` — strict contract validator / documentation generator for MCP packages.
5. Sailfish launcher icon generated per build from the standard leaf shape + random gradient + AI spark glyph.
6. Models & voice manager: curated downloadable assistant (LLM) models, speech recognition models and speech voices; no server URL/port setup exposed to the user.

## Documentation

- [`docs/ROADMAP.md`](docs/ROADMAP.md) — staged roadmap with current position
- [`docs/SAILFISH.md`](docs/SAILFISH.md) — Sailfish RPM build, runtime flags and live phone notes
- [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) — components, data flow, plugin model, permissions, trust boundaries
- [`docs/MCP_CONTRACT.md`](docs/MCP_CONTRACT.md) — current contract v0.1 for MCP plugins and `mcp-lint`
- [`docs/contracts/0.1.md`](docs/contracts/0.1.md) — frozen v0.1 spec snapshot with implementation appendix
- [`docs/PARSER_DEBUGGER.md`](docs/PARSER_DEBUGGER.md) — parser/AST/confidence debugger (`rulesc trace`, `rulesc tui`), worked parse traces, ambiguity/confidence mechanics and versioned-compiler policy
- [`docs/CANONICALIZER_PROTOTYPE.md`](docs/CANONICALIZER_PROTOTYPE.md) — optional confidence-gated small-LLM canonicalizer prototype (fake tests, usage-log harness and Qwen 0.5B probe)
- [`docs/WASM_ABI.md`](docs/WASM_ABI.md) — low-level WASM plugin ABI v0 prototype
- [`docs/PLUGIN_AUTHORING.md`](docs/PLUGIN_AUTHORING.md) — Rust WASM plugin authoring guide
- [`docs/NATIVE_PLUGIN_ABI.md`](docs/NATIVE_PLUGIN_ABI.md) — native fallback executable protocol
- [`docs/LANGUAGE_NOTEBOOK.md`](docs/LANGUAGE_NOTEBOOK.md) — semantic-language notebook: shared word classes, opposites, verb polarity, AST group ideas
- [`docs/DECISIONS.md`](docs/DECISIONS.md) — recorded design decisions
- [`docs/GLOSSARY.md`](docs/GLOSSARY.md) — shared terms
- [`docs/LOG.md`](docs/LOG.md) — chronological project log
- [`docs/TODO.md`](docs/TODO.md) — open work and next steps

### How to read the docs

- `DECISIONS.md` records **what was decided and why**; it is authoritative for design intent.
- `MCP_CONTRACT.md` is **normative for the plugin/package interface** at its declared contract version.
- `ARCHITECTURE.md` explains how the pieces fit together and how the rules are enforced.
- `TODO.md` is the work queue; `LOG.md` is history.

If documents disagree, resolve the mismatch in the next change rather than relying on one silently winning.

### Contract versioning

The MCP contract is versioned incrementally (`0.1`, `0.2`, `0.3`, …). The host keeps support for older contract versions while newer plugins can target newer ones. A plugin targets one contract version in its manifest; see `MCP_CONTRACT.md` §8 for the compatibility policy.

## Quick start

```bash
# Run all tests
cargo test --workspace

# Run the scripted fixture end-to-end (explicitly a test demo, not natural-language NLU)
cargo run -p assistant-cli -- --notes-db /tmp/sa-notes.sqlite --demo

# Interactive CLI requires a real model (local OpenAI-compatible server or embedded llama.cpp)

# Use a local OpenAI-compatible model server (loopback HTTP only),
# e.g. llama.cpp server or an Ollama-compatible /v1/chat/completions endpoint
cargo run -p assistant-cli -- --notes-db /tmp/sa-notes.sqlite \
  --llm-model local-model --llm-url http://127.0.0.1:8080/v1

# Install/inspect the compiled example WASM package at startup
# (without --yes it prompts per requested permission)
cargo run -p assistant-cli -- --notes-db /tmp/sa-notes.sqlite \
  --install-package examples/wasm-example-plugin/package --yes --demo

# Embedded llama.cpp inference (optional feature; needs cmake/clang/g++ and a GGUF model)
cargo run -p assistant-cli --features embedded-llama -- --notes-db /tmp/sa-notes.sqlite \
  --llama-model /path/to/model.gguf --llama-max-tokens 96

# Sailfish build (GUI app + CLI)
./mbuild.sh
# on phone: launch the Sailfish Assistant icon, or use the CLI:
# sailfish-assistant   (uses Sailfish timed + the Jolla Notes database automatically)

# Persist transcript + audit log + installed packages/grants across runs
cargo run -p assistant-cli -- --notes-db /tmp/sa-notes.sqlite --state-dir /tmp/sa-state

# Manage persisted packages
cargo run -p assistant-cli -- --state-dir /tmp/sa-state --list-packages
cargo run -p assistant-cli -- --state-dir /tmp/sa-state --uninstall-package example

# Export generated package metadata for the built-in reference plugins
cargo run -p assistant-plugins --bin export_metadata -- target/metadata

# Validate a package and generate its docs/badge
cargo run -p mcp-lint -- check target/metadata/notes.json
cargo run -p mcp-lint -- badge target/metadata/notes.json
cargo run -p mcp-lint -- docs target/metadata/notes.json --out target/docs/notes.md

# Build and validate the compiled Rust→WASM example package
./examples/wasm-example-plugin/build_package.sh
cargo run -p mcp-lint -- check examples/wasm-example-plugin/package
```

Current prototype layout:

- `crates/assistant-contract` — contract types, strict JSON Schema helper, result/error envelopes, validation, generated help/docs
- `crates/assistant-core` — model trait, transcript/audit, plugin registry, risk-based confirmation policy, bounded tool loop
- `crates/assistant-capabilities` — shared `TimerStore`/`NotesStore`/`HostCapabilities` used by built-in and WASM plugins
- `crates/assistant-plugins` — `timers` (Sailfish timed backend default on phone) and `notes` (Jolla Notes SQLite backend) metadata/tool wrappers
- `crates/assistant-llm` — local model adapters: loopback-only OpenAI-compatible `/v1/chat/completions`, optional embedded llama.cpp, and on-device candle GGUF; resource-grouped tool catalog + `<resource>_help` prompts
- `crates/assistant-extensions` — shared rule compiler/matcher + unified WASM extension runtime (`rules_json` template + `invoke` actions + permission-gated host capabilities)
- `crates/assistant-extension-sdk` — Rust template builders (`RulePackBuilder`/`CommandBuilder`), extension ABI exports and `host_call` capability helper
- `extensions/{notes,time,timers,alarms}` — bundled Rust→WASM extension packages (template + actions + manifest) seeded as normal extension directories
- `examples/wasm-extension-example` — community example Rust→WASM extension package (embedded template + `hello_greet` action)
- `crates/assistant-wasm` — legacy `wasmi` MCP plugin runtime (contract 0.1 prototype, not linked into the GUI)`
- `crates/assistant-wasm-sdk` / `assistant-wasm-sdk-macros` — plugin authoring SDK: `#[assistant_plugin]`/`#[tool]` proc macros, `export_plugin!`, host capability helper, contract re-exports
- `crates/assistant-native` — native fallback loader: per-arch executable, JSON stdin/stdout protocol, timeout/limits
- `examples/wasm-example-plugin` — compiled Rust→WASM example package (`example_get`/`example_append` via notes capabilities)
- `examples/native-example-plugin` — `x86_64` native fallback example package
- `crates/mcp-lint` — strict contract checker, badge printer, docs generator, package-directory validation
- `crates/assistant-cli` — interactive text CLI (`--llm-model`/`--llama-model` required) + explicit `--demo` scripted fixture
- `gui/` — standalone Sailfish Qt/QML GUI workspace (`harbour-sailfish-assistant`) with Rust `AppBridge`
- `qml/` — Sailfish Silica chat/settings/about pages
- `tools/gen-icon.py` — launcher icon generator (standard Sailfish leaf + random gradient + AI spark glyph)
- `tools/build-extension-packages.sh` — rebuild bundled + example Rust→WASM extension packages

**Note:** The Sailfish GUI PoC's command runtime uses `assistant-extensions`: bundled `notes`/`time`/`timers`/`alarms` and community extensions all run as WASM packages with embedded templates and permission-gated host capabilities. The legacy contract-0.1 MCP plugin crates (`assistant-plugins`, `assistant-wasm`, `assistant-cli` package management) remain in the workspace for optional CLI/future use but are not part of the GUI binary.

## Sailfish app

`./mbuild.sh` builds the `sailfish-assistant` aarch64 RPM containing both:
- `harbour-sailfish-assistant` — Sailfish Silica GUI app with launcher icon and desktop entry;
- `sailfish-assistant` — headless CLI.

The app uses Sailfish OS data paths transparently: timers go to Sailfish `timed`, notes read/write the Jolla Notes SQLite DB, and conversation/package/state lives in `~/.local/share/sailfish-assistant`. The launcher entry declares `X-Nemo-Application-Type=generic` so Sailfish launches the Rust/QML binary through the generic booster (verified with the icon and full UI on Xperia 10 IV).

**Models & voice** replaces the old server-URL model form: the user sees a plain list of downloadable models with size, description and Download / Use / Remove actions:
- Assistant: Qwen2.5 0.5B Instruct or 1.5B Instruct (GGUF, on-device via candle);
- Speech recognition: Whisper Small (multilingual), Small Q5 or Tiny Q5 (`whisper-cli`);
- Speech synthesis: Russian Ruslan/Irina or English Lessac voices (`piper`).

Models already downloaded by `harbour-opencode` are reused read-only, so nothing is downloaded twice. The English PoC uses a single shared Rust rule engine (`assistant-extensions`): every extension under `~/.local/share/sailfish-assistant/extensions/<id>/` is a package with `extension.toml` + `extension.wasm`; the extension's Rust-built template is embedded in WASM (`rules_json`) and its actions call permission-gated host capabilities (`sailfish.capability`). Bundled `notes`, `time`, `timers` and `alarms` packages are seeded into that directory on first launch and run through the same runtime as community packages. No LLM prompt and no MCP tool-calling loop are used; pull-down **Extensions** shows all extensions uniformly (name/id/version/runtime/actions/commands/errors), with Delete and Install (local directory, `.zip`/`.tar.gz`, or URL). Main chat options open in a pull-up drawer directly under the prompt input panel. See `docs/EXTENSIONS.md` and `examples/wasm-extension-example`. Voice uses Whisper (English default) and Piper TTS; app logs at `~/.cache/harbour-sailfish-assistant/app.log`. For icon generation, `tools/gen-icon.py --final` is called on every build with a random gradient and the AI spark glyph; pass `--no-icon` to `./mbuild.sh` to keep the current icon files.

## Inspirations

- **Home Assistant Assist** — replaceable conversation pipeline, tool/service registry, explicit exposure of capabilities, MCP integrations.
- **Rhasspy / Wyoming** — local voice components separated behind clean interfaces.
- **OpenVoiceOS / Mycroft** — community plugin/skill packaging lessons; not the message-bus complexity.

## Non-goals for the current vertical slice

- LLM/MCP tool-calling in the GUI PoC (legacy crates remain optional); the app uses shared Rust rules + extension rules/WASM actions
- Arbitrary plugin code execution outside the host capability model
- Sharing/importing skills
- Email, calendar, alarms, or system notifications in the first vertical slice
