# Sailfish Assistant (working name)

A fully local assistant for Sailfish OS: a local LLM core with a text-first interface, extensible through community MCP plugins that safely control the phone through host capabilities.

**Status:** design / documentation phase. No code yet.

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

- [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) — components, data flow, plugin model, permissions, trust boundaries
- [`docs/MCP_CONTRACT.md`](docs/MCP_CONTRACT.md) — draft contract v0.1 for MCP plugins and `mcp-lint`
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

## Inspirations

- **Home Assistant Assist** — replaceable conversation pipeline, tool/service registry, explicit exposure of capabilities, MCP integrations.
- **Rhasspy / Wyoming** — local voice components separated behind clean interfaces.
- **OpenVoiceOS / Mycroft** — community plugin/skill packaging lessons; not the message-bus complexity.

## Non-goals for v0.1

- Voice input/output
- Arbitrary plugin code execution outside the host capability model
- Sharing/importing skills
- Email, calendar, alarms, or system notifications in the first vertical slice
