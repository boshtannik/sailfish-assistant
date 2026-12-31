# Architecture

Status: implemented prototype. The Sailfish GUI PoC (D-046, release 64+) runs a shared Rust command-rule engine with extension-provided declarative rules and optional WASM actions; the legacy LLM/MCP core, plugins, mcp-lint and CLI experiments remain in the workspace but are not linked into the GUI app. See `docs/ROADMAP.md` and `docs/EXTENSIONS.md`.

## Overview

```text
User
  │ text (later: voice)
  ▼
Frontend (PC CLI → Sailfish app)
  │
  ▼
Assistant core ──────────────► Local LLM runtime
  │  conversation, tool loop,       (replaceable)
  │  policy / confirmation
  │
  ├─► Permission & policy engine
  ├─► Audit / event log
  │
  ▼
MCP host / plugin runtime
  │  manifests, tool discovery, validation, calls
  ├─► WASM plugin (primary, architecture-independent)
  └─► native plugin (fallback, per-architecture binaries)
        │
        ▼
Host capability bridge
  ├─ timers.*
  ├─ notes.*
  └─ future: calendar.*, alarms.*, mail.*, http.*, …
```

## Trust boundaries

- **LLM output is untrusted:** the model only proposes tool calls and replies; it never authorizes actions or changes permissions.
- **Tool output is untrusted data:** notes, email, calendar text, etc. can contain prompt-injection attempts. They may influence the model, but policy, permissions, and confirmations still apply to any resulting tool call.
- **Community plugins are untrusted code:** WASM plugins run with only the host capabilities they declare. Native fallback plugins have weaker isolation and must be labelled as such.
- **The host is the final authority:** host capabilities validate arguments and boundaries (for example, validating Jolla Notes ids/bodies and using parameterized SQLite queries) even if the plugin already validated the call. The plugin's validation is for good tool ergonomics/error reporting, not the only security layer.

## Components

### 1. Assistant core

Owns the conversation loop and is the only component allowed to authorize actions.

Responsibilities:

- maintain conversation/session state
- construct the model prompt (resource-grouped tool catalog with schemas/help instructions, user text, conversation transcript; current time/timezone injection is still planned)
- call the local LLM runtime
- parse proposed tool calls and dispatch them through the MCP host
- apply policy/permission checks and confirmation gates
- feed validated tool results/errors back to the model
- limit steps, retries, time, and output size
- write an audit log of tool calls and confirmations

The LLM never directly calls the OS or mutates permissions. It only proposes tool calls.

### 2. Local LLM runtime

Replaceable adapter behind a trait. The model/runtime choice is not fixed yet.

Requirements:

- runs locally on PC during development and on Sailfish aarch64 later
- supports or is constrained to reliable structured tool calls
- non-thinking instruct model preferred for the first prototype
- can be replaced without changing MCP plugins or the policy engine

### 3. Frontends

- **CLI:** `assistant-cli` / `sailfish-assistant` text frontend for PC and headless phone use.
- **Sailfish app:** `harbour-sailfish-assistant` QML/Silica GUI (`gui/`, `qml/`) with chat, Extensions, Models & voice (STT/TTS models only), About and cover pages, launcher icon + desktop entry (launched via Sailfish generic booster `X-Nemo-Application-Type=generic`). The English-only PoC loads the shared `assistant-extensions` Rust rule engine at startup. Every extension — bundled `notes`/`time`/`timers`/`alarms` and community packages — lives under `extensions/<id>/` as `extension.toml` + `extension.wasm`; templates are written in Rust with `assistant-extension-sdk` builders and embedded in WASM (`rules_json`), and actions call permission-gated host capabilities (`sailfish.capability`) for notes/timers/alarms/system time+date. The engine matches text in one pass (specificity/order), binds slots, invokes the owning extension's WASM action, and renders deterministic replies; `rulesc trace`/`rulesc tui` expose its AST, group expansion, candidate ranking and per-node confidence using the same compiler structures. No LLM/MCP prompt or tool loop is in the app binary (D-046). Pull-down Extensions lists loaded rule packs/actions/patterns; voice uses `parec` → `whisper-cli` → text and `piper` → WAV → QtMultimedia playback (`assistant-voice`).
- **later:** push-to-talk, local STT/TTS.
- Voice is only an input/output channel; permissions and policy remain in the host.

### 4. MCP host and plugin runtime

The MCP host:

- loads installed plugin manifests
- checks contract version, runtime, and architecture compatibility
- enumerates tools and validates their metadata/schemas
- starts/instantiates plugins and routes tool calls
- enforces host permissions and timeouts
- exposes tool results/errors to the core

**WASM is the primary plugin runtime.** A plugin is compiled once from Rust to WebAssembly and runs on any host architecture. It accesses the OS only through host capability calls. A pure-Rust runtime such as `wasmi` is a candidate because tool calls are infrequent and portability/small size matter more than peak speed.

**Native binaries are the fallback.** For integrations that cannot work through the capability bridge, a plugin package may ship one binary per architecture. The manifest lists supported architectures; the host refuses incompatible packages with a clear message.

**MCP role and transport.** The assistant is the MCP host, and tools follow MCP concepts (`tools/list`, `tools/call`, strict JSON Schema inputs, annotations, structured content). WASM plugins do not need to be separate stdio servers: they are loaded through the SDK/host ABI, which exposes the same MCP-compatible tool interface to the core. Native fallback plugins may be standard MCP servers over stdio. The core sees a uniform plugin interface either way.

**Tool interface visible to the LLM (D-043).** MCP tool names are flat `<resource>_<verb>` values (e.g. `notes_get`, `timers_create`), grouped by resource in the model prompt and help output (`resource → tools → arguments` is the visible tree; there are no ad-hoc nested subcommand names in v0.1). Every resource exposes `<resource>_help`; the model is told to call it with `{}` or `{"tool":"<tool_name>"}` whenever unsure. Core receives metadata from the plugin registry and passes `ToolSpec`s (resource, name, description, strict input schema) to the model adapter. Each adapter either sends native tool schemas or renders a readable resource-grouped catalog. Help payloads/errors are generated from Rust metadata/schema so they cannot drift.

**Actionable tool errors.** Every failed call/miscall returns the contract envelope `{ok:false,error:{code,message,field?,retryable,details?}}`. The message explains what went wrong and includes a `Hint:` for recovery; validation sets `field` and lists allowed/required arguments when possible. Unknown tools (host or plugin) list available tools and the relevant help tool and forbid inventing names. Permission/confirmation failures say not to retry and what to tell the user. Semantic/capability failures give field-specific recovery hints. This is host implementation policy in contract 0.1 (frozen snapshot untouched; candidate for 0.2).

**Multiple contract versions.** Each plugin manifest declares the exact contract version it targets. The host keeps a registry of validators/adapters, so a plugin built for contract `0.1` continues to work while newer plugins target `0.2` or later. Adding a contract version never silently removes support for an older one.

**Install-time validation and `mcp-lint` badge.** Before a downloaded/plugged-in package is enabled, the host runs the same contract checks as `mcp-lint` locally against its manifest and generated metadata. The plugin details/install view shows a conformance badge derived from that package check, for example:

- `mcp-lint ✓ · contract 0.1 · WASM (all architectures)`
- `mcp-lint ✓ · contract 0.1 · native (aarch64)`
- `mcp-lint failed` with diagnostics (package disabled/refused)
- architecture unsupported on this device (separate from lint result)

The badge is computed by the host from the package contents and tied to the package hash; it is not self-reported by the plugin author. It certifies **contract/package conformance only — not a security audit or trustworthiness**. Permissions, risk classes, and confirmation policy remain separate and still apply.

### 5. Host capability bridge

The only OS-facing API available to WASM plugins. Capabilities are grouped by resource and checked against the plugin's declared permissions.

Initial capability groups:

- `timers.*` — create/list/get/cancel via Sailfish timed (D-Bus); PC test backend for development
- `notes.*` — Sailfish Jolla Notes SQLite database: list/search/get/create/append (preserves `pagenr`/`color`, no delete in v1)

Future groups are out of scope until the application itself is ready (calendar, alarms, email, notifications, constrained HTTP, etc.).

Capabilities are added deliberately; a plugin cannot call arbitrary D-Bus, shell, or filesystem APIs unless the host exposes a dedicated capability for it. Each capability validates its own arguments and enforces boundaries/permissions on the host side, independently of the plugin's validation.

### 6. MCP plugins

A plugin package contains:

- a manifest (`mcp.toml` or similar) declaring metadata, runtime, entry point/bins, architectures, contract version, and permissions
- the plugin artifact: `.wasm` for primary plugins, or per-arch executables for native fallback
- generated/embedded documentation exposed through its `<resource>_help` tool

Plugins validate and execute their own tool calls; they do not rely on the LLM to pass valid arguments.

### 7. Permission and confirmation model

Confirmations are **per-tool / per-risk**, not blanket per-MCP. Routine read-only operations do not prompt.

Working policy:

| Class | Examples | Behavior |
|---|---|---|
| Read-only | `timers_list`, `notes_search`, `notes_get`, `*_help` | No confirmation |
| Routine write | `timers_create`, `notes_create`, `notes_append` | Allowed after capability grant; no per-call prompt by default |
| Destructive / external / irreversible | deleting notes, sending email, bulk cancellation | On-screen confirmation required |
| Permission grant/revoke, plugin install | giving notes.write, installing a plugin | Trusted host UI only, device unlocked |

Voice input may confirm a low/medium-risk action when policy requires a confirmation, by reading the action back and accepting a clear yes/no. Voice cannot grant or revoke persistent permissions, install plugins, or approve destructive/irreversible actions. The permission sheet is generated by the trusted host UI, never by the LLM.

### 8. Documentation generation

Single source of truth is the Rust plugin source:

- doc comments on tool types/handlers
- JSON Schema generated from the same types (`schemars` or equivalent)
- examples and error cases kept with the tool definition

From this, `mcp-lint` / the plugin SDK generates:

- human developer documentation (Markdown)
- embedded help payload returned by `<resource>_help`
- typed glue and conformance checks

`tools/list` also carries concise descriptions/schemas for the LLM's normal tool context. `<resource>_help` is the on-demand detailed reference (usage notes, examples, constraints, error codes) so the model does not need all documentation in every prompt.

## Tool-call flow

1. User enters text or voice-transcribed text: “Set a timer for 5 minutes.”
2. Core sends the prompt with the complete resource-grouped tool catalog, descriptions, strict schemas, and help/error instructions to the local LLM (current time/timezone injection is planned).
3. For recognized commands (D-044), the explicit deterministic fast path proposes the tool call or quick reply directly (still validated/executed by Core + MCP). Otherwise the LLM proposes a tool call (e.g. `timers_create`), asks `<resource>_help` first when unsure, or replies directly. There is no hidden heuristic layer around the LLM; the fast path is documented and tested.
4. Core checks tool existence, plugin permission, and policy/risk.
   - If a confirmation is required: ask via trusted confirmation path; abort on no/ambiguous.
   - If no confirmation is needed: continue.
5. Plugin validates arguments and semantics. Invalid calls return a structured error with `field` and a recovery `Hint:`; the core may give the model a limited retry.
6. Plugin executes via host capability (e.g. timed).
7. Result/error is logged and returned to the LLM (Markdown help payloads are unwrapped for readability).
8. LLM gives the user-facing reply. A hard step limit prevents loops (wall-clock timeout/cancel remains open).

## MVP development plan

Stage 0 — documentation and contract:
- finalize and freeze `MCP_CONTRACT.md` v0.1 (`docs/contracts/0.1.md`)
- settle manifest schema, risk annotations, host capability names
- define `mcp-lint` checks and doc generation flow
- define the contract-version support matrix and deprecation policy

Stage 1 — PC text prototype:
- Cargo workspace with core, CLI, model adapter, policy/confirmation layer
- `timers` and `notes` MCP plugins against the contract
- mock/local LLM loop tests + one real local model test

Stage 2 — plugin runtime:
- WASM plugin loader / host bridge
- native fallback manifest handling
- `mcp-lint` validation and generated docs/help
- multi-version contract registry/validator tests

Stage 3 — Sailfish:
- Sailfish frontend
- real timed D-Bus backend for timers
- on-device notes path and packaging
- then voice (STT/TTS) and more plugins

## Inspirations and lessons

- **Home Assistant Assist**
  - replaceable pipeline stages; explicit exposure/allowlist; per-entity permissions; service/tool registry; MCP server/client integrations.
  - Lesson: keep capability exposure and policy outside the conversational model.
- **Rhasspy / Wyoming**
  - local voice services separated behind clean protocols.
  - Lesson: keep STT/TTS/model runtimes replaceable; no distributed architecture needed on day one.
- **OpenVoiceOS / Mycroft**
  - community skill manifest/lifecycle lessons.
  - Lesson: avoid building a generic message bus and oversized skill framework in v1; MCP + strict contract is the extension boundary.
