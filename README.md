# Sailfish Assistant (working name)

A fully local assistant for Sailfish OS: a local LLM core with a text-first interface, extensible through community MCP plugins that safely control the phone through host capabilities.

**Status:** text-only PC prototype + WASM runtime with host capability bridge. Core, contract, shared `timers`/`notes` capabilities, built-in plugins, `mcp-lint`, local OpenAI-compatible HTTP LLM adapter, and a `wasmi`-based WASM plugin loader/dispatcher with `sailfish.capability` host imports (effective-grant checks) are implemented. A compiled Rust SDK/example plugin is next.
> **LLM note:** inference currently runs in an **external local server** (e.g. llama.cpp server / Ollama-compatible) over loopback HTTP; the Rust code is the adapter/client. Embedded/on-device inference is Stage 3 of the roadmap.

This is a clean start. The earlier `glas` design is not carried forward as an architectural constraint.

## Goals

- Fully local operation by default: no cloud dependency, no telemetry, no remote model requirement.
- Text-only core first, voice later.
- Extensible through community MCP plugins.
- Plugins are architecture-independent where possible (Rust → WebAssembly), with native binaries as a fallback.
- Safe by default: plugins request host capabilities, calls are validated by the plugin, and user confirmation is risk-based rather than blanket.

## MVP scope

1. Text-only core running on PC for development.
2. Local LLM tool-calling loop.
3. Two built-in/first-party MCP plugins:
   - `timers` — create, list, get, cancel timers
   - `notes` — operate on plain `.txt` notes: list, search, get, create, append (no delete in v1)
4. `mcp-lint` — strict contract validator / documentation generator for MCP packages.
5. Same plugin contract works later on Sailfish aarch64 and other targets.

## Documentation

- [`docs/ROADMAP.md`](docs/ROADMAP.md) — staged roadmap with current position
- [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) — components, data flow, plugin model, permissions, trust boundaries
- [`docs/MCP_CONTRACT.md`](docs/MCP_CONTRACT.md) — current contract v0.1 for MCP plugins and `mcp-lint`
- [`docs/contracts/0.1.md`](docs/contracts/0.1.md) — frozen v0.1 spec snapshot with implementation appendix
- [`docs/WASM_ABI.md`](docs/WASM_ABI.md) — low-level WASM plugin ABI v0 prototype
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

# Play with the text-only prototype using the deterministic dev model
cargo run -p assistant-cli -- --notes-dir /tmp/sa-notes

# Or run the scripted demo end-to-end
cargo run -p assistant-cli -- --notes-dir /tmp/sa-notes --demo

# Use a local OpenAI-compatible model server (loopback HTTP only),
# e.g. llama.cpp server or an Ollama-compatible /v1/chat/completions endpoint
cargo run -p assistant-cli -- --notes-dir /tmp/sa-notes \
  --llm-model local-model --llm-url http://127.0.0.1:8080/v1

# Install/inspect the compiled example WASM package at startup
# (without --yes it prompts per requested permission)
cargo run -p assistant-cli -- --notes-dir /tmp/sa-notes \
  --install-package examples/wasm-example-plugin/package --yes --demo

# Persist transcript + audit log + installed packages/grants across runs
cargo run -p assistant-cli -- --notes-dir /tmp/sa-notes --state-dir /tmp/sa-state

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
- `crates/assistant-plugins` — `timers` (in-memory PC backend) and `notes` (plain `.txt` files) metadata/tool wrappers
- `crates/assistant-llm` — local OpenAI-compatible `/v1/chat/completions` adapter with tool-call support, loopback-only
- `crates/assistant-wasm` — `wasmi` sandboxed WASM plugin runtime (ABI v0 + `sailfish.capability` host import)
- `crates/assistant-wasm-sdk` / `assistant-wasm-sdk-macros` — plugin authoring SDK: `#[assistant_plugin]`/`#[tool]` proc macros, `export_plugin!`, host capability helper, contract re-exports
- `crates/assistant-native` — native fallback loader: per-arch executable, JSON stdin/stdout protocol, timeout/limits
- `examples/wasm-example-plugin` — compiled Rust→WASM example package (`example_get`/`example_append` via notes capabilities)
- `examples/native-example-plugin` — `x86_64` native fallback example package
- `crates/mcp-lint` — strict contract checker, badge printer, docs generator, package-directory validation
- `crates/assistant-cli` — interactive text CLI + scripted demo; deterministic dev model or `--llm-model` for a local server

**Note:** The built-in `timers` and `notes` plugins currently run in-process and are described with `runtime = "wasm"` metadata as the target packaging model. The WASM loader/ABI and a real local LLM adapter are the next Stage 1/2 pieces.

## Inspirations

- **Home Assistant Assist** — replaceable conversation pipeline, tool/service registry, explicit exposure of capabilities, MCP integrations.
- **Rhasspy / Wyoming** — local voice components separated behind clean interfaces.
- **OpenVoiceOS / Mycroft** — community plugin/skill packaging lessons; not the message-bus complexity.

## Non-goals for v0.1

- Voice input/output
- Arbitrary plugin code execution outside the host capability model
- Sharing/importing skills
- Email, calendar, alarms, or system notifications in the first vertical slice
