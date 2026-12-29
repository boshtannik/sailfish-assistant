# Sailfish Assistant (working name)

A fully local assistant for Sailfish OS: a local LLM core with a text-first interface, extensible through community MCP plugins that safely control the phone through host capabilities.

**Status:** Sailfish Assistant app implemented and installed: Sailfish Silica GUI with chat, downloadable on-device assistant models (pure-Rust candle GGUF inference), on-device speech recognition (whisper.cpp) and speech synthesis (piper), Models & voice manager, shared `timers`/Jolla Notes capabilities, text-first core, contract + multi-version registry, built-in plugins, `mcp-lint`, local OpenAI-compatible HTTP adapter for CLI, optional embedded `llama-cpp-2` backend, WASM SDK + proc macros + compiled example plugin, native fallback, persistent install registry/grants, Sailfish `timed` backend, launcher icon generator, aarch64 RPM with GUI + CLI (live-tested on Xperia 10 IV). English-only command PoC (other languages deferred). Common timer/note/time/date commands use an explicit, documented deterministic fast path (`assistant-intents`/`IntentModel`, D-044) that calls the real MCP tools through Core in milliseconds; free-form requests use the selected model through the model-first tool loop with resource-grouped schemas, generated `<resource>_help` documentation, and actionable tool errors. The LLM prompt is documented in `docs/LLM_PROMPT.md`.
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
   - `timers` — create, list, get, cancel timers (Sailfish `timed` backend on phone)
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
- [`docs/WASM_ABI.md`](docs/WASM_ABI.md) — low-level WASM plugin ABI v0 prototype
- [`docs/PLUGIN_AUTHORING.md`](docs/PLUGIN_AUTHORING.md) — Rust WASM plugin authoring guide
- [`docs/NATIVE_PLUGIN_ABI.md`](docs/NATIVE_PLUGIN_ABI.md) — native fallback executable protocol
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
- `crates/assistant-wasm` — `wasmi` sandboxed WASM plugin runtime (ABI v0 + `sailfish.capability` host import)
- `crates/assistant-wasm-sdk` / `assistant-wasm-sdk-macros` — plugin authoring SDK: `#[assistant_plugin]`/`#[tool]` proc macros, `export_plugin!`, host capability helper, contract re-exports
- `crates/assistant-native` — native fallback loader: per-arch executable, JSON stdin/stdout protocol, timeout/limits
- `examples/wasm-example-plugin` — compiled Rust→WASM example package (`example_get`/`example_append` via notes capabilities)
- `examples/native-example-plugin` — `x86_64` native fallback example package
- `crates/mcp-lint` — strict contract checker, badge printer, docs generator, package-directory validation
- `crates/assistant-cli` — interactive text CLI (`--llm-model`/`--llama-model` required) + explicit `--demo` scripted fixture
- `gui/` — standalone Sailfish Qt/QML GUI workspace (`harbour-sailfish-assistant`) with Rust `AppBridge`
- `qml/` — Sailfish Silica chat/settings/about pages
- `tools/gen-icon.py` — launcher icon generator (standard Sailfish leaf + random gradient + AI spark glyph)

**Note:** The built-in `timers` and `notes` plugins currently run in-process and are described with `runtime = "wasm"` metadata as the target packaging model. Community WASM/native packages are supported through `--install-package` / `packages.json`.

## Sailfish app

`./mbuild.sh` builds the `sailfish-assistant` aarch64 RPM containing both:
- `harbour-sailfish-assistant` — Sailfish Silica GUI app with launcher icon and desktop entry;
- `sailfish-assistant` — headless CLI.

The app uses Sailfish OS data paths transparently: timers go to Sailfish `timed`, notes read/write the Jolla Notes SQLite DB, and conversation/package/state lives in `~/.local/share/sailfish-assistant`. The launcher entry declares `X-Nemo-Application-Type=generic` so Sailfish launches the Rust/QML binary through the generic booster (verified with the icon and full UI on Xperia 10 IV).

**Models & voice** replaces the old server-URL model form: the user sees a plain list of downloadable models with size, description and Download / Use / Remove actions:
- Assistant: Qwen2.5 0.5B Instruct or 1.5B Instruct (GGUF, on-device via candle);
- Speech recognition: Whisper Small (multilingual), Small Q5 or Tiny Q5 (`whisper-cli`);
- Speech synthesis: Russian Ruslan/Irina or English Lessac voices (`piper`).

Models already downloaded by `harbour-opencode` are reused read-only, so nothing is downloaded twice. English-only PoC. Supported commands (timers, notes, read-last-note, time/date questions, and notes-delete-unsupported explanation) are handled by an explicit deterministic fast path (`assistant-intents`/`IntentModel`, D-044/D-045) and call the real MCP tools through Core; they work in milliseconds even without an assistant model. Recognition defaults to English. Pull-down **Extensions** lists all loaded MCP plugins/tools (built-ins + installed packages) from the live registry. Everything else is delegated to the selected assistant model, whose prompt lists tools grouped by resource (`<resource>_<verb>`), concise schemas and `<resource>_help` instructions; tool errors include `code`, `field`, `retryable` and a concrete `Hint:`. The exact prompt is documented in `docs/LLM_PROMPT.md`. Without a model, free-form requests get an explicit no-model reply. Holding the microphone button records and transcribes speech into the chat; the speaker icon on an answer (or the “Speak replies aloud” switch) plays synthesized speech. App logs are in `~/.cache/harbour-sailfish-assistant/app.log`. For icon generation, `tools/gen-icon.py --final` is called on every build with a random gradient and the AI spark glyph; pass `--no-icon` to `./mbuild.sh` to keep the current icon files.

## Inspirations

- **Home Assistant Assist** — replaceable conversation pipeline, tool/service registry, explicit exposure of capabilities, MCP integrations.
- **Rhasspy / Wyoming** — local voice components separated behind clean interfaces.
- **OpenVoiceOS / Mycroft** — community plugin/skill packaging lessons; not the message-bus complexity.

## Non-goals for the current vertical slice

- Hardcoded natural-language command/keyword routing (removed per D-043; the model and MCP tools do the work)
- Arbitrary plugin code execution outside the host capability model
- Sharing/importing skills
- Email, calendar, alarms, or system notifications in the first vertical slice
