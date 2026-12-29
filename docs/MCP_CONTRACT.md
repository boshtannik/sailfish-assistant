# MCP Contract v0.1

Status: current contract version `0.1`. **Frozen snapshot:** [`docs/contracts/0.1.md`](contracts/0.1.md). Future contract versions will be snapshotted alongside it and remain supported concurrently.

This contract defines the shared, strict parts of every assistant MCP plugin. Domain-specific resources and fields are allowed, but the shared structure is enforced by `mcp-lint`.

## 1. Names and vocabulary

Tool names use `<resource>_<verb>`.

- `<resource>` is the plugin `id` from the manifest: lowercase `[a-z][a-z0-9_]*`.
- `<verb>` comes from the shared vocabulary below.
- The full tool name matches `^<id>_[a-z][a-z0-9_]*$`.

Standard verbs for v0.1:

| Verb | Meaning |
|---|---|
| `help` | Return generated usage documentation (required meta-tool) |
| `list` | List items, optionally filtered |
| `get` | Fetch one item by opaque `id` |
| `search` | Search items by query |
| `create` | Create a new item |
| `update` | Modify an existing item |
| `append` | Append to an existing item/text stream |
| `delete` | Delete an item (destructive) |
| `cancel` | Cancel a scheduled/active item |
| `send` | Send externally (e.g. email; irreversible/external side effect) |

New verbs require a contract update, not an ad-hoc plugin invention.

Examples:

- `timers_help`, `timers_create`, `timers_list`, `timers_get`, `timers_cancel`
- `notes_help`, `notes_list`, `notes_search`, `notes_get`, `notes_create`, `notes_append`
- future: `email_help`, `email_search`, `email_get`, `email_send`

## 2. Shared arguments and conventions

Use these names and types when applicable:

| Name | Type | Meaning |
|---|---|---|
| `id` | string | Opaque identifier returned by the plugin; never guessed by the model |
| `query` | string | Search/filter text |
| `limit` | integer | Maximum results; default 10, maximum 50 |
| `title` | string | Human-readable title |
| `body` | string | Main text/content |
| `at` | string | RFC 3339 timestamp with timezone offset |

Rules:

- Argument names are `snake_case`.
- Timestamps are RFC 3339 with offset; the core supplies current time and local timezone in the model context.
- Durations are integer seconds when needed (`duration_seconds`).
- IDs are opaque strings; plugins must not require the model to construct them.
- Tool input schemas are strict: unknown fields are rejected (`additionalProperties: false`).
- Result lists are capped; plugins must truncate large content to a documented size.
- The same Rust type derives both the JSON Schema and the validated argument type. The handler also performs semantic validation.
- Host capabilities re-check their own arguments and boundaries on the host side; plugin validation is not the only security check.

## 3. Results and errors

Tool calls return a structured envelope in the MCP result's structured content (plus a short text fallback for compatibility):

Success:

```json
{
  "ok": true,
  "data": {}
}
```

Error:

```json
{
  "ok": false,
  "error": {
    "code": "invalid_argument",
    "message": "duration_seconds must be a positive integer",
    "field": "duration_seconds",
    "retryable": true,
    "details": {}
  }
}
```

Standard error codes for v0.1:

- `invalid_argument`
- `missing_field`
- `not_found`
- `conflict`
- `permission_denied`
- `unavailable`
- `failed`

Plugins validate arguments and semantics **before** any side effect. A failed validation must not partially execute an action.

Error message requirements:

- Every `error.message` must be clear, human- and model-readable, and state what went wrong and, when known, how to fix it (for example which field or argument is invalid). Validation errors should set `field`.
- If the host receives a call for an unknown tool, the error message must list the available tool names and tell the model to use a listed tool or explain to the user that the requested action is not supported, rather than returning only a bare `unknown tool` string.
- `retryable` means the same call may succeed after a transient failure or corrected arguments; a model must not blindly repeat a non-retryable unknown-tool or unsupported-action error. If no available tool can perform the request, the model should tell the user the limitation instead of inventing a tool name.

The model is untrusted with respect to arguments and confirmation. The host/policy layer, not the plugin or model, decides whether user confirmation is required.

## 4. Required `help` tool

Every plugin must expose `<resource>_help`:

- read-only; no confirmation
- optional argument: `tool` (string) to limit docs to one tool
- returns generated Markdown/text documentation for the plugin and its tools

The help payload is generated from Rust doc comments, schemas, and examples at build time. It is not hand-written separately and must not drift from the implementation.

`tools/list` provides concise descriptions and schemas for normal tool discovery; `<resource>_help` provides detailed usage notes, examples, constraints, and error cases on demand.

## 5. Tool annotations and risk

Every tool must declare:

- MCP annotations where applicable (`readOnlyHint`, `destructiveHint`, `idempotentHint`, `openWorldHint`)
- assistant risk class: `read`, `write`, or `dangerous` (exact encoding TBD; must be generated from the tool definition, not written by hand in a separate file)

Working risk policy:

- `read`: no confirmation
- `write`: no per-call confirmation by default once capability is granted; policy may require confirmation for exceptional cases
- `dangerous` (delete, send, bulk/irreversible/external side effects): trusted on-screen confirmation

Persistent permission grants/revocations and plugin installation are host UI operations and are never confirmed by voice or by the LLM.

## 6. Manifest (`mcp.toml`, draft)

WASM plugin (primary):

```toml
contract = "0.1"
id = "notes"
name = "Notes"
version = "0.1.0"
description = "Plain-text notes"
license = "MIT"

runtime = "wasm"
entry = "notes.wasm"
architectures = ["wasm32"]

permissions = ["notes.read", "notes.write"]
```

Native fallback:

```toml
contract = "0.1"
id = "example"
name = "Example"
version = "0.1.0"

runtime = "native"
architectures = ["aarch64", "armv7hl", "x86_64"]
bins = { aarch64 = "bin/example-aarch64", armv7hl = "bin/example-armv7hl", x86_64 = "bin/example-x86_64" }

permissions = ["example.read"]
```

Architecture names use Sailfish/RPM-style names; the host maps them to Rust target triples internally. A WASM package is architecture-independent and must not require per-arch builds.

Permission identifiers must come from the host capability registry. Unknown permission names are a lint error.

## 7. `mcp-lint` / contract compiler

`mcp-lint` is a strict static validator and generator in the spirit of the `.qui` compiler.

To let `mcp-lint` inspect a package without needing to execute arbitrary plugin code, the plugin build emits generated tool metadata (JSON schema, names, annotations, risk classes, help data) alongside the artifact. `mcp-lint` validates that metadata against the target contract; a runtime conformance test can also run the plugin under the host runtime and verify that its live `tools/list` matches the generated metadata.

`mcp-lint`:

- parses the manifest and generated tool metadata
- checks naming, verb vocabulary, strict schemas, annotations, risk classes, error envelope, and known permissions
- checks runtime/architecture/entry consistency
- verifies the required `<resource>_help` exists, is read-only, and matches generated docs
- errors reject the package; warnings are suggestions only
- emits developer Markdown docs and embedded help payloads from the Rust source
- ships validators for every supported contract version and can check a package against its declared version

Initial command shape (TBD):

```text
mcp-lint check <package>
mcp-lint check <package> --contract 0.1
mcp-lint check <package> --format json
mcp-lint docs <package> --out docs/mcp
```

### Install-time badge

When a new/downloaded package is plugged in, the host runs the equivalent of `mcp-lint check` locally against the package before enabling it. The plugin details/install UI displays a badge derived from that result, e.g. `mcp-lint ✓ · contract 0.1 · WASM (all architectures)` (plus separate device-architecture compatibility). A failed lint shows diagnostics and keeps the package disabled/refused.

The badge is computed from the package and tied to its hash; it must not be self-asserted by the plugin. It means **contract conformance only**, not a security review or guarantee of safe behavior. Permission grants and risk confirmations are still governed separately.

## 8. Versioning and compatibility

The contract uses a `MAJOR.MINOR` version declared exactly in the manifest (`contract = "0.1"`). One plugin package targets one contract version.

### Incremental versions

- Contract versions progress incrementally: `0.1`, `0.2`, `0.3`, …
- **Additive changes** increment `MINOR` (new optional fields, new shared verbs, new capabilities).
- **Breaking changes** increment `MAJOR` and require an explicit migration/compatibility decision.
- Once a version is frozen, its specification is snapshotted under `docs/contracts/<version>.md` and not edited in place.

### Host support for multiple versions

- The host maintains a registry of contract validators/adapters and supports **all active contract versions concurrently**.
- Adding support for `0.2` or `0.3` does not remove support for `0.1`; existing plugins continue to load and run unchanged.
- A plugin declares its contract version; the host dispatches validation and any needed adaptation through the matching version handler.
- New plugins can target the newest available contract; older community plugins do not need to be rewritten for each release.
- Removing a contract version requires an explicit deprecation decision, an announced support window, and a documented migration path.

### Compatibility versus extension

- **Strict core:** names, shared arguments, envelopes, error codes, permissions, manifest fields, runtime/architecture rules.
- **Extensible edges:** new resources, resource-specific arguments, domain-specific fields inside `data`, and new shared verbs introduced through a contract version update.
- The host checks the declared contract version at install/load and rejects unsupported packages with a clear diagnostic.
- `mcp-lint` can validate a package against any supported version, not only the latest one.

## 9. Open points

- exact host capability names and API (timers/notes first)
- exact Rust SDK shape and macro/derive API
- WASM runtime choice (`wasmi` vs `wasmtime`) and host ABI details
- exact encoding of risk class/annotations in generated metadata
- real model benchmark and tool-call test harness
