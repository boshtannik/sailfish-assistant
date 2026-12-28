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
