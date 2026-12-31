# Canonicalizer prototype (optional small-LLM fallback)

This is a **contained, opt-in prototype**: the deterministic template parser
remains the source of truth, and a tiny LLM can only rewrite low-confidence
input into one canonical English sentence before the parser is run again.

Without a canonicalizer attached, the runtime behaves exactly as before.

## Flow

```
user input -> AST parser -> exact / >= 0.90 confidence -> execute skill (no LLM)
                         -> low confidence / ambiguous / no match
                              -> optional canonicalizer (context + top-K examples)
                              -> one canonical sentence or NONE
                              -> AST parser re-run
                              -> automatic match? execute : original fallback UX
```

- Fast path: `MatchStatus::Exact` or approximate confidence `>= 0.90` never calls
  the model.
- Gate: approximate `< 0.90`, ambiguous, below-threshold and no-match inputs try
  the optional canonicalizer once.
- Validation: the rewritten sentence is parsed again and is accepted only if it
  reaches exact or `>= 0.90` confidence. Otherwise the original confirmation,
  suggestions, or unknown-command reply is preserved.
- Destructive actions still go through the normal confirmations (`notes_delete`,
  `notes_remove_text`, etc.); canonicalization never bypasses host policy or
  capability validation.
- Pending clarifications are checked before the canonicalizer. If the pending
  resolver returns `NotAnAnswer`, the new user input can fall through to the
  canonicalizer.

## Runtime API

`assistant-extensions::canonicalizer` provides:

- `Canonicalizer` trait: `fn canonicalize(&mut self, request: &CanonicalizeRequest)`
  returns `Result<Option<String>, String>` (`None` = `NONE`).
- `CanonicalizeRequest`: raw input, compact context lines, top-K
  `CanonicalExample`s, `render_user_prompt()`.
- `parse_canonical_answer`: strips code fences/quotes/prefixes and maps
  `NONE`/empty/null to `None`.
- `examples_from_template`: generates bounded strict canonical examples from an
  extension's embedded `rules_json`, picks one best sentence per distinct
  pattern, and filters placeholder sample ids (`timed:…`, `t1`).
- `select_examples`: dependency-free token/synonym overlap retrieval for the
  top-K prompt examples.

Runtime attachment:

```rust
let mut runtime = ExtensionRuntime::load(timers, notes, &extensions_dir);
runtime.set_canonicalizer(Box::new(my_canonicalizer));
// runtime.clear_canonicalizer(); runtime.has_canonicalizer();
```

`ExtensionRuntime` keeps a compact context history (last 4 actions/replies,
recent/last-edited note labels, active timer labels and active alarm labels).
It does not send the full chat transcript to the model.

## Fake canonicalizer tests and usage-log harness

`tests/canonicalizer_harness.rs` and unit tests cover:

- exact/high-confidence fast path with zero canonicalizer calls;
- low-confidence rewrites such as:
  - `Stop late this timer.` -> `stop the timer`
  - `delete the other timer.` -> `delete the timer`
  - `Great timer for 3 minutes.` -> `set a timer for 3 minutes`
  - indirect alarm and note phrasing;
- context lines containing active timers/alarms/notes and last action;
- destructive `delete this note` confirmation remaining in place;
- `NONE`, nonsense rewrites and model errors falling back to the original UX.

Run the default harness:

```bash
cargo test -p assistant-extensions --test canonicalizer_harness
cargo test -p assistant-extensions --lib canonicalizer
```

## Optional Qwen 0.5B adapter and probe

The real-model adapter is behind the `qwen-canonicalizer` Cargo feature, so the
normal GUI/RPM build stays lean and has no LLM dependency:

```bash
cargo run --release -p assistant-extensions --features qwen-canonicalizer \
  --bin canonicalizer-probe -- \
  --model /path/to/Qwen2.5-0.5B-Instruct-Q4_K_M.gguf \
  "could you act as my alarm clock in half an hour to drink coffee"
```

The probe loads the normal bundled extensions into a temporary directory,
attaches `QwenCanonicalizer` (Candle GGUF loader, `n_ctx=1024`,
`max_tokens=24`, canonicalizer system prompt), and prints replies and latency.
Set `SAILFISH_ASSISTANT_DEBUG_CANONICALIZER=1` to print the compact prompt and
raw model output. The probe also accepts `--extensions DIR`, `--n-ctx N`,
`--max-tokens N`, and reads stdin lines when no sentence arguments are given.

### Initial benchmark notes (PC CPU, Qwen2.5-0.5B-Instruct Q4_K_M)

- The model loads and runs through the existing Candle path.
- First measured turns took roughly **18–24 seconds each** on the PC CPU used
  for this prototype, even with `max_tokens=24`, which is too slow for a phone
  turn as-is.
- Quality was mixed: the 0.5B model sometimes output a canonical sentence from
  the examples but copied/substituted the wrong number (`wake me up in 15
  minutes` for “half an hour”), so parser validation alone cannot guarantee
  semantic correctness of untouched numeric slots.
- The canonicalizer probe currently runs on PC only; wiring it into the GUI
  behind an optional model flag is intentionally left for the next step until
  prompt/grammar/latency experiments show a usable configuration.

This prototype gives us a safe integration seam and a measurement harness before
committing to a particular model/runtime or changing the GUI defaults.
