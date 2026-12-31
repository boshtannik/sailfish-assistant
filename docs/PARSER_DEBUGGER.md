# Parser / AST / confidence debugger

`assistant-extensions` compiles Rust-authored templates into a small template grammar and matches tokenized text against it. `rulesc trace` and `rulesc tui` expose exactly what the compiler and matcher are doing, using the same runtime compiler/parser structures (`CompiledRule`, `CompiledPattern`, `TraceAst`, the slot parsers and the fuzzy alignment evaluator). The debugger does not implement a second parser, so compiler or AST changes automatically appear in the trace.

## 1. Layers of the system

1. **Template source is Rust.** Extension crates define templates with `RulePackBuilder` / `CommandBuilder` from `assistant-extension-sdk` and embed the resulting JSON in `extension.wasm` as `rules_json`.
2. **Host compiler.** The host parses that JSON into `RulePack`, expands lexicons/macros, validates slots/arguments/guards, and produces `CompiledRule` entries. Each pattern keeps:
   - its source text and specificity score,
   - a `Part` tree (`Literal`, `Alt`, `Optional`, `Slot`) — the template AST,
   - a compiled graph (`ProgramNode`) for fast/fuzzy matching,
   - a trace AST (`TraceAst`) used by the debugger for per-node reporting.
3. **Tokenizer.** Input is split into lowercase alphanumeric tokens (punctuation is a separator), while the original token spelling is retained for captures.
4. **Exact parser.** Walks the template AST against the tokens, exploring alternatives, optionals and slot boundaries. Captures are bound and the template with the highest specificity score wins.
5. **Fuzzy alignment fallback.** If no exact parse survives, each pattern's compiled graph is aligned against the tokens with dynamic programming. Literals get similarity credit, missing required literals cost `1.0`, and extra input tokens cost `0.5` (`0.25` for fillers such as `please`, `hey`, `um`).
6. **Guard / branch.** After selecting a command/pattern, a v2 `if` predicate is evaluated; true uses the primary action, false/error uses the `else` branch or an empty no-op.
7. **Action execution.** The selected action and rendered arguments are sent to the owning extension's WASM `invoke`; host resources go through `sailfish.capability` permissions.

## 2. Exact parse example — layer by layer

Template pattern:

```text
@verb_schedule [@article] timer for {duration:duration} [@timer_title]
```

Command:

```bash
rulesc trace extensions/timers/package "set a timer for 5 minutes"
```

Trimmed output:

```text
INPUT: set a timer for 5 minutes
TOKENS: [0:set] [1:a] [2:timer] [3:for] [4:5] [5:minutes]
OUTCOME: Exact

[exact] timers :: timer_create (...) score=386 confidence=1.0000 selected selected=true qualifies
  formula: matched=4.0000 / (required=4.0000 + extra=0.0000) = confidence 1.0000
- group `@verb_schedule` [0..1] conf=1.00 status=matched `set`
  detail: branch 1/7: set
  - literal `set` [0..1] conf=1.00 status=matched `set`
- optional `[@article]` [1..2] conf=1.00 status=matched `a`
  detail: included
  - group `@article` [1..2] conf=1.00 status=matched `a`
    detail: branch 1/3: a
    - literal `a` [1..2] conf=1.00 status=matched `a`
- literal `timer` [2..3] conf=1.00 status=matched `timer`
- literal `for` [3..4] conf=1.00 status=matched `for`
- slot `{duration:duration}` [4..6] conf=1.00 status=matched `5 minutes`
  detail: capture = {"seconds":300}
- optional `[(@prep_to | for | @prep_topic) [@article] {title:rest}]` [-] conf=1.00 status=skipped
  detail: skipped
  - optional ... [-] conf=1.00 status=not_taken
```

What this shows:

- The lexicon group `@verb_schedule` expanded into alternatives; `set` matched its first branch (`literal set`).
- `[@article]` was taken and matched `a`; its inner group `@article` expanded to its third branch.
- Required literals `timer` and `for` matched.
- `{duration:duration}` consumed two tokens `5 minutes` and the host parser produced capture `{"seconds":300}`; slots do not contribute to the literal-only confidence denominator.
- `[@timer_title]` was skipped. The skipped branch shows the inner AST as `not_taken` so you can still see what was skipped.
- All exact nodes have confidence `1.0`; the formula is `4 matched / (4 required literals + 0 extra) = 1.0`.
- `score=386` is template specificity, not confidence: required literals × 100 + weighted slots × 10 + literal structure counts.

## 3. Fuzzy alignment example — where confidence comes from

```bash
rulesc trace extensions/notes/package "extend an last node with butter"
```

Selected result:

```text
OUTCOME: Approximate { confidence: 0.95 }

[approximate] notes :: note_append_latest (@extend_verb @last_note @prep_with {body:rest}) score=456 confidence=0.9500 selected
  formula: matched=4.7500 / (required=5.0000 + extra=0.0000) = confidence 0.9500
- group `@extend_verb` [0..1] ... `extend` conf=1.00 matched
- optional `[@article]` [1..2] ... `an` conf=1.00 matched
- group `@last_word` [2..3] ... `last` conf=1.00 matched
- literal `note` [3..4] ... `node` conf=0.75 status=approximate
  detail: similarity 0.75 (required weight 1.0)
- group `@prep_with` [4..5] ... `with` conf=1.00 matched
- slot `{body:rest}` [5..6] ... `butter` conf=1.00 matched
  detail: capture = "butter"
```

Calculation:

- The pattern requires 5 literal nodes along the selected path: `extend`, `an` (inside the optional), `last`, `note`, `with`. Each contributes `required += 1.0`.
- Four match exactly (`1.0` each). `note` vs input `node` is a one-character typo in a 4-character word → similarity `1 - 1/4 = 0.75`.
- `matched = 1 + 1 + 1 + 0.75 + 1 = 4.75`; `required = 5.0`; no extra input tokens, so `extra_penalty = 0`.
- Confidence = `matched / (required + extra_penalty) = 4.75 / 5 = 0.95`.
- The `{body:rest}` slot captures the remaining token without affecting the literal denominator.

The trace also lists lower-ranked candidates with the same formula, for example a candidate with a missing literal and extra token `extend`:

```text
[approximate] notes :: note_append_latest (@append_verb @last_note [@prep_to|@prep_with] {body:rest}) confidence=0.6818 below_threshold
  formula: matched=3.7500 / (required=5.0000 + extra=0.5000) = confidence 0.6818
  extra tokens: `extend`(-0.50)
  ... literal `append` labelled missing (penalty 1.0) ...
```

## 4. Incomplete sentence / failed node

```bash
rulesc trace extensions/timers/package "set a timer for"
```

The selected trace is not a runtime candidate but an incomplete partial probe:

```text
INPUT: set a timer for
TOKENS: [0:set] [1:a] [2:timer] [3:for]

[partial] timers :: timer_create (@verb_schedule [@article] timer for {duration:duration} [@timer_title]) confidence=0.0000 incomplete
  formula: matched=0.0000 / (required=0.0000 + extra=0.0000) = confidence 0.0000
  progress: 4/4 tokens consumed; remaining=[]; failed=Some("slot {duration:duration} requires more input (input ended at token 4)")
- group `@verb_schedule` [0..1] ... matched `set`
- optional `[@article]` [1..2] ... matched `a`
- literal `timer` [2..3] ... matched `timer`
- literal `for` [3..4] ... matched `for`
- slot `{duration:duration}` [-] conf=0.00 status=missing
  detail: slot {duration:duration} requires more input (input ended at token 4)
```

Partial probes are diagnostics only: they have confidence `0` and are never executed. They show which token positions were consumed and which AST node could not match. The same output also shows fuzzy candidates from other patterns (below threshold) if any aligned approximately.

## 5. Ambiguity inside an AST node and across templates

Create a template with overlapping optional nodes:

```json
{
  "language_version": 1,
  "commands": [{
    "name": "double",
    "action": "demo",
    "patterns": ["[note] [note]"]
  }]
}
```

```bash
rulesc trace --json /tmp/ambig.json note
```

The input `note` has two exact parse variants:

1. take the first optional `[note]`, skip the second;
2. skip the first, take the second.

Both have confidence `1.0`. The trace marks the diverging optional nodes with `AMBIGUOUS(2 variants)` and propagates `subtree_ambiguity` / `variants` upward. At the template layer there are two exact candidates with different capture paths; the runtime exact selector chooses the highest-specificity pattern (first on a tie) so exact matching remains deterministic. `rulesc trace` shows all variants rather than hiding the choice.

Ambiguity can appear at several layers:

- **Lexicon/alternative node** — two branches of an `Alt` match the same span.
- **Optional node** — including or skipping both allow a complete parse.
- **Slot node / path** — e.g. a `rest` slot could end at multiple positions; variants differ in captures/continuation.
- **Pattern / command** — several patterns/rules match or score similarly.
- **Fuzzy candidate ambiguity** — two differently behaving templates are within `FUZZY_AMBIGUITY_MARGIN` (0.04) confidence; the matcher rejects the fuzzy choice rather than guessing.

## 6. Exact numeric thresholds and runtime behavior

Constants in `rules.rs`:

| Constant | Value | Meaning |
|---|---:|---|
| `FUZZY_MIN_CONFIDENCE` | `0.76` | minimum fuzzy confidence to qualify |
| `FUZZY_MIN_LITERAL_SIMILARITY` | `0.75` | minimum literal-token similarity for a typo match |
| `FUZZY_AMBIGUITY_MARGIN` | `0.04` | different-behavior candidates closer than this are ambiguous |
| `EXTRA_TOKEN_PENALTY` | `0.5` | extra input token cost |
| `FILLER_TOKEN_PENALTY` | `0.25` | extra filler token cost |
| literal exact/homophone/stem | `1.0 / 0.96 / 0.92` | literal similarity credit |
| missing required literal | `0` matched / `1` required | literal omitted by alignment |
| exact match confidence | `1.0` | exact parser always wins before fuzzy |

Runtime decision layers (see `handle_text`):

1. **Exact** match: execute immediately.
2. **Approximate with confidence ≥ 0.90**: execute immediately (and log `approximate command match`).
3. **Approximate with 0.76 ≤ confidence < 0.90**: ask `Did I understand you right? ... Reply yes or no.` before executing.
4. **Ambiguous near-tie** or **below threshold but best ≥ 0.50**: ask `Did you mean ...?` with up to 3 distinct choices (numbered when multiple; yes/no when one).
5. **No qualifying candidate / suggestion too weak**: `I don't know that command yet...`.

`rulesc trace` always shows the full candidate list including below-threshold entries, their formulas, extra tokens and AST nodes. `rulesc tui` lets you navigate this interactively.

## 7. Debugger tooling

### Non-interactive trace

```bash
# package directory (reads rules_json from extension.wasm)
rulesc trace extensions/timers/package "set a timer for 5 minutes"

# standalone template JSON export
rulesc trace /tmp/template.json "extend an last node with butter"

# machine-readable report
rulesc trace --json extensions/notes/package "extend an last node with butter"

# facts for v2 guards
rulesc trace --fact enabled=true extension-dir "guarded command"

# multiple lines from stdin (one report per non-empty line)
printf 'set a timer for 5 minutes\nset a timer for\n' | rulesc trace extensions/timers/package
```

### Interactive TUI

```bash
rulesc tui \
  --examples examples/command-examples.txt \
  --template extensions/timers/package \
  --template extensions/notes/package \
  --template extensions/time/package
```

- Left pane: loaded example sentences with a quick status glyph: `✓` exact, `≈` approximate, `?` ambiguous/suggestion, `~` incomplete, `✗` no match; the matched command is shown in the example compact tag when one exists.
- Right pane trace: tokens, outcome, ranked candidates (all templates), formula breakdown, extra tokens, progress for incomplete input, and the selected candidate's AST tree with per-node span, input text, confidence, status, details, and ambiguity markers.
- Keys: `↑/↓` or `j/k` select an example; `Tab` / `←/→` cycle candidates; `PgUp/PgDn` or `u/d` scroll; `g/G` top/bottom; `v` toggle template/pattern overview; `r` reload template files and examples from disk; `q` quit.
- Multiple `--template` sources can be mixed (standalone JSON exports and extension package directories). Components are tagged by extension/template label.
- Live editing flow: keep the template JSON file open in your editor, save, press `r` in the TUI to recompile/reload and immediately see which sentences match and which AST nodes/groups matched or failed. For extension crates, rebuild via `tools/build-extension-packages.sh` and point `--template` at the exported JSON (or the package directory after rebuild).

`rulesc match` remains the compact tester for scripts/CI; `rulesc trace`/`rulesc tui` are the explanatory tools.

## 8. Versioned compilers and old extensions

An extension package ships **declarative template JSON** (`rules_json`) with a `language_version`, not a serialized host AST. The host compiles it at load time; therefore:

- Current host supports `language_version` `1..=2`; the same compiler handles both with strict gating (v2 fields such as `definitions`, `if`, `else` are rejected in v1 packs). A v1 extension therefore keeps working with the current v2 compiler.
- If a future AST or matching semantic change cannot be kept backward-compatible, add a new `language_version` and preserve the old compiler semantics for older versions. The intended pattern is versioned compiler entrypoints (for example `compile_v1`, `compile_v2`, selected by the pack's `language_version`) and version-aware runtime behavior where needed. Old extensions then keep using their old parser semantics without being rewritten; new extensions opt into the new version.
- `CompiledRule` and `CompiledPattern` carry the source `language_version` so tooling/debuggers can display which compiler contract produced a rule.

## 9. Semantic groups instead of raw word lists

Templates should reference semantic groups rather than inline raw word alternatives such as `(to|into)`. Host standard lexicons include:

- function classes: `@article`, `@ownership`, `@demonstrative`, `@demonstrative_singular`, `@recent`, `@wh_choice`, `@wh_word`, `@quantifier_all`, `@prep_*`, `@prep_search`, `@prep_time`, `@verb_positive`/`@verb_negative`, `@verb_good`/`@verb_bad` (aliases of positive/negative; also `@good_verbs`/`@bad_verbs`), `@verb_create`, `@verb_remove`, `@verb_cancel`, `@verb_show`, `@verb_query`, etc.;
- local domain lexicons can be composed from standard groups and extra domain words (for example a notes-local `delete_verb` includes `@verb_remove` plus the ASR alias `delay`).

Examples:

```text
(old) @append_verb {body:rest} (to|into) @last_note
(new) @append_verb {body:rest} @prep_to @last_note

(old) @verb_cancel [@article|@ownership] @timer_noun
(new) @verb_cancel [@article|@ownership|@demonstrative] @timer_noun
```

`@verb_cancel`/`@verb_bad` include `eliminate`, so the phone transcript line `Eliminate this timer.` matches `timer_cancel_current` exactly through the `@verb_cancel` group and `@demonstrative` (`this`) without a bespoke raw-word rule.

## 10. Using `rulesc trace` for your own templates

1. Author the template in Rust (`extensions/<name>/src/templates.rs`) or export JSON with `template_json()` / `encode_rules`.
2. For a standalone JSON draft, run `rulesc trace draft.json "your test sentence"`; for a built package run `rulesc trace path/to/package "..."`.
3. Read from the top down: tokens → outcome → selected candidate/formula → AST tree. The `detail` lines explain group branch choices, captures, similarity values, skipped optionals and ambiguity variants.
4. Use `rulesc tui --examples examples/command-examples.txt --template ...` for a live multi-template view; edit and press `r`.
5. Run `rulesc check path/to/package` and `rulesc grammar path/to/package` before building the final WASM package.
