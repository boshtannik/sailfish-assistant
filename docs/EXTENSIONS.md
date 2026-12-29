# Extensions (English PoC, release 64+)

The Sailfish Assistant PoC no longer uses an LLM or MCP tool-calling prompt in the app. One shared Rust rule parser lives in the app; extensions supply declarative English rules and a sandboxed WASM action binary. The bundled `timers`/`notes`/`time` built-ins are the only rules-only packages allowed to use host built-in actions; external skills must ship their own WASM module and may only reference their own declared actions.

**Rule language v2:** Templates are a versioned declarative DSL (`language_version = 2`; legacy `1` packs remain accepted as a checked subset) with compiler checks, static argument validation, JSON AST output and runtime predicate guards. Version 2 adds `[is]` definitions, per-command `if` guards (`all`/`any`/`not`, comparisons, `fact`, host state predicates), and optional `else` branches (alternate action, message-only, or implicit silent no-op). Use `rulesc check` to validate, `rulesc ast` to inspect expanded AST, and `rulesc match [--fact name=value]` to test raw sentences/lists including guard branches. See [`docs/RULES_LANGUAGE.md`](RULES_LANGUAGE.md) for the full grammar, slot/capture shapes, guard/predicate layer, AST schema, error behavior, and tooling.

## Package layout

External extensions use the directory/package layout under `~/.local/share/sailfish-assistant/extensions/<id>/`. The three bundled rules-only packages — `notes`, `time`, and `timers` — are defined in Rust (`templates.rs`) and loaded directly in memory; they no longer write `commands.en.toml`/`extension.toml` package dirs. Deleted built-ins are remembered in `.deleted-builtins` (legacy seeded built-in dirs are removed during migration). Their IDs are reserved and their commands can only use that built-in's host actions. Every external/third-party skill must provide its own WASM action module and declare its own actions:

```text
extensions/hello-example/
  extension.toml       # id, name, version, description, runtime = "wasm", entry = "extension.wasm", actions
  commands.en.toml     # English parsing rules referencing only this skill's actions
  extension.wasm       # required sandboxed WASM action binary for external skills
```

Example `extension.toml`:

```toml
id = "hello-example"
name = "Hello Example"
version = "0.1.0"
description = "Example extension with rules and a WASM action."
runtime = "wasm"
entry = "extension.wasm"
actions = ["hello_greet"]
permissions = []
```

Example `commands.en.toml`:

```toml
locale = "en"

[[commands]]
name = "hello"
action = "hello_greet"
patterns = [
  "(say hello|hello) [to {name:rest}]",
  "greet {name:rest}",
]
arguments = { name = "{name|world}" }
reply = "{result.message}"
```

Optional v2 guard/definitions/else example (same external skill, actions must be in its own `actions` list):

```toml
language_version = 2
locale = "en"

[is]
polite = true

[[commands]]
name = "hello"
action = "hello_greet"
patterns = ["greet {name:rest}"]
arguments = { name = "{name}" }
reply = "{result.message}"
if = 'all($polite, not(equals($name, "nobody")))'
else = { reply = "I won't greet that name." }   # `otherwise` is an accepted alias
```

**Built-in templates:** compiled from typed Rust builders in memory; external skills still ship `commands.en.toml` + `extension.wasm`. `extension.toml` remains package metadata for external skills.

**Grammar diagnostics/generator:** `rulesc grammar [--json] [--strict] <file>` and
`rulesc generate [--stats] [--permissive] <file>` preview grammar-aware warnings/generation;
`--permissive` disables all grammar filtering. Runtime matching stays permissive by default,
so poor-grammar/ASR templates continue to match. Built-in extension templates are authored
in typed Rust (`assistant-extensions/src/templates.rs`) and exported to `commands.en.toml`
when seeded.

**Shared semantic groups:** every pack can use host standard lexicons such as `@article`, `@ownership`, `@prep_to`/`@prep_over`/`@prep_under`, `@verb_positive`/`@verb_negative`, `@verb_cancel`, `@verb_show`, `@verb_query`, etc. without redeclaring raw word lists; local `[lexicons]` override a standard group of the same name. AST output preserves the `group` name on lexicon alternatives. See `docs/LANGUAGE_NOTEBOOK.md` for the ontology notes and `docs/RULES_LANGUAGE.md` for the full list.

Pattern syntax (shared Rust parser on the host):

- literal words, case-insensitive
- alternatives: `(write|create|make)`
- optional words/phrases: `[a|the]`, `[to {title:rest}]`
- named **lexicons** (reusable word/phrase classes) and **macros** (reusable pattern fragments) defined once per `commands.en.toml` and referenced as `@name`:

```toml
locale = "en"

[lexicons]
article = ["a", "an", "the", "my"]
append_verb = ["add", "append", "extend"]
last_word = ["last", "latest", "newest"]

[macros]
last_note = "[@article] @last_word note"

[[commands]]
name = "note_append"
action = "notes_append_latest"
patterns = [
  "@append_verb @last_note (with|by) {body:rest}",
  "@append_verb {body:rest} (to|into) @last_note",
]
arguments = { body = "{body}" }
reply = "Note {result.note.id} updated."
```

- slots: `{name}` (one word), `{name:rest}` (one or more words; can appear mid-pattern), `{name:number}`, `{name:duration}` (`5 seconds`, `half an hour` → `{seconds: N}`), plus **typed host parsers**:
  - `{name:date}` — relative date phrase (`tomorrow`, `in a few months`, `a week ago`, `after a week`) → `{days, months, years}`
  - `{name:clock}` — clock phrase (`6 am`, `6 in evening`, `6:30 pm`, `six thirty pm`, `noon`) → `{hour, minute, second, period}`
  - `{name:time_offset}` — relative time (`in 2 hours`, `30 minutes ago`, `after half an hour`) → `{seconds}`
  - `{name:digits}` — one positive numeric id token, captured as string (avoids treating words like `to` as note ids)
- argument bindings map slots to action arguments: `"{duration.seconds}"`, `"{clock.hour}"`, `"{title|Timer}"` (fallback after `|`); an object slot can also be passed whole (`"{when}"`) for typed actions
- reply template can use `{result....}` fields from action data; otherwise a built-in formatter is used for built-in actions

Specificity scoring prioritizes required literal words (100 each), typed/structured slots (10 × slot weight), total literal structure (5 each), and required literal characters; optional words provide small tie-breaking preference without overpowering required anchors or typed slots.

**Host/skill boundary:** The parser, fuzzy fallback, typed parsers and host built-in actions live in Rust on the host and are verified by the Rust compiler. Skills/extensions provide only their own declarative templates (lexicons/macros/patterns scoped to their own file), their own WASM action binary, and manifest metadata; they do not ship parser code. An external skill may only reference actions declared in its own `actions` list and implemented by its own WASM module — referencing built-in actions (`notes_*`, `timers_*`, `system_*`) or another skill's actions is rejected, and built-in IDs (`timers`, `notes`, `time`) are reserved. There is deliberately no cross-skill dependency or shared action registry layer. When an extension is installed or loaded, the host validates it before accepting it: TOML syntax, unknown/recursive macros or lexicons, unknown slot types, duplicate commands, unknown/undeclared actions (including `else.action`), built-in action conflicts, reserved IDs, conflicting action owners, malformed guards, undefined guard references, missing definition paths, invalid `else` bindings, and WASM/module errors all reject the install or show the extension in error state with the exact message in Extensions. Valid packages are plugged in immediately and reloaded live.

Built-in actions available to built-in rule packs (per-pack allowlists apply):

`timers_create`, `timers_wake`, `timers_list`, `timers_get`, `timers_cancel`, `notes_create`, `notes_list`, `notes_search`, `notes_get`, `notes_append`, `notes_append_latest`, `notes_remove_text`, `notes_delete`, `notes_read_latest`, `system_time`, `system_date`, `system_reply`.

Guard predicates available in v2 packs: built-ins from `BuiltinProvider` (`fact`, `equals`/`not_equals`, `greater`/`less` and `*_or_equal`, `contains`, `exists`/`is_present`, `is_null`, `is_empty`), read-only `file_exists(path)`, and app-state predicates `note_exists(id)` and `timer_active(id)`/`timer_exists(id)`. `rulesc match --fact name=value` supplies facts for template testing; the app runtime exposes no dynamic facts by default (use `[is]` definitions for constants). Guards are evaluated after pattern selection; false/error uses `else` or an implicit empty no-op, and `notes_delete` from any branch still requires explicit confirmation.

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

`timers_wake` accepts either a duration (`wake me up in 40 minutes`, `after an hour`, `after 1 hour 30 minutes`, `half an hour`, bare units like `hour`) or a clock phrase (`6 am`, `6 pm`, `6 in morning`, `6 in evening`, `6:30 pm`, `18 30`, `six thirty pm`, `noon`, `midnight`). Durations create a countdown timer; clock phrases create a one-shot alarm scheduled for the next occurrence. On Sailfish, timers and alarms are written to `timed` in Sailfish Clock's `nemoalarms` event format with an extra lowercase `creator=sailfish_assistant` tag: timers appear in Clock → Timers, alarms appear in Clock → Alarms, and the assistant still lists/cancels only its own tagged events. Rewriting or deleting them in Clock remains possible.

### Clarification for missing or ambiguous arguments

If a matched command cannot run because a required value is missing, invalid, or not found, the runtime asks a short clarifying question instead of showing a technical `action failed: ... Hint:` error:

- Note id errors (`notes_append`, `notes_get`) list recent notes (`[id] title`) and ask which note; the user can answer with a note id, a unique phrase from a note body, or `last note`.
- Timer id errors (`timers_get`, `timers_cancel`) list active timers and ask which timer; the user can answer with a timer id or words from its title. `stop/cancel the timer` / `stop it` without an id resolves automatically when exactly one timer is active; with multiple active timers it asks which one. Timer titles strip `to/for/about [a/an/the]` connectors (`set a timer for 10 seconds for a tea` → title `tea`).
- Missing note body/search query/duration/timer title ask for just that value.
- Any other action/template with a missing or invalid field gets a generic field clarification (including WASM extension actions).
- The pending clarification is remembered for the next turn: ambiguous phrase matches list the candidates and ask again. Every clarification/deletion prompt includes a cancel hint (`Say "cancel" to stop.` or `no to cancel`), and any pending state can be cancelled with `cancel`, `cancel that/it/this`, `never mind`, `forget it`, `stop`, `skip`, `no`/`nope`, `leave it`, etc. (punctuation-insensitive); issuing a new command abandons the pending question and runs normally.
- Phrase search/delete normalization also ignores articles and common English inflections (`delete note about buying the bicycle` finds a note containing `buy a bicycle`). Multiple phrase matches can be deleted together by replying `all of them` / `both of them`, followed by the normal confirmation listing all ids/titles.
- **Note editing:** `append that note to <text>` / `extend this note with <text>` target the recent-note context like `delete that note` does. `delete <text> from note <id>` / `from the last note` / `from that note` (or `remove line/text <text> from ...`) invokes `notes_remove_text`, which matches the phrase/line with article/plural/homophone tolerance (e.g. `by a bicycle` finds `buy a bicycle`), asks explicit yes/no confirmation after verifying the text exists, then removes it from the note body preserving id/pagenr/color. Missing note ids use the normal note clarification; absent text replies clearly without editing.
- **Destructive note deletion** (`notes_delete`) always asks for explicit confirmation (`Delete note 45 ("buy the butter")? Say yes to confirm or no to cancel.`) before touching the database. Targets can be a numeric id, `this`/`current`/`recent` note (last note read/created/appended in this session), `last edited note` (last created/appended), `last note`, or a phrase (`delete note containing milk` / `about ...`); multiple phrase matches ask which note first. ASR `delay` is accepted as a delete verb because of the confirmation guard. Context is session-local and cleared for a deleted note.

## WASM action ABI

A WASM extension exports:

- `memory`
- `alloc(len: i32) -> i32`
- `dealloc(ptr: i32, len: i32)`
- `invoke(req_ptr: i32, req_len: i32) -> i64`

Request JSON:

```json
{"action":"hello_greet","arguments":{"name":"Alice"}}
```

Response JSON is a `ToolResult`-shaped envelope:

```json
{"ok":true,"data":{"message":"Hello, Alice!"}}
```

or `{"ok":false,"error":{"code":"failed","message":"..."}}`. The host enforces a Wasm fuel budget (`10,000,000`), 1 MiB request limit, 4 MiB response limit, bounds checks and envelope validation. Host capability imports/permissions are not yet exposed to extension WASMs in this PoC.

## Install and delete from the app

Open **Extensions** (pull-down menu on chat):

- Each loaded extension shows name/id/version, description, runtime, actions, command rules, and a **Delete extension** button (seeded built-in `timers`, `notes`, and `time` can be deleted too; the marker keeps deleted ones deleted). Deleting removes its directory and reloads all rules.
- Pull down → **Install extension…** accepts:
  - `/path/to/extension.zip` or `/path/to/extension.tar.gz` downloaded on the phone
  - an extracted package directory path
  - an `https://…` URL downloaded with `curl` (archive must be `.zip` or `.tar.gz`)
- The archive must contain `extension.toml` at its root or inside one top-level directory. Packages with duplicate ids/actions or invalid rules are rejected before install; errors appear on the Extensions page.
- Installed extensions load immediately on success and appear in the same list; rules participate in parsing immediately.
- Bundled built-in rules are refreshed when a release bumps them (marker generation `builtin-rules-2`), but only for directories that still exist — deleted built-ins stay deleted; downloaded extensions are untouched.

## Build/install the example

```bash
./examples/wasm-extension-example/build_package.sh
# produces examples/wasm-extension-example/hello-example.zip
# copy the zip to the phone and use Extensions → Install extension… with its path/URL,
# or manually extract package/* into ~/.local/share/sailfish-assistant/extensions/hello-example/
```

Try: `say hello to Alice` → action `hello_greet` in the example WASM → `Hello, Alice!`.
