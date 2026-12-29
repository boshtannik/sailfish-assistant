# Sailfish Rules Language — v2

A small declarative language for describing English templates and binding them to actions. The parser, type checker, matcher, predicate evaluator and fuzzy fallback live in the Rust host (`assistant-extensions`); users provide only TOML template packs.

**Latest language version:** `2`
**Oldest accepted language version:** `1`
**Host constants:** `RULE_LANGUAGE_VERSION = 2`, `MIN_RULE_LANGUAGE_VERSION = 1`
**Source file:** `commands.en.toml` inside an extension package (or any standalone `.toml` template checked with `rulesc`)
**Compiler/checker/template tester:** `rulesc` (`check`, `ast`, `match`, `language`; packaged at `/usr/bin/rulesc` on Sailfish).

The `language_version` field is the compatibility contract:

- **Version 1** is the original token-template layer: lexicons, macros, patterns, typed slots, commands/actions/arguments/replies. All bundled built-in and example packs still declare `language_version = 1` and continue to load.
- **Version 2** adds the typed semantic layer: `[is]` definitions, per-command `if` predicate guards, and optional `else` branches. New templates should declare `language_version = 2`.
- A pack declaring `language_version = 1` is accepted only for the v1 subset; using v2 fields in a v1 pack is rejected with a clear error instead of silently ignoring a guard. Versions outside `1..=2` are rejected:

```text
unsupported rules language_version 99 (host supports 1..=2)
```

---

## 1. File structure

```toml
language_version = 2
locale = "en"

[lexicons]
# named reusable word/phrase classes referenced as @name
article = ["a", "an", "the", "my"]
append_verb = ["add", "append"]

[macros]
# named reusable pattern fragments referenced as @name
last_note = "[@article] last note"

[is]
# named values referenced as $name in `if` guards (alias table: [definitions])
blocked_folder = "trash"

[is.settings]
enabled = true

[[commands]]
name = "note_append_latest"       # unique within this file
action = "notes_append_latest"    # action name returned to caller
patterns = [
  "@append_verb {body:rest} (to|into) @last_note",
  "@append_verb @last_note (with|by) {body:rest}",
]
arguments = { body = "{body}" }   # capture -> action arguments
reply = "Note {result.note.id} updated." # optional; built-ins have defaults
if = 'all($settings.enabled, not(equals($body, "forbidden")))'
else = { reply = "Appending is disabled or that body is blocked." }
```

Fields:

| Field | Required | Meaning |
|---|---:|---|
| `language_version` | default `2` | Latest DSL version; explicit version recommended |
| `locale` | no | BCP-47-ish tag; currently English |
| `lexicons` | no | map `name -> [pattern-fragment, …]`; each entry is parsed as an alternative |
| `macros` | no | map `name -> pattern-fragment`, expanded inline |
| `is` (alias `definitions`) | no | map `name -> TOML value`; referenced as `$name` in `if` guards (v2) |
| `commands` | yes (can be empty in draft) | intent/rule entries |

Command fields:

| Field | Required | Meaning |
|---|---:|---|
| `name` | yes | unique command name in the pack |
| `action` | yes | primary action name returned to caller |
| `patterns` | yes | non-empty list of template patterns |
| `arguments` | no | map action argument name -> template string rendered from captures |
| `reply` | no | reply template for the primary branch |
| `if` (aliases `when`, `condition`) | no | predicate expression evaluated after pattern capture (v2) |
| `else` (alias `otherwise`) | no | optional branch when `if` is false; omitted means implicit empty/no-op (v2) |

---

## 2. Pattern grammar

Patterns are sequences of literals, alternatives, optionals, slots and `@references`.

```text
pattern    := sequence
sequence   := item*
item       := literal
            | '(' sequence ('|' sequence)* ')'
            | '[' sequence ('|' sequence)* ']'
            | '{' name (':' slot_type)? '}'
            | '@' name
literal    := [A-Za-z0-9]+          # lowercased; matching is case-insensitive
name       := [A-Za-z0-9_-]+
slot_type  := "rest" | "number" | "duration" | "date" | "clock"
            | "time_offset" | "digits"   # omitted = "word"
```

### Standard host lexicons

Every pack also gets a host-provided semantic lexicon table (see `standard_lexicons()`).
Templates may reference these groups without declaring them locally:

- Function classes: `@article` (`a/an/the`), `@ownership` (`my/your/his/her/...`),
  `@demonstrative`, `@wh_choice` (`what/which`), `@wh_word`,
  `@quantifier_all`, `@conjunction`, `@pronoun`.
- Preposition/direction families: `@prep_to`, `@prep_from`, `@prep_for`,
  `@prep_topic`, `@prep_with`, `@prep_in`, `@prep_out`, `@prep_over`,
  `@prep_under`, `@prep_left`, `@prep_right`, `@prep_up`, `@prep_down`,
  `@prep_before`, `@prep_after`, `@prep_between`, `@prep_location`,
  `@prep_time`, and umbrella `@preposition`.
- Verb polarity/action families: `@verb_positive`, `@verb_negative`,
  `@verb_create`, `@verb_remove`, `@verb_cancel`, `@verb_show`, `@verb_query`,
  `@verb_change`, `@verb_move`, `@verb_schedule`, `@verb_help`.
- State helper: `@state_active`.

Local `[lexicons]` entries override a standard group of the same name, so packs
remain self-contained; a local macro colliding with a standard lexicon is
rejected as a lexicon/macro collision. AST output includes the group name on
expanded lexicon alternatives: `{"kind":"or","group":"verb_cancel",...}`
(omitted for plain `(a|b)` alternatives). See
[`LANGUAGE_NOTEBOOK.md`](LANGUAGE_NOTEBOOK.md) for the design rationale and
planned semantic metadata (opposites, polarity).

Lexicons and macros contain pattern fragments parsed with the same grammar and may reference other lexicons/macros. Validation rejects:

- unknown `@name`
- self/recursive macro or lexicon cycles (error shows the cycle chain)
- empty lexicon or empty macro expansion
- a name defined as both a lexicon and a macro
- unknown slot type (error lists all supported types)

Punctuation outside literals (commas, colons, apostrophes, hyphens, etc.) is treated as a separator by the tokenizer. Input is tokenized into lowercase alphanumeric words; punctuation does not affect matching. Use patterns like `what's the time` and `whats the time` if apostrophe contraction tokens matter (the parser sees `what`, `s`, `the`, `time` for `what's`).

**Pattern `and`/`or` are not boolean operators.** A pattern sequence is an ordered token sequence (`and` AST nodes), and `(a|b)` / `[a|b]` are alternative branches (`or` AST nodes). State/boolean logic uses the separate predicate layer in section 6 (`all`, `any`, `not`).

---

## 3. Slot types (host parsers)

Slots bind values into a capture map; `arguments` maps captures to the action payload.

| Syntax | Type name | Matches | Capture JSON |
|---|---|---|---|
| `{x}` | `word` | exactly one token | string (original token case) |
| `{x:rest}` | `rest` | one or more tokens; may appear mid-pattern before anchors | string (tokens joined with spaces, wrapping quotes stripped) |
| `{x:number}` | `number` | digits or English number words incl. `one`..`sixty`, common homophones `to`/`two`, `for`/`four` | integer |
| `{x:duration}` | `duration` | `5 minutes`, `half an hour`, `quarter hour`, `an hour and 30 minutes`, bare units `hour`, compact `5m`/`1h` | `{"seconds": <u64>}` |
| `{x:date}` | `date` | `tomorrow`, `yesterday`, `day after tomorrow`, `in a week`, `after a week`, `a few months`, `2 years`, `a week ago`, `next month`, `last year`, `will be …` | `{"days": i64, "months": i64, "years": i64}` |
| `{x:clock}` | `clock` | `6 am`, `6 pm`, `6 in morning`, `6 in evening`, `6 30 pm`, `six thirty pm`, `18 30`, `noon`, `midnight` | `{"hour": u32, "minute": u32, "second": 0, "period": "am"|"pm"|"night"|""}` |
| `{x:time_offset}` | `time_offset` | `in 2 hours`, `after half an hour`, `30 minutes ago`, `2 hours from now` | `{"seconds": i64}` signed |
| `{x:digits}` | `digits` | one token consisting only of ASCII digits; captured as string | string |

The duration/number/date/clock parsers are Rust host code; packs cannot define new slot types or parser code.

---

## 4. Argument bindings and static checking

```toml
arguments = { body = "{body}" }
arguments = { duration_seconds = "{duration.seconds}", title = "{title|Timer}" }
arguments = { when = "{when}" }
```

- `"{slot}"` passes the whole capture value (scalar or object).
- `"{slot.field}"` extracts an object field.
- `"{slot|default}"` uses `default` when the slot was not captured.
- Literal strings (e.g. `"To-do list"`) are allowed.
- A template may embed references in text (e.g. `"To-do list\n{body}"`).

Allowed object fields:

| Slot kind | Fields |
|---|---|
| `duration` | `seconds` |
| `time_offset` | `seconds` |
| `date` | `days`, `months`, `years` |
| `clock` | `hour`, `minute`, `second`, `period` |

Compile-time validation rejects:
- references to a slot the pattern never captures without a `|default` fallback
- unknown object fields or field access on scalar slots
- conflicting slot types for the same slot name in one pattern
- unbalanced `{` / `}` in an argument template
- duplicate command names
- wrong `language_version`

`else` branches may declare their own `arguments` using the same syntax; they are validated against every pattern of the command just like primary `arguments`.

---

## 5. Commands and actions

Each `[[commands]]` entry is one intent frame: action plus one or more patterns for its phrasings.

```toml
[[commands]]
name = "wake_up"
action = "timers_wake"
patterns = [
  "@alarm_phrase [at|in|after|for] {when:duration}",
  "@alarm_phrase [at|in|after|for] {when:clock}",
]
arguments = { when = "{when}", title = "Wake up" }
reply = "Wake-up alarm set in {result.wake_in} (id {result.timer.id})."
# Optional v2 guard and else branch:
# if = 'fact("alarms_enabled")'
# else = { action = "timers_wake_fallback" }
```

### Action isolation (assistant host)

In this Sailfish Assistant host, actions are executed by the runtime after rendering `arguments` from captures:

- **Built-in extensions (`timers`, `notes`, `time`)** may only reference their allowed host actions, and the same allowlist applies to an optional `else.action`.
- **External extensions** declare their own `actions` in `extension.toml`; both the primary `action` and optional `else.action` must be in that own list. Referencing built-in actions or another extension's actions is rejected.
- `system_*` actions are reserved for built-ins (`time` uses `system_time`/`system_date`).
- Extension policy validation runs on install/load and in `rulesc check <extension-dir>`.

---

## 6. Guards (`if`), branches (`else`), and definitions (`is`) — v2

A command can attach a **runtime predicate guard** evaluated after its pattern captures slots. The guard selects the primary branch or an optional `else` branch. It does not change pattern matching: the pattern engine still selects the matching command/pattern first, then the guard decides which action branch runs.

### 6.1 Definitions (`[is]` / `[definitions]`)

```toml
[is]
storage_ready = true
blocked_folder = "trash"
retry_limit = 3
tags = ["work", "home"]

[is.settings]
enabled = true
```

- Values are ordinary TOML values: strings, numbers, booleans, arrays, tables.
- Reference them in guards as `$name` or `$name.field` (for nested tables).
- Captured slots take precedence over definitions with the same name (`$name` resolves from captures first, then definitions).
- The compiler rejects unknown `$ref` roots and statically checks nested definition paths against the TOML values (e.g. `$settings.missing` is a compile error).
- **`is` is overloaded in English:** the `[is]` table is only the definitions namespace. The literal token `is` in patterns remains an ordinary English word (copula/auxiliary verb), e.g. patterns like `what [is] the time` or leading-question templates `is {thing} ready` still match normally. Sentence-initial `is` is an English question form; currently templates represent it explicitly with a leading literal `is` rather than an implicit question node in the AST.

### 6.2 Condition syntax

```text
condition      := "all(" condition ("," condition)* ")"
                | "any(" condition ("," condition)* ")"
                | "not(" condition ")"
                | predicate_call
                | value
predicate_call := identifier "(" [value ("," value)*] ")"
value          := string | number | "true" | "false" | "null"
                | "$" identifier ("." identifier)*
                | value_call
value_call     := identifier "(" [value ("," value)*] ")"
```

- `all(...)` / `any(...)` / `not(...)` combine boolean conditions; `all()` and `any()` require at least one condition.
- `predicate_call` invokes a host predicate and requires a boolean result.
- `value_call` invokes a host function returning any JSON value, usable as a predicate argument (e.g. `greater(fact("count"), 0)`).
- Strings may be double- or single-quoted; numbers, booleans and `null` are JSON-like literals.
- TIP: In TOML, a literal single-quoted string avoids escaping inner double quotes:
  `if = 'all(fact("writable"), not(equals($folder, "trash")))'`.
- **"or if" conditions:** boolean OR of guard conditions is already expressible with `any(cond1, cond2, ...)`, e.g. `if = 'any(file_exists("/a"), file_exists("/b"))'`. Token `or` inside patterns is still alternative matching; it is not the boolean OR operator. Chained branches such as `otherwise if ...` (different actions per condition) are not part of the current single-guard/single-`else` AST yet; they would need a recursive conditional branch node (future extension).

### 6.3 Built-in predicates

`BuiltinProvider` provides these predicates and can be given host facts (`--fact name=value` on the `rulesc` CLI or `BuiltinProvider::with_fact`):

| Predicate | Arguments | Result |
|---|---|---|
| `fact(name)` | string | supplied fact value (`null` if absent) |
| `equals(a, b)` / `equal(a, b)` | any, any | JSON equality |
| `not_equals(a, b)` | any, any | JSON inequality |
| `greater(a, b)` / `gt(a, b)` | numeric, numeric | `a > b` |
| `greater_or_equal(a, b)` / `gte(a, b)` | numeric, numeric | `a >= b` |
| `less(a, b)` / `lt(a, b)` | numeric, numeric | `a < b` |
| `less_or_equal(a, b)` / `lte(a, b)` | numeric, numeric | `a <= b` |
| `contains(container, needle)` | string+string, array+value, object+key | containment check |
| `exists(value)` / `is_present(value)` | any | not `null` |
| `is_null(value)` | any | is `null` |
| `is_empty(value)` | null/string/array/object | empty or `null` |

Predicate results must be booleans when used as conditions. Missing facts are `null`; a non-boolean in a condition context is reported as a guard evaluation error (see 6.5).

### 6.4 Host predicates in Sailfish Assistant

`HostPredicateProvider` adds the read-only `file_exists(path)` predicate (path exists on disk), available in both the app runtime and the `rulesc` template tester. The app runtime (`RuntimePredicateProvider`) additionally exposes current device state:

| Predicate | Arguments | Result |
|---|---|---|
| `file_exists(path)` | string | path exists (read-only filesystem check) |
| `note_exists(id)` | note id string or number | a Jolla Notes note with that id exists |
| `timer_active(id)` / `timer_exists(id)` | timer id string or number | an active assistant timer/alarm with that id exists |

These predicates only read state; they never create/delete notes or timers. The app runtime currently supplies no dynamic `fact(...)` values, so `fact(...)` returns `null` unless a host tool/CLI supplies it (use `[is]` definitions for constants in app packs). Hosts embedding the library can implement `PredicateProvider` and call `CompiledRules::find_match_with_provider` (or the free `find_match_with_provider` function).

### 6.5 Runtime branch semantics

After a pattern matches and captures its slots:

1. If the command has no `if`, run normally with `branch = "direct"`.
2. Evaluate the predicate with `$ref` values resolved from captures then `[is]` definitions.
3. **True:** run the primary `action` / `arguments` / `reply` with `branch = "then"` and `condition = Some(true)`.
4. **False:** use the `else` branch if declared, otherwise an implicit empty branch:
   - `else = { action = "other", arguments = {...}, reply = "..." }` (or `otherwise = {...}`) → use that action/arguments/reply, `branch = "else"`, `condition = Some(false)`.
   - `else = { reply = "..." }` (no action) or `else = {}` → no action, `branch = "empty"`, optional message reply from `else`.
   - No `else` field at all → implicit silent no-op: empty action, no arguments, `reply = None`, `branch = "empty"`.
   - Primary action arguments/reply are never executed on a false guard.
5. **Error** (unknown predicate, wrong arity/type, non-boolean result, etc.): fail closed exactly like a false guard (explicit `else` or empty no-op), recording `condition = None` and `condition_error = Some("...")`. Captures remain available in `RuleMatch.captures` for diagnostics or `else` argument rendering.

In the Sailfish Assistant runtime:

- A non-empty selected action is executed normally; `notes_delete` from either branch still goes through explicit yes/no confirmation.
- If the selected branch is empty/no-action, `handle_text` returns `TurnResult { reply: else_reply_or_empty, trace: None }`. The GUI does not add an empty assistant chat bubble, so an implicit empty `else` is truly silent unless the pack provides `else = { reply = "..." }`.
- Guard evaluation errors are logged to the app log (`guard evaluation error for command ...`) and fail closed.
- Pending clarification resolution also checks new commands through the same runtime predicate provider.

`RuleMatch` exposes `condition: Option<bool>`, `condition_error: Option<String>`, and `branch: String` (`direct` | `then` | `else` | `empty`). `captures` are always from the matched pattern; `arguments` are the templates of the selected branch, to be rendered with `render_arguments(&hit.arguments, &hit.captures)`.

### 6.6 Guard validation

Compile-time validation rejects:

- malformed condition expressions
- `$ref` to a name that is neither captured by every pattern of the command nor defined in `[is]`
- accessing an unknown field on a typed slot (allowed fields follow section 4)
- accessing a missing/non-object path in an `[is]` definition
- `else` without `if`
- `else` action set to an empty string
- `else` with `arguments` but no `action`
- invalid `else` argument bindings
- `if` / `else` / `[is]` fields in a pack declaring `language_version = 1`

Host policy validation additionally rejects `else.action` values that are not allowed for the extension (built-in allowlist or external extension's own declared actions).

---

## 7. Matching semantics

1. **Exact match first.** All input tokens must be consumed by the compiled literal/alternative/optional/slot graph. When multiple patterns match exactly, the higher compiled specificity score wins:
   ```text
   score = required_literal_count * 100
         + sum(slot_weight) * 10
         + total_literal_count * 5
         + required_literal_chars
   ```
   `slot_weight`: Word/Rest = 1; Number/Duration = 3; Digits/Date/Clock/TimeOffset = 5.
   Optional words add only small tie-breaking weight; required anchors and typed slots dominate.
2. **Fuzzy fallback.** If no exact match, every compiled graph is scanned with weighted alignment:
   - extra input token penalty: 0.5 (filler words like `please`, `hey`, `assistant`, `just`, `um`, `uh`: 0.25)
   - missing required literal: 1.0
   - typo/transposition/stem/homophone partial literal credit 0.75–0.96
   - `rest` slots absorb content at no penalty
   - confidence = `matched_literal_weight / (required_literal_weight + extra_penalty)`
   - minimum confidence **0.76**; if two different actions/arguments are within **0.04**, no match is returned instead of guessing.
3. **Guards run after pattern selection.** A guard never causes a different command/pattern to be selected; it only chooses the branch of the selected command.

Clarification prompts are emitted when actions report missing/invalid/ambiguous arguments (pending state remembers the request; cancel phrases are accepted).

---

## 8. Compiler tooling and AST

### `rulesc check`

```bash
rulesc check path/to/commands.en.toml
rulesc check path/to/extension-dir
rulesc check --json path/to/commands.en.toml
```

- On a `.toml` file: parses/compiles syntax, version, lexicons/macros, slots, argument bindings, definitions, guard expressions and `else` branches.
- On an extension directory: runs the same compiler plus manifest/action/isolation policy (including `else.action` allowlist/ownership).
- Exit code `0` = valid, `1` = invalid, `2` = usage error.
- `--json` prints one JSON object per path:
  - success: `{"ok":true,"kind":"rules","path":"…","check":{"language_version":2,"locale":"en","lexicons":0,"macros":0,"definitions":2,"commands":2,"patterns":2,"guards":2}}`
  - extension success: `{"ok":true,"kind":"extension","path":"…","check":{"id":"…","commands":1,"patterns":1,"lexicons":0,"macros":0,"definitions":1,"guards":1,"actions":["…"],"has_wasm":true,…}}`
  - error: `{"ok":false,"path":"…","error":"…"}`

### `rulesc ast`

```bash
rulesc ast path/to/commands.en.toml
rulesc ast --compact path/to/commands.en.toml
```

Returns the **expanded AST** as JSON (lexicons/macros/definitions resolved). Original pattern `source` strings are preserved so tools can map back to source. Commands include their parsed `if` predicate and `else` branch when present; top-level values are under `definitions`. Schema excerpt:

```json
{
  "language_version": 2,
  "locale": "en",
  "lexicons": { "verb": ["add", "append"] },
  "macros": { "target": "[the] last note" },
  "definitions": { "blocked_folder": "trash" },
  "commands": [
    {
      "name": "archive_note",
      "action": "notes_archive",
      "arguments": { "folder": "{folder}" },
      "reply": "Archived {folder}",
      "if": {
        "kind": "all",
        "conditions": [
          { "kind": "call", "name": "fact", "arguments": [{ "kind": "literal", "value": "writable" }] },
          { "kind": "not", "condition": { "kind": "call", "name": "equals", "arguments": [
            { "kind": "ref", "path": ["folder"] },
            { "kind": "ref", "path": ["blocked_folder"] }
          ] } }
        ]
      },
      "else": { "action": null, "arguments": {}, "reply": "Blocked." },
      "patterns": [
        {
          "source": "archive note {folder}",
          "score": 348,
          "ast": {
            "kind": "and",
            "children": [
              { "kind": "literal", "text": "archive" },
              { "kind": "literal", "text": "note" },
              { "kind": "slot", "name": "folder", "parser": "word" }
            ]
          }
        }
      ]
    }
  ]
}
```

Pattern AST node kinds (natural-language operators):

| `kind` | Fields | Meaning |
|---|---|---|
| `literal` | `text` | one exact word |
| `and` | `children`: ordered node array | ordered token sequence inside a pattern/branch |
| `or` | `choices`: array of `and` nodes; optional `group` | alternative branches `(a\|b)` or lexicon class (lexicon expansions carry `group: "<name>"`) |
| `optional` | `children`: node array | optional `[ … ]` (may match or skip) |
| `slot` | `name`, `parser` | typed capture, e.g. `parser: "rest"`, `"clock"`, `"digits"` |

Predicate AST node kinds:

| `kind` | Fields | Meaning |
|---|---|---|
| `all` | `conditions`: array | boolean conjunction |
| `any` | `conditions`: array | boolean disjunction |
| `not` | `condition` | boolean negation |
| `call` | `name`, `arguments`: array of value nodes | predicate/value call |
| `value` | `value`: value node | condition evaluating a boolean value/ref |
| `literal` (value) | `value`: JSON scalar | string/number/bool/null constant |
| `ref` (value) | `path`: array of segments | `$name` / `$name.field` reference |
| `call` (value) | `name`, `arguments`: array of value nodes | value function call (e.g. `fact("count")`) |

`rulesc language` prints the host language version and supported range (`language_version = 2`, `supported_language_versions = 1..=2`).

### Grammar diagnostics and constrained generation

Built-in templates are now defined in Rust via typed `RulePackBuilder`/`CommandBuilder`
and compiled directly in memory; no built-in `commands.en.toml` is seeded. TOML remains
the external package/interchange format. Optional `[features]` annotations (`number`, `vowel_sound`, `animacy`) support
non-rejecting grammar diagnostics and constrained generation:

```bash
rulesc grammar [--json] [--strict] path/to/commands.en.toml
rulesc generate [--stats] [--permissive] path/to/commands.en.toml
```

- `grammar` reports aggregate warnings by kind (article/determiner/auxiliary
  agreement, frame preposition/verb, quantifier target, ASR repair, incomplete
  sentence) with examples/counts; default exit 0, `--strict` exits 1 when warnings exist.
- `generate` filters raw AST expansions with those checks; `--permissive` turns the
  grammar checks off and emits every raw expansion (old permissive behaviour).
- Runtime matching remains permissive by default and still accepts poor grammar/ASR
  variants; no settings toggle is required.

### Template tester: `rulesc match`

```bash
rulesc match path/to/commands.en.toml "append milk to the last note"
rulesc match path/to/extension-dir "what date in a week"
rulesc match path/to/commands.en.toml "guarded command" --fact enabled=true
rulesc match --json --fact enabled=true path/to/commands.en.toml "guarded command"
rulesc match --exact-only path/to/commands.en.toml "append milk to the last note"
printf 'append milk to the last note\nnonsense\n' | rulesc match path/to/commands.en.toml
```

- Without sentence arguments after the TOML/extension path, reads newline-separated sentences from stdin.
- `--json` returns per-sentence results with `input`, `matched`, `command`, `action`, `arguments`, `captures`, `reply`, `score`, `confidence`, `approximate`, `condition`, `condition_error`, `branch`.
- `--exact-only` disables fuzzy fallback.
- `--fact name=value` supplies runtime facts for `BuiltinProvider.fact(...)`; use `--fact name=value` or `--fact=name=value` repeatedly. The value is parsed as JSON when valid (`true`, `false`, `null`, numbers, arrays, objects), otherwise treated as a string. `file_exists` evaluates against the local filesystem in the tester.
- Exit code `0` only if every tested sentence matched (regardless of guard branch), `1` if any failed, `2` on usage errors.
- Plain output includes the selected branch and guard result, e.g. `... -> command=demo action=primary_action branch=then guard=true captures={...}`; guard errors show `guard_error="..."`.

---

## 9. Authoring checklist (humans and LLMs)

1. Start with `language_version = 2` (or `1` only for legacy token templates without guards/definitions) and `locale = "en"`.
2. Define reusable words in `[lexicons]` and reusable sequences in `[macros]`.
3. Define only known state constants in `[is]`; use `$name` / `$name.field` in guards.
4. One `[[commands]]` per intent/action; use typed slots for numbers, durations, dates, clocks, time offsets and numeric ids.
5. Bind `arguments`; include `|default` fallbacks for optional slots.
6. Add `if = '...'` only for runtime boolean checks; keep token sequence in patterns (`and` is sequence, `all` is conjunction). Add `else` if false should run another action or reply; omitted `else` is a silent no-op.
7. Keep action isolation: external extensions may only use their own declared actions in primary and `else` branches; built-ins must stay within their allowlisted host actions.
8. Run `rulesc check --json draft.toml` (or `rulesc check --json path/to/extension-dir`); fix all errors until `ok: true`.
9. Run `rulesc ast draft.toml` to verify macro expansion, guard AST and `else` branches.
10. Test sentences with `rulesc match`; for guarded commands pass `--fact name=value` or use `file_exists(...)`, and inspect `branch`/`condition_error` (or use `--json`).
11. Keep packs self-contained: lexicons/macros/definitions are scoped to one file.

### Minimal draft example

```toml
language_version = 2
locale = "en"

[lexicons]
greeting = ["say hello", "hello", "greet"]

[is]
polite = true

[[commands]]
name = "hello"
action = "hello_greet"
patterns = [
  "@greeting",
  "@greeting {name:rest}",
  "@greeting [to {name:rest}]",
]
arguments = { name = "{name|world}" }
reply = "{result.message}"
if = '$polite'
else = { reply = "Not polite right now." }
```

---

## 10. Versioning

- `language_version` is mandatory for new packs and defaults to the host's latest version (`2`); declare it explicitly.
- The host accepts `1..=2`. Version `1` supports only the original token-template layer; `[is]`, `if` and `else` require version `2`.
- Any grammar or runtime-semantics change bumps the version. In particular, v2 features are gated so an older v1 compiler cannot silently ignore a guard and execute its action unconditionally. Older compilers reject newer versions with a clear diagnostic; newer compilers optionally keep accepting older versions as a checked subset.
- Pure tooling/optimization changes that do not alter declared language semantics do not bump the version.
- Rust library changes are validated by `cargo test`/`clippy`; packs are validated by the compiler and `rulesc check`.
