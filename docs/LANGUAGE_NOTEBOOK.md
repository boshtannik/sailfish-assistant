# Natural-Language Language Notebook

Working notes on turning the Rules Language into a reusable semantic language
instead of collections of raw phrases. These notes borrow structural ideas
from **David Wynn Miller's "Quantum Language" / "Quantum Grammar"**
(`C.-S.-S.-C.-P.-S.-G.`), while keeping only the useful classification ideas:
his legal/sovereign-citizen claims and style rules (13-word sentences,
colon/hyphen names, rejection of pronouns/adverbs, "vowel + two consonants =
void contract") are not adopted and have been rejected by courts.

## 1. What DWM's "Quantum Grammar" describes

Sources consulted (2026-12-29):

- GitHub `lismore/MathematicalInterfaceForLanguage` — the 0–9 numbered
  sentence-class interface.
- GitHub wiki summaries of Quantum Grammar / Parse Syntax.
- `dwmlc.net/communication-methods` and `davidwynnmillerbook.com` —
  prepositions, articles/ownership, positional opposites.
- Wikipedia / Skeptical Inquirer / court opinions — context and caveats that
  the system is a constructed legalistic dialect, widely considered
  pseudolegal/nonsensical.

### 1.1 The 0–9 class interface

Miller assigns every word to a numbered role:

| Code | Class | Notes |
|---|---|---|
| 0 | conjunction | `and`, `or`; neutral connector |
| 1 | adverb | modifier / change / motion |
| 2 | verb | action / thinking |
| 3 | adjective | modifies noun |
| 4 | pronoun | stands for a noun |
| 5 | preposition / position | locates/anchors in time or space |
| 6 | article / "lodio" | ownership / determination (`a`, `an`, `the`, `this`, `my`, `our`, ...) |
| 7 | noun / fact | person, place, thing, fact |
| 8 | past time | `from`, `-ed`, `has` |
| 9 | future time | `to` |

Useful takeaway: **words are typed roles in a sentence contract**, not
unstructured strings. Every template token can belong to a named class.

### 1.2 Positional phrase and contrasts

- The core "positional-lodio-fact" phrase is **5·6·7**:
  `preposition → article/ownership → noun` (`for the book`, `with my note`).
- Location is expressed as **opposites**:
  - `in ↔ out`, `on ↔ off`
  - `over/above ↔ under/below`
  - `left ↔ right`
  - `up ↔ down`
  - `before ↔ after`
- Time has polarity: **past / now / future** (`from`/`to` distinctions).
- Verbs have **positive** (`do`, `create`, `add`, `build`) and
  **negative/undo** (`undo`, `destroy`, `subtract`, `remove`) polarity.
- Grammar aims at unambiguous, bidirectional contracts: the same semantic
  roles should survive re-reading and should not silently flip direction.

## 2. Mapping to our Rules Language

Our language already has the pieces needed for a "regex for natural
language":

```text
TOML template
  → lexicons/macros (semantic word classes + reusable fragments)
  → AST: and / or / optional / slot / lexicon-group
  → compiled NFA/fuzzy matcher + typed slot parsers
  → runtime predicate guards + else branch
```

What was missing was a **host-level shared ontology** so every skill uses the
same classes instead of re-declaring `a|an|the`, `to|for|about`,
`cancel|stop|remove`, etc.

### 2.1 What is implemented now

- `crates/assistant-extensions/src/lexicon.rs` exposes `standard_lexicons()`,
  merged into every template pack before compilation. Local `[lexicons]`
  still override a standard group (important for self-contained packs and
  backwards compatibility, e.g. notes' local `article` includes `my`).
- Standard groups include:
  - Function classes: `article`, `ownership`, `demonstrative`, `wh_choice`,
    `wh_word`, `quantifier_all`, `conjunction`, `pronoun`.
  - Preposition/direction families: `prep_to`, `prep_from`, `prep_for`,
    `prep_topic`, `prep_with`, `prep_in`, `prep_out`, `prep_over`,
    `prep_under`, `prep_left`, `prep_right`, `prep_up`, `prep_down`,
    `prep_before`, `prep_after`, `prep_between`, `prep_location`,
    `prep_time`, and umbrella `preposition`.
  - Verb polarity/action families: `verb_positive`, `verb_negative`,
    `verb_create`, `verb_remove`, `verb_cancel`, `verb_show`, `verb_query`,
    `verb_change`, `verb_move`, `verb_schedule`, `verb_help`.
  - State/grammar helpers: `state_active`.
- Templates can now write generalized structures such as:

```toml
"@verb_cancel [@article|@ownership] @timer_noun"
"@wh_choice are [@quantifier_all] [@article|@ownership] @timer_noun"
"@verb_schedule [@article] timer for {duration:duration} [@timer_title]"
```

  instead of raw `a|an|the`, `to|for|about`, or per-skill cancel lists.
- AST output preserves the semantic group name on expanded `or` nodes:

```json
{ "kind": "or", "group": "verb_cancel", "choices": [ ... ] }
```

  This keeps templates inspectable as semantic groups even though the matcher
  compiles them to ordinary alternatives/NFAs. (`group` is omitted for plain
  `(a|b)` alternatives.)
- Timer templates were refactored as the first consumer: local timer file now
  has only domain lexicons (`remind_phrase`, `timer_noun`, `timer_state`,
  `alarm_phrase`) and uses standard groups for articles, ownership,
  determiners, question words, prepositions, and verb families.

### 2.2 Examples of the abstraction

| Raw wording | Generalized template structure |
|---|---|
| `stop the timer`, `cancel my timer`, `remove a timer` | `@verb_cancel [@article\|@ownership] @timer_noun` |
| `what/which timers are active/available/there` | `@wh_choice [@quantifier_all] [@article\|@ownership] @timer_noun are [@state_active]` |
| `set a timer for 5 minutes to tea` | `@verb_schedule [@article] timer for {duration} [(@prep_to\|@prep_for\|@prep_topic) [@article] {title:rest}]` |
| `move it over/under the box` | `move it (@prep_over\|@prep_under) [@article] box` |
| `create/add/do it` vs `undo/remove/destroy/subtract it` | `@verb_positive it` / `@verb_negative it` |

## 3. More ideas worth adopting gradually

1. **Semantic metadata, not just word lists.** Store relations for groups:
   - `opposites`: `prep_in ↔ prep_out`, `prep_over ↔ prep_under`,
     `prep_left ↔ prep_right`, `prep_up ↔ prep_down`,
     `prep_before ↔ prep_after`, `prep_to ↔ prep_from`.
   - `polarity`: positive vs negative/undo verbs.
   - `role`: article/determiner/preposition/verb/noun/adverb/pronoun.
   - `time`: past/now/future markers.
2. **Agreement constraints at compile time.** Compute singular/plural and
   `a/an` compatibility rather than enumerating every valid combination.
   This fixes the combinatorial noise seen when expanding `@article` across
   options (e.g. `a alarm`, `all timer`).
3. **Group-preserving AST everywhere.** Keep lexicons as `Group` AST nodes
   (done for `or` via `group`), preserve macro names (`Macro`/`Sequence`
   provenance), and annotate named captures with semantic roles.
4. **Bidirectional/contradiction checks.** A future validator can reject
   impossible contracts such as combining both `prep_in` and `prep_out` for
   the same object slot, or require an opposite mapping to stay consistent.
5. **Template expansion/corpus generator.** Generate sentence variations from
   AST groups (like the timer variation list) and flag ungrammatical
   combinations; use it as a test corpus and as an authoring preview.
6. **Shared standard macros per intent family.** Once groups stabilize, expose
   reusable patterns like `list_query`, `cancel_target`, `append_to_owner`,
   not just word classes.
7. **Apply the same ontology to notes/time/notes skills.** Replace local
   `article|the|my`, `read_verb`, `delete_verb` etc. with `@article`,
   `@ownership`, `@verb_show`, `@verb_query`, `@verb_remove` where exact,
   keeping domain-specific nouns/slots local.
8. **Compositional conditional semantics.** The v2 predicate layer (`if`,
   `else/otherwise`, `[is]`) is the contract layer: predicates can talk about
   locations, existence, polarity, and state; `otherwise` aliases keep English
   branch names natural.

## 4. Next concrete steps

- [ ] Add semantic metadata (opposites/polarity/role) beside standard group
      definitions and expose it through `rulesc` / docs.
- [ ] Add an AST `group` label for single-option lexicons too and include
      standard group definitions in AST/checker introspection.
- [ ] Refactor `notes.commands.en.toml` and `time.commands.en.toml` to consume
      standard groups where meaning matches.
- [ ] Add agreement constraint checks and a template-sentence expander to
      preview/validate generated variations.
- [ ] Add regression tests for group expansion, polarity/opposite semantics,
      and shared-class matching across multiple skills.
