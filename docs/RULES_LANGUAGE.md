# Sailfish Rules Language — v1

A small declarative language for describing English voice/text commands and binding them to actions. The parser, type checker, matcher and fuzzy fallback live in the Rust host; skills provide only `commands.en.toml` templates (plus their own WASM action binary for external skills).

**Language version:** `1`
**Host constant:** `RULE_LANGUAGE_VERSION = 1`
**Source file:** `commands.en.toml` inside an extension directory
**Compiler/checker:** `rulesc` (`cargo run -p assistant-extensions --bin rulesc -- …` or installed as `/usr/bin/rulesc` on Sailfish).

The `language_version` field is the compatibility contract. A host supports only its known version(s); any other value is rejected at compile/install/load with:

```text
unsupported rules language_version 2 (host supports 1)
```

---

## 1. File structure

```toml
language_version = 1
locale = "en"

[lexicons]
# named reusable word/phrase classes referenced as @name
article = ["a", "an", "the", "my"]
append_verb = ["add", "append"]

[macros]
# named reusable pattern fragments referenced as @name
last_note = "@opt_article @last_word note"

[[commands]]
name = "note_append_latest"       # unique within this file
action = "notes_append_latest"    # allowed action for this skill
patterns = [
  "@append_verb {body:rest} (to|into) @last_note",
  "@append_verb @last_note (with|by) {body:rest}",
]
arguments = { body = "{body}" }   # capture -> action arguments
reply = "Note {result.note.id} updated." # optional; built-ins have defaults
```

Fields:

| Field | Required | Meaning |
|---|---:|---|
| `language_version` | default `1` | DSL version; explicit `1` recommended |
| `locale` | no | BCP-47-ish tag; currently English |
| `lexicons` | no | map `name -> [pattern-fragment, …]`; each entry is parsed as an alternative |
| `macros` | no | map `name -> pattern-fragment`, expanded inline |
| `commands` | yes (can be empty in draft) | intent/rule entries |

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

Lexicons and macros contain pattern fragments parsed with the same grammar and may reference other lexicons/macros. Validation rejects:

- unknown `@name`
- self/recursive macro or lexicon cycles (error shows the cycle chain)
- empty lexicon or empty macro expansion
- a name defined as both a lexicon and a macro
- unknown slot type (error lists all supported types)

Punctuation outside literals (commas, colons, apostrophes, hyphens, etc.) is treated as a separator by the tokenizer. Input is tokenized into lowercase alphanumeric words; punctuation does not affect matching. Use patterns like `what's the time` and `whats the time` if apostrophe contraction tokens matter (the parser sees `what`, `s`, `the`, `time` for `what's`).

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

The duration/number/date/clock parsers are host Rust code; skills cannot define new slot types or parser code.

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

---

## 5. Commands, actions and isolation

Each `[[commands]]` entry is one intent frame: action plus one or more patterns for its phrasings.

```toml
[[commands]]
name = "wake_up"
action = "timers_wake"
patterns = [
  "@alarm_phrase [at|in|after|for] {when:duration}",
  "@alarm_phrase [at|in|after|for] {when:clock}",
  "@alarm_phrase [at|in|after|for] {when:rest}", # clarification fallback
]
arguments = { when = "{when}", title = "Wake up" }
reply = "Wake-up alarm set in {result.wake_in} (id {result.timer.id})."
```

Policy enforced by the host installer/loader:

- **Bundled built-ins** (`timers`, `notes`, `time`) are reserved IDs, use host actions only, and each may only call its allowlisted actions:
  - `timers`: `timers_create`, `timers_wake`, `timers_list`, `timers_get`, `timers_cancel`
  - `notes`: `notes_create`, `notes_list`, `notes_search`, `notes_get`, `notes_append`, `notes_append_latest`, `notes_delete`, `notes_read_latest`
  - `time`: `system_time`, `system_date`
- **External skills** must declare `runtime = "wasm"`, provide a loadable `entry` (conventionally `extension.wasm`), declare a non-empty own `actions` list in `extension.toml`, and every command `action` must be one of those own actions. They cannot reference built-in actions, another skill's actions, or another skill's lexicons/macros.
- Action names must be globally unique among enabled external skills.
- No cross-skill dependency/version resolver exists; a skill is self-contained.

---

## 6. Matching semantics

1. **Exact match first.** All input tokens must be consumed by the compiled literal/alternative/optional/slot graph. Patterns with multiple `or`/optional branches can form multiple candidate parse paths; evaluate combinations through the graph/DP rather than committing greedily to one branch, so a later exact 100% combination wins over earlier partial 15%/80% combinations. When multiple patterns match exactly, the higher compiled specificity score wins:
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

Clarification prompts are emitted when actions report missing/invalid/ambiguous arguments (pending state remembers the request; cancel phrases are accepted).

---

## 7. Compiler tooling and AST

### `rulesc check`

```bash
rulesc check path/to/commands.en.toml
rulesc check path/to/extension-dir
rulesc check --json path/to/draft.toml
```

- On a `.toml` file: parses/compiles syntax, version, lexicons/macros, slots and argument bindings.
- On an extension directory: additionally validates `extension.toml`, WASM loading and action ownership/isolation policy.
- Exit code `0` = valid, `1` = invalid, `2` = usage error.
- `--json` prints one JSON object per path:
  - success: `{"ok":true,"kind":"rules","path":"…","check":{…}}`
  - error: `{"ok":false,"path":"…","error":"…"}`

### `rulesc ast`

```bash
rulesc ast path/to/commands.en.toml
rulesc ast --compact path/to/commands.en.toml
```

Returns the **expanded AST** as JSON (lexicons and macros resolved). Original pattern `source` strings are preserved so tools can map back to source. Schema:

```json
{
  "language_version": 1,
  "locale": "en",
  "lexicons": { "verb": ["add", "append"] },
  "macros": { "target": "[the] last note" },
  "commands": [
    {
      "name": "demo",
      "action": "demo_action",
      "arguments": { "body": "{body}" },
      "reply": "{result.message}",
      "patterns": [
        {
          "source": "@verb {body:rest} to @target",
          "score": 315,
          "ast": {
            "kind": "and",
            "children": [
              {
                "kind": "or",
                "choices": [
                  { "kind": "and", "children": [{ "kind": "literal", "text": "add" }] },
                  { "kind": "and", "children": [{ "kind": "literal", "text": "append" }] }
                ]
              },
              { "kind": "slot", "name": "body", "parser": "rest" },
              { "kind": "literal", "text": "to" },
              {
                "kind": "optional",
                "children": [{ "kind": "literal", "text": "the" }]
              },
              { "kind": "literal", "text": "last" },
              { "kind": "literal", "text": "note" }
            ]
          }
        }
      ]
    }
  ]
}
```


### `rulesc match` — template tester

Test raw sentences against a `commands.en.toml` or an extension directory (uses `commands.en.toml` inside it), like an online regex checker:

```bash
rulesc match path/to/commands.en.toml "add milk to the last note"
rulesc match --exact-only path/to/commands.en.toml "add milk to the last note"
rulesc match --json path/to/rules.toml "sentence one"
printf 'add milk to the last note\nset a timer for 5 minutes\nnonsense\n' \
  | rulesc match path/to/rules.toml
printf 'add milk to the last note\nnonsense\n' \
  | rulesc match --json path/to/rules.toml
```

- With sentence arguments: tests that single sentence (multiple args are joined with spaces).
- With no sentence arguments: reads newline-separated sentences from stdin and prints one result per line.
- `--exact-only` disables fuzzy fallback, showing only exact template matches.
- `--json` outputs `{rules, exact_only, all_matched, results:[...]}` where each result includes `input`, `matched`, and on a hit `command`, `action`, `arguments`, `captures`, `reply`, `score`, `confidence`, `approximate`.
- Human output: `MATCH [exact 100%] <sentence> -> command=... action=... captures=...` or `NO MATCH <sentence>`.
- Exit code `0` if every tested sentence matched, `1` if any sentence did not match or input/compiler failed, `2` on usage error.

AST node kinds (natural-language operators):

| `kind` | Fields | Meaning |
|---|---|---|
| `literal` | `text` | one exact word |
| `and` | `children`: ordered node array | ordered sequence inside a pattern/branch |
| `or` | `choices`: array of `and` nodes | alternative branches `(a|b)` or lexicon class |
| `optional` | `children`: node array | optional `[ … ]` (may match or skip) |
| `slot` | `name`, `parser` | typed capture, e.g. `parser: "rest"`, `"clock"`, `"digits"` |

`rulesc language` prints the host `language_version`.

---

## 8. Authoring checklist (humans and LLMs)

1. Start with `language_version = 1` and `locale = "en"`.
2. Define reusable words in `[lexicons]` and reusable sequences in `[macros]`.
3. One `[[commands]]` per intent/action; use typed slots for numbers, durations, dates, clocks, time offsets and numeric ids.
4. Bind `arguments`; include `|default` fallbacks for optional slots.
5. Run `rulesc check --json draft.toml`; fix all errors until `ok: true`.
6. Run `rulesc ast draft.toml` if you need to verify macro expansion/order.
7. External skill: add `extension.toml` with `runtime = "wasm"`, `entry = "extension.wasm"`, and `actions = [...]` matching every command action and your WASM module; run `rulesc check path/to/extension-dir`.
8. Keep skills self-contained: never reference built-in or another skill's actions, lexicons or macros.

### Minimal draft example

```toml
language_version = 1
locale = "en"

[lexicons]
greeting = ["say hello", "hello", "greet"]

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
```

---

## 9. Versioning

- `language_version` is mandatory for new skills and defaults to `1` for legacy files.
- Additive compatible features keep version `1`.
- Any breaking grammar/semantics change bumps the version and the host accepts the new version explicitly; older/newer packages are rejected with a clear diagnostic.
- Rust host changes are validated by `cargo test`/`clippy`; skill files are validated by the same compiler used at install/load and by `rulesc`.
