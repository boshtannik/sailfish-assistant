# Experiment: semantic features, agreement rules and frame constraints

**Branch:** `experiment/semantic-features` (merged into `master`)
**Status:** experimental feature set merged in release `0.1.0-95`; templates now live in Rust→WASM extension packages (release `0.1.0-97`, D-073); runtime matching remains permissive by default

## Why this experiment exists

Shared semantic groups (`@article`, `@ownership`, `@verb_cancel`, `@prep_*`,
etc.) give the AST a good vocabulary, but raw group expansion is a Cartesian
product. That is useful for broad parser coverage — unusual or ASR-garbled
commands can still match — but it produces many ungrammatical combinations:

```text
set an timer for 5 minutes
set a timer for 5 minutes towards tea
what did all my timers are active
some her timer
```

The goal of this branch is to test a **feature/constraint layer** alongside
the matcher, not to break permissive runtime matching.

## Prototype implemented

`crates/assistant-extensions/src/grammar.rs` adds pure, testable checks:

1. **Article agreement**
   - `indefinite_article_for(word)` returns `a` or `an` from the following
     sound, with practical exceptions (`hour`→`an`, `university`/`user`→`a`,
     initialisms, etc.).
   - `check_article_agreement(article, next_word)` rejects `an timer`,
     `a alarm`, `a hour`, etc.
2. **Number/determiner agreement**
   - `Number` (`Singular`, `Plural`, `Mass`) and `NounFeatures`.
   - `check_determiner_phrase(determiners, noun, noun_features)` checks:
     - `a/an` requires singular and sound agreement;
     - `this/that` singular, `these/those` plural;
     - `every/each` singular;
     - `all/both` plural/mass (`all timer` rejected, `all timers` accepted);
     - `some/any/no` plural/mass;
     - at most one central determiner; predeterminers (`all`/`both`) come
       first and cannot combine with `a/an`; conflicts like `the my` rejected.
3. **Subject–auxiliary agreement**
   - `check_subject_auxiliary(NounFeatures, "is"/"are"/...)`.
4. **Frame constraints**
   - `FRAME_TIMER_TITLE` allows `to/for/about` but rejects
     `towards/regarding/concerning/into`.
   - `FRAME_TIMER_LIST` restricts listing verbs to
     `show/list/display/give/tell` (so `launch`/`print`/`read` can be treated
     as out-of-frame if desired).

Run the experiment tests:

```bash
cargo test -p assistant-extensions grammar::
```

## Design principle: parser permissive, generation constrained

The deployed matcher should continue matching unusual input (the user noticed
weird commands "surprisingly work" — that is valuable coverage). Features and
agreement should first be used for:

- **constrained generation** (preview/expand only grammatical combinations),
- **diagnostics/warnings** in `rulesc check` or a new `rulesc grammar`,
- **ranking/confidence** hints,
- **template linting** (e.g. warn when an optional block can create `a alarm`).

Only after validation should we decide whether any constraint becomes a hard
error in matching or package install.

## Next steps on this branch

- [x] Attach feature annotations to standard lexicon entries and local
      nouns (`number`, `vowel_sound`, `animacy`, etc.); optional TOML
      `[features]` in packs and merged into `rules_ast`/`CompiledRules`.
      Built-in timers/notes now include `[features]` for `timer/timers`,
      `alarm/alarms`, `note/notes`, `line/lines`, etc.
- [x] Add constrained sentence generator applying these checks
      (`src/generator.rs`): expands ASTs with group provenance, filters article
      sound, determiner/number, auxiliary agreement, `did`+`is/are` ASR-repair
      combos, and timer_title/timer_list/wake_up frames; real timer id sample.
      `rulesc generate --stats` reports **2,297** valid sentences after final
      frame/quantifier/incomplete-sentence tightening (down from 13,120 raw
      expansions); `rulesc grammar` reports 41 aggregated warnings across seven
      diagnostic kinds.
- [x] Add `rulesc generate [--stats] <template.json|extension-dir>` preview CLI (unfiltered
      reference remains `/tmp/generated_sentences.txt`; filtered output is
      `/tmp/generated_sentences2.txt`).
- [x] Add `rulesc grammar [--json] [--strict] <template.json|extension-dir>` warnings/diagnostics
      for templates (non-rejecting by default; `--strict` exits 1).
- [x] Model agreement/conflict diagnostics in AST/compiler (`analyze_grammar` →
      `GrammarReport`/`GrammarDiagnostic` with `article_agreement`,
      `determiner_agreement`, `auxiliary_agreement`, `asr_repair_question`,
      `frame_preposition`, `frame_verb`, `quantifier_target`, `incomplete_sentence`)
      without rejecting permissive runtime matching.
- [x] Expand frame specs (`timer_title`, `timer_create`, `timer_list`, `wake_up`,
      `note_append`, `note_remove`) and collocation metadata (quantified timers
      cannot combine with a specific id).
- [x] Write regression corpus of accepted/rejected generated examples in
      `crates/assistant-extensions/tests/grammar_corpus.rs`, plus rulesc CLI test.
- [x] Replace raw string literals in new match blocks with constants/enums
      (`ARTICLE_*`, `WORD_*`, `AUX_*`, `FrameId`, `GrammarIssueKind`, command/
      group/slot/parser constants).
- [x] Optional permissive mode: `GrammarMode::{Strict, Permissive}` and
      `rulesc generate --permissive` produce every raw expansion, while runtime
      matching remains permissive by default (poor grammar still matches).
- [x] Add typed `RulePackBuilder`/`CommandBuilder` in `assistant-extension-sdk`
      and migrate the bundled timers/notes/time and example templates into Rust;
      each extension compiles its template into its WASM (`rules_json`).
- [x] Unified architecture (D-073): all bundled and community extensions are
      self-contained Rust→WASM packages (`extension.toml` + `extension.wasm`)
      seeded/loaded through the same runtime; no TOML template files; host
      capabilities (notes/timers/system time+date) are permission-gated through
      `sailfish.capability`.

## Files touched on this branch

- `crates/assistant-extensions/src/grammar.rs` — feature/agreement/collocation
  prototype + tests (`WordFeatures`, `FeatureTable`, `standard_word_features`,
  `[features]` merge helpers, `FRAME_WAKE_UP`).
- `crates/assistant-extensions/src/generator.rs` — constrained AST sentence
  generator + grammar diagnostics + tests (`GrammarMode::{Strict, Permissive}`).
- `crates/assistant-extension-sdk/src/template.rs` — typed Rust
  `RulePackBuilder` / `CommandBuilder` template builders embedded into WASM.
- `extensions/{notes,time,timers}/src/templates.rs` — bundled Rust-defined
  templates and WASM package artifacts (`package/extension.toml` + `.wasm`).
- `crates/assistant-extensions/src/bin/rulesc.rs` — `rulesc generate [--stats]`,
  `rulesc grammar [--json] [--strict]`.
- `crates/assistant-extensions/tests/grammar_corpus.rs` — accepted/rejected
  regression corpus; `tests/rulesc.rs` — CLI generate/grammar test.
- `crates/assistant-extensions/src/rules.rs` — `RulePack.features`.
- `crates/assistant-extensions/src/lib.rs` — exposes `pub mod grammar`,
  re-exports feature types/checks, exposes features in `RulePackAst` and
  `CompiledRules::features()`.
- `extensions/{timers,notes}/src/templates.rs` — local noun feature annotations
  (embedded in the WASM template JSON).
- `docs/EXPERIMENT_SEMANTIC_FEATURES.md` — this note.

## Feature annotations

Rust builder (`.feature(word, inanimate_number(Number::Singular, false))`), serialized in template JSON as:

```json
"features": {
  "timer": { "number": "singular", "vowel_sound": false, "animacy": "inanimate" },
  "timers": { "number": "plural", "vowel_sound": false, "animacy": "inanimate" },
  "alarm": { "number": "singular", "vowel_sound": true, "animacy": "inanimate" }
}
```

- `number`: `"singular" | "plural" | "mass"`
- `vowel_sound`: optional bool override for `a`/`an` (otherwise sound heuristic)
- `animacy`: `"animate" | "inanimate"`
- Host standard feature overrides (`standard_word_features()`) merge with pack
  features; local entries win. `rulesc ast` includes the merged `features`
  table; `CompiledRules::features()` exposes it to tooling/generators.
