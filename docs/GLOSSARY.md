# Glossary

- **Assistant core** — conversation loop, model adapter, tool loop, policy/confirmation enforcement, audit log.
- **MCP (Model Context Protocol)** — the tool-interface model used for plugin discovery/calls (tools, JSON Schema, annotations, structured results). The assistant acts as MCP host.
- **MCP host** — the part of the assistant that loads plugins, exposes their tools to the core, routes calls, and enforces policy.
- **Plugin / MCP plugin** — a capability package (WASM module or native fallback) with a manifest, tools, permissions, and generated help. Term “plugin” is used for both; “MCP server” is used when referring to the standard stdio/JSON-RPC transport case.
- **Tool** — one callable operation exposed by a plugin, named `<resource>_<verb>` (e.g. `timers_create`, `notes_search`, `email_help`). MCP names are flat; prompts group them by resource (`resource → tools → arguments`).
- **Command fast path** — explicit deterministic command layer (`assistant-intents`/`IntentModel`, D-044) for common supported timer/note/time actions; it calls real MCP tools through Core and is not a hidden heuristic around the LLM.
- **Tool catalog** — the resource-grouped list of all registered tools (names, descriptions, argument signatures/schemas) plus `<resource>_help` instructions supplied to the model each turn.
- **Actionable error** — a structured `ToolError` whose `message` explains the failure and includes a concrete `Hint:` (and `field` when applicable) so a limited model can correct its call or tell the user what is unsupported.
- **Host capability** — a safe API exposed by the assistant to plugins (e.g. `timers.*`, `notes.*`). Capabilities enforce permissions and boundaries on the host side.
- **Contract** — the versioned interface specification in `MCP_CONTRACT.md` (`contract = "0.1"` etc.). A package targets one exact contract version; the host supports multiple versions concurrently.
- **Risk class** — tool classification (`read`, `write`, `dangerous`) used by the host policy to decide whether a confirmation is needed.
- **Generated metadata** — build-time machine-readable tool descriptions/schemas/help data emitted from the Rust plugin code and validated by `mcp-lint`.
- **Conformance badge** — host-computed `mcp-lint` result shown for an installed/downloaded package (e.g. `mcp-lint ✓ · contract 0.1 · WASM`). Certifies contract/package conformance only, not security or trustworthiness.
