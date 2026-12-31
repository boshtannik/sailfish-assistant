# Extensions (English PoC, unified WASM packages)

The Sailfish Assistant PoC no longer uses an LLM or MCP tool-calling prompt in the app. One shared Rust rule parser/compiler lives in the host (`assistant-extensions`), while **every extension — bundled out-of-box `notes`, `time`, `timers`, `alarms` and community skills alike — is a self-contained WASM extension package**. An extension supplies its English template (embedded in its WASM as `rules_json`) and its actions (`invoke`), and calls host resources only through the permission-gated `sailfish.capability` import. There are no in-memory hard-coded built-in rules and no TOML template files.

**Rule language v2:** Templates are a versioned declarative language (`language_version = 2`; legacy `1` packs remain accepted as a checked subset) with compiler checks, static argument validation, JSON AST output and runtime predicate guards. Version 2 adds definitions (`[is]`/`definitions`), per-command `if` guards (`all`/`any`/`not`, comparisons, `fact`, host state predicates), and optional `else` branches (alternate action, message-only, or implicit silent no-op). Templates are authored in Rust with typed builders from `assistant-extension-sdk`; the compiled WASM exports the resulting template JSON via `rules_json()`. Use `rulesc check`/`rulesc ast`/`rulesc match`/`rulesc grammar`/`rulesc generate` against either an extension package directory or a standalone JSON template exported with `template_json()`/`encode_rules()`. See [`docs/RULES_LANGUAGE.md`](RULES_LANGUAGE.md) for the full grammar, slot/capture shapes, guard/predicate layer, AST schema, error behavior, and tooling.

## Package layout and bundled extensions

All extensions use the same directory/package layout under `~/.local/share/sailfish-assistant/extensions/<id>/`:

```text
extensions/hello-example/
  extension.toml       # metadata: id, name, version, description, runtime = "wasm", entry = "extension.wasm", actions, permissions
  extension.wasm       # sandboxed WASM module embedding the template (rules_json) + actions (invoke)
```

The bundled `notes`, `time`, `timers`, and `alarms` extensions are built from Rust crates in `extensions/{notes,time,timers,alarms}/`:

- `src/templates.rs` defines the template with typed `RulePackBuilder`/`CommandBuilder` (`language_version`, lexicons, macros, definitions, features, commands, replies, guards/else).
- `src/lib.rs` implements actions by calling host capabilities and exports `alloc`/`dealloc`/`invoke`/`rules_json` via `export_extension!`.
- `package/extension.toml` and `package/extension.wasm` are the checked-in built artifacts embedded in the app and materialized into the user extensions directory as normal packages (`builtin-wasm-9` seed marker). They load through the same extension scanner/WASM runtime as downloaded extensions.
- Deleted bundled extensions are remembered in `.deleted-builtins` and their package directories are removed; they stay deleted across restarts. Bundled IDs (`notes`, `timers`, `alarms`, `time`) are reserved for external installs.

Run `tools/build-extension-packages.sh` after changing any extension Rust template/action code to rebuild all package WAsm binaries (the `${target}` `wasm32-unknown-unknown` target must be installed). The example package can also be built alone with `examples/wasm-extension-example/build_package.sh`.

### Template authoring in Rust

Developers define templates directly in Rust using `assistant-extension-sdk`:

```rust
use assistant_extension_sdk::{CommandBuilder, RulePackBuilder, RulePackSpec};

pub fn template() -> RulePackSpec {
    RulePackBuilder::new(2, "en")
        .lexicon("greeting", &["say hello", "hello", "greet"])
        .definition("polite", true.into())
        .command(
            CommandBuilder::new("hello", "hello_greet")
                .patterns(&[
                    "@greeting",
                    "@greeting {name:rest}",
                    "@greeting [to {name:rest}]",
                ])
                .arguments(&[("name", "{name|world}")])
                .reply("{result.message}")
                .condition("$polite")
                .otherwise(assistant_extension_sdk::ElseBranchSpec {
                    reply: Some("Not polite right now.".to_string()),
                    ..Default::default()
                }),
        )
        .build()
}
```

The crate exports `template_json()` for tooling and `export_extension!(handle, template)` in its WASM build. `handle(action, arguments) -> ToolResult` dispatches actions; capability calls use `host_call("notes.create", arguments)`, etc. The host compiler still validates every template (syntax, version, macros/lexicons, slots, argument bindings, guards, `else` branches) when compiling `rules_json`, and rejects invalid packages on install/load.

### Example package manifest and behavior

`extension.toml`:

```toml
id = "hello-example"
name = "Hello Example"
version = "0.1.0"
description = "Example extension with a Rust-built English template embedded in a WASM action binary."
runtime = "wasm"
entry = "extension.wasm"
actions = ["hello_greet"]
permissions = []
```

`say hello to Alice` → action `hello_greet` in WASM → `Hello, Alice!`. The template JSON equivalent of the Rust builder above is:

```json
{
  "language_version": 2,
  "locale": "en",
  "lexicons": { "greeting": ["say hello", "hello", "greet"] },
  "definitions": { "polite": true },
  "commands": [{
    "name": "hello",
    "action": "hello_greet",
    "patterns": ["@greeting", "@greeting {name:rest}", "@greeting [to {name:rest}]"],
    "arguments": { "name": "{name|world}" },
    "reply": "{result.message}",
    "if": "$polite",
    "else": { "reply": "Not polite right now." }
  }]
}
```

While developing from a Rust crate you can either run `rulesc check path/to/package` / `rulesc match path/to/package "sentence"` against the built package, or write `template_json()` to a `.json` file and pass that to `rulesc`.

**Shared semantic groups:** every template uses host standard lexicons such as `@article`, `@ownership`, `@demonstrative`/`@demonstrative_singular`, `@recent`, `@prep_to`, `@prep_from`, `@prep_with`, `@prep_topic`, `@prep_of`, `@prep_search`, `@prep`/`@preposition` umbrella, `@prep_over`/`@prep_under`, `@verb_positive`/`@verb_negative` (aliases `@verb_good`/`@verb_bad`/`@good_verbs`/`@bad_verbs`), `@verb_create`, `@verb_remove`, `@verb_cancel`, `@verb_show`, `@verb_query`, etc. Templates should reference these groups (or named local groups composed from them) rather than raw inline word lists like `(to|into)` or `(delete|remove)`; for example `@prep_to`, `@prep_with`, `@verb_cancel` (which includes `eliminate`) and `@demonstrative_singular`. Local lexicons can add domain words or compose standard tokens (e.g. notes' `delete_verb` combines `@verb_remove` with the ASR alias `delay`). AST/trace output preserves group names on lexicon alternatives. `rulesc check` emits opposite/converse hints (e.g. uses `@prep_to` without `@prep_from` or `@verb_good` without `@verb_bad`). Use `rulesc trace` / `rulesc tui` to inspect group expansion and per-node matching (press `h`/`?` in TUI for the legend); see `docs/PARSER_DEBUGGER.md`, `docs/LANGUAGE_NOTEBOOK.md` and `docs/RULES_LANGUAGE.md`.

Pattern syntax (shared Rust parser on the host):

- literal words, case-insensitive
- alternatives: `(write|create|make)`
- optional words/phrases: `[a|the]`, `[to {title:rest}]`
- named **lexicons** (reusable word/phrase classes) and **macros** (reusable pattern fragments) referenced as `@name` (defined in the Rust template via `.lexicon` / `.macro_`)
- slots: `{name}` (one word), `{name:rest}` (one or more words; can appear mid-pattern), `{name:number}`, `{name:duration}` (`5 seconds`, `half an hour` → `{seconds: N}`), plus typed host parsers:
  - `{name:date}` — relative date phrase (`tomorrow`, `in a few months`, `a week ago`, `after a week`) → `{days, months, years}`
  - `{name:clock}` — clock phrase (`6 am`, `6 in evening`, `6:30 pm`, `six thirty pm`, `noon`) → `{hour, minute, second, period}`
  - `{name:time_offset}` — relative time (`in 2 hours`, `30 minutes ago`, `after half an hour`) → `{seconds}`
  - `{name:digits}` — one positive numeric id token, captured as string
- argument bindings map slots to action arguments: `"{duration.seconds}"`, `"{clock.hour}"`, `"{title|Timer}"` (fallback after `|`); an object slot can also be passed whole (`"{when}"`)
- reply templates can use `{result....}` fields from action data; built-in extension actions return a `message` field and template replies use `{result.message}` (host fallback for extensions without a reply template is `data.message`, otherwise `Done.`)

Specificity scoring prioritizes required literal words (100 each), typed/structured slots (10 × slot weight), total literal structure (5 each), and required literal characters; optional words provide small tie-breaking preference without overpowering required anchors or typed slots.

### Host/runtime boundary and capabilities

The parser, fuzzy fallback, typed parsers, compiler, clarification/confirmation flow and capability backends live in Rust in the host (`assistant-extensions`, `assistant-capabilities`). Extensions provide only their template (in WASM `rules_json`), their actions (`invoke`), manifest metadata, declared actions and declared permissions; they never ship parser code.

When an extension loads, the host validates it before accepting it: manifest TOML and safe id, `runtime = "wasm"`, entry path, loadable WASM module, exported ABI including a valid `rules_json` template, template language version/macros/lexicons/slots/argument bindings/duplicate commands/guards/definitions/else bindings, duplicate declared actions, action ownership conflicts across extensions, every used action (including `else.action`) present in that extension's own `actions` list, known permission names, and reserved built-in IDs for installs. Valid packages plug in immediately and reload live; errors appear on the Extensions page.

Extension policy is uniform: there are no special built-in allowlists or host action names. Every action belongs to exactly one extension and runs in that extension's WASM; borrowed actions from another extension are rejected. Host resources are reached only through permission-gated capabilities:

| Capability | Permission | Notes |
|---|---|---|
| `notes.list`, `notes.search`, `notes.get`, `notes.read_latest` | `notes.read` | Jolla Notes SQLite backend |
| `notes.create`, `notes.append`, `notes.append_latest`, `notes.remove_text`, `notes.delete` | `notes.write` | destructive flows still require host yes/no confirmation |
| `timers.list`, `timers.get` | `timers.read` | countdown timers only (Sailfish `timed` backend) |
| `timers.create`, `timers.cancel` | `timers.write` | countdown timers only |
| `alarms.list`, `alarms.get` | `alarms.read` | wake-up alarms only |
| `alarms.wake`, `alarms.cancel` | `alarms.write` | wake-up alarms only |
| `system.time`, `system.date` | `system.read` | device clock/calendar helpers |

Bundled manifests declare exactly the permissions they need (`notes`: read+write; `timers`: read+write; `alarms`: read+write; `time`: `system.read`). A capability call without the matching manifest permission fails with `permission_denied` before any side effect. Manifest permissions are validated against the known set (`notes.read`, `notes.write`, `timers.read`, `timers.write`, `alarms.read`, `alarms.write`, `system.read`). Host runtime confirmations gate destructive note deletion/text removal and clarification prompts resolve missing/ambiguous ids/fields; guards are evaluated after pattern selection, false/error uses `else` or implicit empty no-op.

### Grammar diagnostics/generator

`rulesc grammar [--json] [--strict] <template.json | extension-dir>` and `rulesc generate [--stats] [--permissive] <template.json | extension-dir>` preview grammar-aware warnings/generation; `--permissive` disables grammar filtering. Runtime matching stays permissive by default, so poor-grammar/ASR templates continue to match. Templates are authored in typed Rust in each extension crate and embedded into `extension.wasm`; use `rulesc` on the package directory or an exported template JSON. For explainable parse traces (aligned chart of raw input, parsed tokens, bottom AST leaves/slots, higher group/optional layers and template, with per-node confidence, ambiguity, incomplete-sentence failed node and candidate rank) use `rulesc trace` or the interactive `rulesc tui` with multiple templates and an examples file; see `docs/PARSER_DEBUGGER.md`. At runtime, high-confidence approximate matches still execute immediately; borderline approximate matches ask `Did I understand you right? ... yes/no`, and ambiguous/below-threshold candidates can be offered as `Did you mean ...?` choices.

Guard predicates available in v2 packs: built-ins from `BuiltinProvider` (`fact`, `equals`/`not_equals`, `greater`/`less` and `*_or_equal`, `contains`, `exists`/`is_present`, `is_null`, `is_empty`), read-only `file_exists(path)`, and app-state predicates `note_exists(id)`, `timer_active(id)`/`timer_exists(id)` (timers only), and `alarm_active(id)`/`alarm_exists(id)` (alarms only). `rulesc match --fact name=value` supplies facts for template testing; the app runtime exposes no dynamic facts by default (use definitions for constants). Guards are evaluated after pattern selection; false/error uses `else` or an implicit empty no-op, and `notes_delete` from any branch still requires explicit confirmation.

### Approximate (best-fit) matching

Rules are first tried as exact template matches (all tokens consumed), with the most specific matching pattern winning. If no template matches exactly, the engine runs a second scored pass over every compiled rule and picks the best-fitting template:

- Each template is compiled to a small NFA/DP graph (literals, alternatives, optionals, slots) — optionals and alternatives are not expanded combinatorially.
- Extra input tokens cost confidence (`0.5`, or `0.25` for filler words such as `please`, `pls`, `hey`, `assistant`, `just`, `um`).
- Missing required template words cost `1.0`; near-matched words (typo edit distance / transposition, plural/verb stemming, common homophones like `write`/`right`, `to`/`two`, `read`/`red`) get partial credit (`0.75–0.96`).
- Slots still bind their typed values; `rest` slots absorb arbitrary content at no penalty.
- Confidence is `matched_literal_weight / (required_literal_weight + extra_token_penalty)`. A candidate must reach **76%** confidence.
- Exact matches always win. If two rules with different actions/arguments are within **4%** confidence of each other, the engine returns no match instead of guessing.
- Approximate matches log one line to the app log (`approximate command match (93%): ... -> action`) so they can be audited on device.

This keeps exact grammar deterministic and fast, while tolerating ASR fillers, dropped/added articles, plurals and small transcription typos (e.g. `extend an last node with butter` → append to the last note). The threshold is deliberately conservative; destructive actions still require explicit confirmation.

### Relative dates, times and wake-up alarms

`time` rules cover local and relative date/time questions using the shared number/duration parsers in `rules.rs` plus pure-Rust calendar math in `datetime.rs` (Sailfish's `date` has no `-d`): `tomorrow`, `yesterday`, `day after tomorrow`, `in/after a week`, `in a few months`, `month(s)`, `year(s)`, `a week ago`, `next/last month/year`, and relative clock questions (`in 2 hours`, `30 minutes ago`). Replies use the computed date (`Tomorrow is …`, `Yesterday was …`, `It is …`).

`alarms` is a **separate bundled WASM extension/package** (`extensions/alarms`, actions `alarms_wake`/`alarms_list`/`alarms_get`/`alarms_cancel`, permissions `alarms.read`/`alarms.write`) from the countdown `timers` extension. Its `alarms_wake` action accepts either a duration (`wake me up in 40 minutes`, `after an hour`, `after 1 hour 30 minutes`, `half an hour`, bare units like `hour`) or a clock phrase (`6 am`, `6 pm`, `6 in morning`, `6 in evening`, `6:30 pm`, `18 30`, `six thirty pm`, `noon`, `midnight`), with an optional trailing title (`wake me up in 2 minutes to drink a coffee` → duration 2 minutes, title `drink a coffee`). Both forms create a one-shot clock alarm scheduled for the target local time (duration computes `now + duration` and displays e.g. `wake-up alarm at 06:30`); alarms appear in Clock → Alarms. Countdown timers use `type=countdown` and appear in Clock → Timers. Both are written to `timed` in Sailfish Clock's `nemoalarms` event format with an extra lowercase `creator=sailfish_assistant` tag; the algorithms filter strictly by extension/category: `timers.*` never lists or cancels wake-up alarms, and `alarms.*` never lists or cancels countdown timers (legacy `type=countdown` events titled `Wake up` are treated as alarms). Alarm grammar covers `wake me up ...`, `set an alarm ...`, `alarms`/`wake up alarms`/`show me my alarms`/`what alarms are set`, `cancel the alarm`, `cancel alarm 06:30`, `alarm get 06:30`, etc. Rewriting or deleting events in Clock remains possible. Timer identity labels use the configured **initial duration** (`initial_duration_seconds`) so they stay stable while dictating and answering (`"pull out the pizza" (2 minutes)`, `timer for 2 minutes`). Live remaining time (`duration_seconds`, from `Tick`/`triggerTime - now`) is still used to hide expired countdowns, is accepted when answering, and appears as a supplementary suffix in the `timers` list when it differs (e.g. `"tea" (5 minutes); 4 minutes left`). Clock alarms are identified by fixed set clock time (`wake-up alarm at 06:30`) and do not tick; legacy countdown wake-ups use their initial duration (`wake-up alarm for 40 minutes`). Clarifications keep a snapshot of the exact labels shown so answers stay matchable, and matching accepts live remaining time, configured initial duration, or a leading `for`/`in`; clarification answers also use approximate word matching (homophones/typos such as `Do put in the pizza.` → `to put in the pizza`).

### Clarification for missing or ambiguous arguments

If a matched command cannot run because a required value is missing, invalid, or not found, the runtime asks a short clarifying question instead of showing a technical `action failed: ... Hint:` error:

- **Human-friendly notes:** notes are identified by their quoted first line/title, limited to a few words (8 words / 60 characters, whitespace collapsed; ellipsis when longer), e.g. `"buy the bread"`. Duplicate titles are disambiguated across all notes by creation order (`"buy the bread" (created earlier)` / `(created later)`, or `(created first/second/third of N)`); Jolla Notes has no stored timestamp, so SQLite `rowid` order is used. `notes.*` capability results include `label`, `disambiguator`, `duplicate_index` and `duplicate_total`; raw numeric ids remain internal for actions. Note errors/clarifications list labels and accept a few words from the note, `last note`, or disambiguators such as “earlier”/“later”/“first”/“second”; a unique title phrase also works directly (e.g. `read note buy milk`).
- **Human-friendly timers:** timers are shown by name + **initial configured duration** (`"tea" (5 minutes)`, `timer for 5 minutes`) so identifiers stay stable; the `timers` list adds live remaining time (`; 4 minutes left`) when it differs. Durations use full English words (`1 minute 20 seconds`, `1 hour 30 minutes`), never raw seconds. Timers are disambiguated by name then initial duration; identical labels fall back to creation order (`created earlier`/`created later`). `Timer` metadata includes `kind` (`countdown`/`alarm`), `initial_duration_seconds`, live `duration_seconds`, `alarm_time_seconds` (for clock alarms), `created_ms`, and the computed stable `label`; `timers.list/get/cancel` operate on countdown timers only and `timers.cancel` returns the cancelled timer/label. Timer clarifications list stable timer labels only and accept a name, initial or live duration, or disambiguator. `stop/cancel the timer` / `stop it` / `delete the timer please` without an id resolves automatically when exactly one timer is active; with multiple active timers it asks which timer (never listing alarms). Timer titles strip `to/for/about [a/an/the]` connectors (`set a timer for 10 seconds for a tea` → title `tea`) and may also appear between `timer` and the duration (`set the timer pizza for 5 minutes` → title `pizza`). Indirect-object phrasing (`make me a timer for 20 seconds`, `set me a timer for 20 seconds`) is recognized without capturing `me a` as a title; alarms likewise accept `set me an alarm in 2 minutes`. Timer titles placed before the duration strip an optional `to/for/about` connector and article (`set timer to drink the tea for 4 minutes` → title `drink the tea`). Notes can also be targeted by title phrases without the word `note` for append/delete-list flows (`Append into to-do list to buy bread` appends `buy bread`; `delete to do list` asks confirmation for the matching note).
- **Human-friendly alarms:** wake-up alarms live in their own `alarms` extension and are shown by set clock time (`wake-up alarm at 06:30`, or `wake-up alarm "custom title" at 06:30`; legacy countdown wake-ups show `wake-up alarm for <remaining>`). Alarm clarifications list alarm labels only and accept a set time (`06:30` / `6:30 am`) or title; `cancel the alarm` with one alarm cancels directly and with several asks which alarm. Timer and alarm prompts never mix, and the two extensions/capabilities have separate permissions.
- Missing note body/search query/duration/timer title ask for just that value.
- Any other action/template with a missing or invalid field gets a generic field clarification (including WASM extension actions).
- The pending clarification is remembered for the next turn: ambiguous phrase matches list the candidates and ask again. Every clarification/deletion prompt includes a cancel hint (`Say "cancel" to stop.` or `no to cancel`), and any pending state can be cancelled with `cancel`, `cancel that/it/this`, `never mind`, `forget it`, `stop`, `skip`, `no`/`nope`, `leave it`, etc. (punctuation-insensitive); issuing a new command abandons the pending question and runs normally.
- Phrase search/delete normalization also ignores articles and common English inflections (`delete note about buying the bicycle` finds a note containing `buy a bicycle`). Multiple phrase matches can be deleted together by replying `all of them` / `both of them`, followed by the normal confirmation listing all human labels.
- **Note editing:** `append that note to <text>` / `extend this note with <text>` target the recent-note context like `delete that note` does. `delete <text> from note <id>` / `from the last note` / `from that note` (or `remove line/text <text> from ...`) invokes `notes_remove_text`, which matches the phrase/line with article/plural/homophone tolerance (e.g. `by a bicycle` finds `buy a bicycle`), asks explicit yes/no confirmation after verifying the text exists, then removes it from the note body preserving id/pagenr/color. Missing note ids use the normal note clarification; absent text replies clearly without editing.
- **Destructive note deletion** (`notes_delete`) always asks for explicit confirmation (`Delete note "buy the butter"? Say yes to confirm or no to cancel.`) before touching the database. Targets can be a numeric id, `this`/`current`/`recent` note (last note read/created/appended in this session), `last edited note` (last created/appended), `last note`, or a phrase (`delete note containing milk` / `about ...`); multiple phrase matches ask which note first. ASR `delay` is accepted as a delete verb because of the confirmation guard. Context is session-local and cleared for a deleted note.

## Extension WASM ABI

All extensions (bundled and community) export:

- `memory`
- `alloc(len: i32) -> i32`
- `dealloc(ptr: i32, len: i32)`
- `invoke(req_ptr: i32, req_len: i32) -> i64`
- `rules_json() -> i64` — packed `(ptr << 32) | len` JSON of the Rust-built template (`RulePackSpec`)

Action request JSON:

```json
{"action":"hello_greet","arguments":{"name":"Alice"}}
```

Response JSON is a `ToolResult`-shaped envelope:

```json
{"ok":true,"data":{"message":"Hello, Alice!"}}
```

or `{"ok":false,"error":{"code":"failed","message":"..."}}`. The host enforces a Wasm fuel budget (`10,000,000` per call), 1 MiB request limit, 4 MiB response limit, bounds checks and envelope validation.

### Host capability import

WASM modules may import:

```text
sailfish.capability(req_ptr: i32, req_len: i32, out_ptr: i32, out_cap: i32) -> i32
```

Request JSON is `{"capability":"notes.get","arguments":{"id":"1"}}`; response is a serialized `ToolResult` written into `out_ptr..out_ptr+out_cap`, returning the written length (negative on buffer/protocol failure). The SDK exposes `host_call(capability, arguments)`. The host checks the manifest permission for the capability on every call, locks the shared stores, executes the capability, and returns a structured error on denial/unknown capability. No extension can access notes/timers/alarms/clock without the declared permission.

## Install and delete from the app

Open **Extensions** (pull-down menu on chat):

- Each loaded extension shows name/id/version, description, runtime (`wasm`), actions, command rules, and a **Delete extension** button (bundled `timers`, `alarms`, `notes`, and `time` can be deleted too; the marker keeps deleted ones deleted). Deleting removes its package directory and reloads all rules.
- Pull down → **Install extension…** accepts:
  - `/path/to/extension.zip` or `/path/to/extension.tar.gz` downloaded on the phone
  - an extracted package directory path
  - an `https://…` URL downloaded with `curl` (archive must be `.zip` or `.tar.gz`)
- The archive must contain `extension.toml` at its root or inside one top-level directory. Packages with duplicate ids/actions, undeclared actions, unknown permissions, invalid templates/WASM are rejected before install; errors appear on the Extensions page.
- Installed extensions load immediately on success and appear in the same list; templates/actions participate in parsing/execution immediately.
- Bundled packages are refreshed when a release bumps the seed marker (`builtin-wasm-9`) or when package files are missing; deleted built-ins stay deleted; downloaded extensions are untouched.

## Build/install the example

```bash
./examples/wasm-extension-example/build_package.sh
# or rebuild all bundled + example extension packages:
./tools/build-extension-packages.sh
# produces examples/wasm-extension-example/hello-example.zip
# copy the zip to the phone and use Extensions → Install extension… with its path/URL,
# or manually extract package/* (extension.toml + extension.wasm) into
# ~/.local/share/sailfish-assistant/extensions/hello-example/
```
