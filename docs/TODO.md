# TODO


## Unified WASM extensions architecture (release 0.1.0-97, D-073)

- [x] All extensions (bundled `notes`/`time`/`timers` + community) are self-contained Rust→WASM packages (`extension.toml` + `extension.wasm`) loaded by the same extension runtime.
- [x] Removed in-memory hard-coded built-in templates and host `invoke_builtin`/allowlist special cases; seeded WASM packages into the user extensions directory (`builtin-wasm-1`), preserving deletions and migrating release-96/legacy state.
- [x] Replaced TOML template files with Rust-authored templates using `assistant-extension-sdk` builders (`RulePackBuilder`/`CommandBuilder`), embedded in WASM `rules_json`.
- [x] Fixed WASM `sailfish.capability` host bridge: notes/timers/system capabilities gated by manifest permissions (`notes.read`/`notes.write`/`timers.read`/`timers.write`/`system.read`); added `system.read` permission; unit test for denial/allow.
- [x] Updated `rulesc` CLI/tooling and tests to JSON templates + extension package dirs; `rulesc check`/`match`/`grammar`/`generate` support package dirs; workspace 147 tests passing.

## Parser groups, trace debugger and ranked-candidate UX (release 0.1.0-98, D-074)

- [x] Refactor bundled templates away from raw inline word alternatives to semantic groups: add/enrich standard lexicons (`demonstrative_singular`, `recent`, `prep_search`, `copula_singular`, `time_now`, `verb_good`/`verb_bad`/`good_verbs`/`bad_verbs`, `verb_cancel` with `eliminate`, etc.) and compose local named lexicons; `Eliminate this timer.` matches `timer_cancel_current`.
- [x] Versioned compiler contract documented/implemented: templates ship declarative JSON + `language_version`; compiler dispatcher supports 1..=2 with old-version semantics preserved; `CompiledRule` carries extension/language versions.
- [x] Add trace-capable compiler structures (`TraceAst`, shared slot options, fuzzy steps, ranked `search_matches*` API with exact/approximate/ambiguous/below-threshold status and ambiguity metadata).
- [x] Add `rulesc trace [--json]` layer-by-layer parser debugger (tokens, groups, AST nodes, per-node confidence/spans/status, formula, extra tokens, ambiguity, incomplete progress) and `rulesc tui` interactive multi-template/examples debugger with candidate cycling, template overview and live reload.
- [x] Add runtime confirmation/suggestion UX: high-confidence approximate auto-executes; borderline asks yes/no; ambiguous/below-threshold suggestions offer up to 3 numbered choices; legacy destructive confirmations remain.
- [x] Bump built-in package seed marker to `builtin-wasm-2`; rebuild bundled WASM packages; add trace/TUI/runtime UX/group tests and docs (`docs/PARSER_DEBUGGER.md`, RULES_LANGUAGE, EXTENSIONS).

## Aligned layered chart visualization (release 0.1.0-99, D-075)

- [x] Replace indented AST trace rendering with aligned layer chart shared by `rulesc trace` and `rulesc tui`: input → tokens → bottom AST leaves/slots → higher groups/optionals/alternatives → template, centered over token spans with per-node confidence/ambiguity.
- [x] Use `unicode-width` display widths for token columns, labels, wrapping, padding and horizontal slicing; add `[`/`]` chart panning and `h`/`?` in-TUI legend toggle; keep skipped/missing/extra details as compact notes.
- [x] Update trace/TUI tests and `docs/PARSER_DEBUGGER.md`; relaunch terminal debugger window with the aligned chart.

## Opposite hints, `@prep_of`/`@prep`, and TUI legend (release 0.1.0-100, D-076)

- [x] Add `@prep_of` (`of`), include `of` in `@preposition`, add `@prep` alias for the umbrella group; document genitive/partitive distinction as frame/role semantics rather than token-level group.
- [x] Add explicit `OPPOSITE_PAIRS` metadata and `opposite_group`/`groups_are_opposites` helpers; `rulesc check` emits non-failing `HINT [opposites]` suggestions (and JSON `hints`) when a template uses a semantic group without its converse; public `template_hints_from_source`/`template_hints_from_extension_dir`.
- [x] Add `h`/`?`-toggle in-TUI legend panel explaining chart layers, symbols/confidence/ambiguity markers, notes and controls; move chart panning to `[`/`]`; add legend render test and docs.
- [x] Update docs/tests; relaunch local debugger in gnome-terminal with the updated TUI.

## Human-friendly identifiers for notes, timers and wake alarms (release 0.1.0-101, D-077)

- [x] Add shared `assistant-extension-sdk::humanize` formatting: full-word durations, 24h clock time, ordinals, timer labels and creation-order duplicate disambiguation; delegate `datetime::format_duration_human`.
- [x] Notes: limit titles to first line / 8 words / 60 chars; add `label`, `disambiguator`, `duplicate_index`, `duplicate_total` computed across notes by creation order (`rowid`); use human labels in notes WASM replies and runtime create/update/delete/remove/clarification/confirmation prompts; resolve duplicate disambiguators and direct title phrases.
- [x] Timers: add `kind`/`alarm_time_seconds`/`created_ms` to `Timer`, parse `type`/`createdDate`/`timeOfDayWithSeconds` in `TimedBackend`, preserve alarm metadata in `MemoryTimerBackend`, enrich all timer JSON with human labels (name+duration / duration / alarm set time), return cancelled timer/label; timer WASM replies use labels only.
- [x] Runtime timer prompts/matching accept names, durations, alarm times and duplicate order; remove ids/raw seconds from user-facing timer clarification and note delete prompts; add SDK/capability/runtime tests including transcript regression and docs (D-077, EXTENSIONS, README); release 0.1.0-101 verified on phone.

## Live timer remaining time and separate alarms extension (release 0.1.0-102, D-078)

- [x] Make `TimedBackend` derive countdown remaining time from `Tick`/`triggerTime - now` (fallback configured duration), so timer labels show live time left; add deterministic timed parser test.
- [x] Split wake-up alarms into a separate bundled Rust→WASM `alarms` extension/package (`alarms_wake/list/get/cancel`, template, manifest, `alarms.read`/`alarms.write` permissions, `alarms.*` capabilities); strip wake-up commands/actions/lexicons from `timers`.
- [x] Filter `TimerStore` domains (`list_timers/get_timer/cancel_timer` vs `list_alarms/get_alarm/cancel_alarm`), isolate runtime timer/alarm reference resolution and clarifications, add `alarm_active`/`alarm_exists` predicates; make all wake-ups (clock and duration) create Sailfish Clock alarms with set-time labels; keep legacy `Wake up` countdown events on the alarms side.
- [x] Add timer/alarm separation and permission tests, update generator/grammar corpus, seed marker `builtin-wasm-4`, package versions timers v0.9.0 / alarms v0.1.0, docs; release 0.1.0-102 built/installed/verified on phone with 4 WASM extensions.

## Stable live timer labels and hide expired timers (release 0.1.0-103, D-079)

- [x] Filter expired countdown events (live remaining 0) out of active timer lists/clarifications; add capabilities coverage.
- [x] Add `initial_duration_seconds` metadata and match timer clarifications against the exact prompt snapshot stored in pending state, so answers like `for 1 minute 48 seconds` still resolve after the countdown ticks; strip leading `for`/`in`/`about` and accept live or configured duration.
- [x] Add runtime snapshot test, update docs, release 0.1.0-103 verified on phone with 4 extensions and preserved notes/timers.

## Clock visibility for wake-up alarms and wake titles (release 0.1.0-104, D-080)

- [x] Refresh background `jolla-clock` after timed create/cancel so Nemo.Alarms' model repopulates and newly created wake-up alarms/timers appear in Sailfish Clock tabs; test runner call.
- [x] Add optional wake-up alarm title suffix (`@alarm_title`) so `wake me up in 2 minutes to drink a coffee` creates a 2-minute alarm titled `drink a coffee` instead of misparsing the whole phrase as 14:00; include custom title in reply; add runtime test.
- [x] Bump alarms v0.1.1 / seed `builtin-wasm-5`, rebuild packages, update docs, release 0.1.0-104 verified on phone (175 tests).

## Revert Clock-process pkill workaround (release 0.1.0-105, D-081)

- [x] Remove `pkill -x jolla-clock`/Clock refresh behavior and test/doc claims; retain wake-up title suffix parsing.
- [x] Rebuild/install release 0.1.0-105 and verify app still loads 4 WASM extensions cleanly without touching notes/timers.

## Canonicalizer prototype (release 0.1.0-106, D-082)

- [x] Add `canonicalizer` module: `Canonicalizer` trait, request/prompt rendering, `NONE` parsing, bounded per-pattern canonical example generation from extension templates, dependency-free top-K retrieval.
- [x] Wire confidence-gated fallback into `ExtensionRuntime`: exact/≥0.90 bypass; other match statuses call optional canonicalizer, reparse rewritten sentence, accept only exact/≥0.90, otherwise preserve original confirmation/suggestions/unknown fallback; compact context history/active entity summary; destructive confirmations preserved.
- [x] Add fake canonicalizer unit tests + usage-log harness integration test; default workspace 183 tests passing, clippy/fmt clean.
- [x] Add optional `qwen-canonicalizer` feature with `QwenCanonicalizer` using existing Candle GGUF loader, `CandleModel::generate_text`, and `canonicalizer-probe --model PATH`; document prototype, safety flow and initial PC benchmark (Qwen 0.5B ~18–24 s/turn, numeric mistakes; GUI wiring deferred).

## Timer title between “timer” and duration (release 0.1.0-107, D-083)

- [x] Add `timer_create` patterns accepting `{title:rest}` between `timer` and `for {duration}` and before `timer`; `set the timer pizza for 5 minutes,` now matches exactly with title `pizza` and duration 300s instead of asking an 89% clarification with title `Timer`.
- [x] Add parser/runtime tests for the usage-log sentence and title-before-timer variant; bump timers v0.9.1 and seed marker `builtin-wasm-6`; rebuild packages and docs.

## Fix timer recipient/title swap regression and alarm “me” phrases (release 0.1.0-108, D-084)

- [x] Remove unsafe `{title:rest} timer` word-order pattern that captured `me a` in `Make me a timer for 20 seconds.` / `set me a timer for 20 seconds.`; keep safe `timer {title:rest} for duration` for `set the timer pizza for 5 minutes,` and add explicit `(me|us) [@article] timer` recipient pattern.
- [x] Add `set me [@article] alarm` alarm phrases so `set me an alarm in 2 minutes.` is exact; verify `wake me up in 2 minutes to drink a coffee.` remains exact (120s, title `drink a coffee`).
- [x] Add separate parser/runtime tests per example; bump timers v0.9.2, alarms v0.1.2, seed marker `builtin-wasm-7`; workspace 193 tests passing, clippy/fmt clean; docs/release updated.

## Clear history and larger PTT button (release 0.1.0-109, D-085)

- [x] Add explicit `Clear history` chat menu option (replaces `New chat`); stopping speech, clearing persisted transcript and resetting runtime pending/recent conversation context without touching notes, timers, alarms or extensions.
- [x] Move PTT microphone into a large centered button above the message field; widen input row accordingly; update voice hint. Add runtime context-clear test; workspace 194 tests passing.

## Stable timer identity from initial duration (release 0.1.0-110, D-086)

- [x] Make timer labels/prompts use configured `initial_duration_seconds` so identification does not change while dictating; keep live `duration_seconds` for expiry/matching and show a `; N left` suffix in the `timers` list.
- [x] Verify alarms: clock alarms use fixed set clock time (stable); legacy countdown wake-ups use initial duration. Add SDK tests for initial/live timer labels and alarm stability.
- [x] Strip filler-only reference ids (`please` etc.) so `Delete the timer please.` cancels a sole timer directly and prompts with stable labels when multiple exist; add runtime test; bump timers v0.9.3, alarms v0.1.3, seed `builtin-wasm-8`; 196 tests passing.

## Approximate clarification answers (release 0.1.0-111, D-087)

- [x] Extend clarification-answer token matching with shared fuzzy `literal_similarity` and `do`→`to` homophone canonicalization; `Do put in the pizza.` now selects `"to put in the pizza" (3 minutes)` instead of failing.
- [x] Add runtime regression test from the exact log timers/answer and rules similarity assertion; workspace 197 tests passing, clippy/fmt clean.

## Voice-only input and larger PTT button (release 0.1.0-112, D-088)

- [x] Remove text input field and send button from MainPage; keep only centered push-to-talk + status/busy indicators.
- [x] Enlarge PTT button to `Theme.itemSizeLarge * 2` with `Theme.iconSizeExtraLarge` microphone icon; update Models & voice hint.

## Note title append/delete and stale suggestion recovery (release 0.1.0-113, D-089)

- [x] Add `note_append_by_title` and title-based list delete patterns; `Add into to-do list to buy the bread.` / `Append to do list to buy milk.` append clean bodies and `delete to do list.` asks destructive confirmation.
- [x] Abandon pending numbered-suggestion prompts when a new non-number command arrives; strip optional `to/for/about` connector from timer titles before duration (`drink the tea`, not `to drink the tea`).
- [x] Add runtime log-sequence test; bump notes v0.13.0, timers v0.9.4, seed marker `builtin-wasm-9`; workspace 198 tests passing, clippy/fmt clean.

## Semantic features and constraints (merged from `experiment/semantic-features`)

Merged into `master` and released in `0.1.0-95`; templates unified into Rust→WASM extension packages in `0.1.0-97`. Runtime matching stays permissive; grammar checks are optional tooling/diagnostics.

- [x] Start branch + initial `grammar.rs` prototype: article sound agreement, number/determiner compatibility, subject–auxiliary agreement, frame prepositions/verbs, tests.
- [x] Attach feature annotations (`number`, `vowel_sound`, `animacy`) to standard/host feature overrides and local nouns via template `features`; expose merged feature table in `rules_ast` and `CompiledRules::features()`; annotate bundled timers/notes nouns.
- [x] Add constrained sentence generator applying feature/agreement checks; compare filtered output with `/tmp/generated_sentences.txt` (13,120 raw expansions → **2,297** filtered after frame/quantifier/incomplete-sentence tightening; `/tmp/generated_sentences2.txt`). `generator.rs` filters article/determiner/number/auxiliary agreement, did+is/are ASR repair combinations, quantifier+id conflicts, and timer_create/timer_title/timer_list/timer_get/wake_up/note frame constraints.
- [x] Add `rulesc generate [--stats] <template.json|extension-dir>` generator preview CLI.
- [x] Add `rulesc grammar [--json] [--strict] <template.json|extension-dir>` warnings/diagnostics without rejecting permissive runtime matching (strict mode only makes the diagnostic command exit non-zero).
- [x] Model agreement/conflict diagnostics in AST/compiler (`analyze_grammar` → `GrammarReport`/`GrammarDiagnostic` with article/determiner/auxiliary/asr-repair/frame-preposition/frame-verb/quantifier-target/incomplete-sentence kinds) without rejecting runtime matching by default.
- [x] Expand frame specs (`timer_title`, `timer_create`, `timer_list`, `wake_up`, `note_append`, `note_remove`) and collocation metadata (quantified targets cannot take a specific id).
- [x] Build regression corpus of accepted/rejected generated examples (`tests/grammar_corpus.rs`) plus rulesc generate/grammar CLI test.
- [x] Replace raw string literals in new match/matches blocks with constants/enums (`grammar.rs` words/articles/aux/frames/prefixes, `generator.rs` commands/groups/slots/parsers, `FrameId` enum, `GrammarIssueKind` enum).
- [x] Make grammar filtering optional: `GrammarMode::{Strict, Permissive}`, `generate_sentences(source, mode)`, `generate_permissive_sentences`, and `rulesc generate --permissive`; runtime matcher remains permissive and poor grammar still matches (e.g. `set an timer`, `what did the timer are?`).
- [x] Add typed Rust template builders in `assistant-extension-sdk` and migrate bundled timers/notes/time + hello example into Rust; templates compile into each extension WASM (`rules_json`), with no TOML template files. Bundled + community packages share one loader/runtime and capability/permission bridge (D-073).

## Documentation / contract

- [ ] Choose final project name / app id (current working name: Sailfish Assistant; directory `sailfish-assistant`)
- [x] Finalize `MCP_CONTRACT.md` v0.1 and freeze snapshot at `docs/contracts/0.1.md` (manifest rules, risk/annotations, capabilities/permissions, help schema, metadata format, versioning policy)
- [ ] Define `mcp-lint` rules and CLI (`check`, `docs`, later `new`/`test`)
- [ ] Design install-time conformance badge UI/state model:
  - [ ] pass/fail/warnings, contract version, runtime, architecture compatibility shown separately
  - [ ] result tied to package hash; host-local validation before enable
  - [ ] `mcp-lint --format json` result schema
- [ ] Write ADR for WASM host ABI and runtime choice (`wasmi` vs `wasmtime`)

## Stage 1 — PC text prototype

- [ ] Choose local LLM model/runtime for PC tests (non-thinking instruct with tool calling; benchmark with local server)
- [x] Set up Cargo workspace:
  - [x] core (conversation loop, tool registry, policy, confirmations)
  - [x] model adapter trait + deterministic scripted/dev model for tests
  - [x] plugin host / runtime abstraction (`Plugin` trait, `PluginRegistry`)
  - [x] CLI frontend (text prototype + demo)
- [x] Implement `timers` MCP plugin:
  - [x] manifest + contract metadata
  - [x] tools: `timers_help`, `timers_create`, `timers_list`, `timers_get`, `timers_cancel`
  - [x] PC timer backend (in-memory)
  - [x] Sailfish `timed` backend (`TimedBackend` + `--timer-backend timed`, live-tested on phone)
- [x] Implement `notes` MCP plugin over the Jolla Notes SQLite database:
  - [x] open default Jolla Notes DB path (`~/.local/share/com.jolla/notes/QML/OfflineStorage/Databases/8b63c31a7656301b3f7bcbbfef8a2b6f.sqlite`) or `--notes-db` override
  - [x] compatible `notes(pagenr, color, body)` schema check/creation, `.ini` metadata, SQLite busy timeout
  - [x] tools: `notes_help`, `notes_list`, `notes_search`, `notes_get`, `notes_create`, `notes_append`
  - [x] create at pagenr 1 with existing page shift + palette color; append preserves pagenr/color; size limits and truncation
- [x] Tool-call loop tests:
  - [x] valid calls
  - [x] malformed arguments → structured error → limited retry
  - [x] confirmation required / denied
  - [x] destructive action blocked without host confirmation
  - [x] prompt-injection content in tool output cannot bypass policy/confirmation
- [x] End-to-end scripted demo on PC: timers + notes flow
- [x] Local OpenAI-compatible HTTP adapter (`assistant-llm`) with loopback-only endpoint, tool-call parsing and transcript/tool-result mapping
- [ ] Run/benchmark a real local model server (llama.cpp/Ollama-compatible) with `timers`/`notes` and tune system prompt/model choice
- [x] Embedded llama.cpp adapter (`embedded-llama` feature) + real Qwen2.5-0.5B smoke test
- [ ] Tune/benchmark larger/non-thinking model for reliable multi-turn tool calls; consider HTTP server benchmark too
- [ ] Consider streaming responses
- [x] Persist transcript/session history and audit log to disk (`Core::with_persistence`, CLI `--state-dir`)
- [ ] Wire `mcp-lint` validation into `PluginRegistry`/host install path (currently registry validates metadata internally; CLI needs install/load validation)

## Stage 2 — Plugin tooling

- [x] Basic Rust contract SDK: typed tool definitions + `schemars` schema + docs/help rendering
- [x] `mcp-lint check`, `docs`, `badge` on generated `PackageMetadata` JSON
- [ ] `mcp.toml` manifest loading / package directory layout (`mcp.toml` + generated metadata) in `mcp-lint` (currently metadata JSON includes manifest)
- [ ] Rust derive/macro SDK for typed tools and auto-generated `<resource>_help`
- [x] WASM plugin loader prototype (`wasmi`): load module, call tool, validate `ToolResult`, fuel metering, limits, trap handling
- [x] Shared host capabilities crate (`assistant-capabilities`) for timers/notes
- [x] Host capability bridge/imports for WASM plugins (`sailfish.capability`), effective-grant permission checks, write output-buffer preflight
- [x] WASM SDK helper crate (`assistant-wasm-sdk`): `export_plugin!`, host capability helper, contract re-exports
- [x] Real compiled Rust→WASM example plugin (`examples/wasm-example-plugin`) with package + build script
- [x] Package-dir loading (`mcp.toml` + metadata + artifact checks) in `mcp-lint`
- [x] Host/CLI package install flow: load package dir, run same validation, show badge/hash, prompt/auto permissions, register WASM plugin
- [x] Share `HostCapabilities` state between built-in plugins and WASM bridge (timers + notes `Arc<Mutex<...>>`)
- [x] Persist installed packages/grants (`packages.json`, `--list-packages`, `--uninstall-package`)
- [x] Native fallback loader (`assistant-native`, JSON stdio protocol, timeout/limits) + example package + CLI install support
- [x] Derive/proc-macro SDK (`assistant-wasm-sdk-macros`: `#[assistant_plugin]` + `#[tool]`) + example plugin migrated
- [x] Multi-version contract registry in host/linter (`ContractRegistry`; 0.1 builtin, 0.2 coexistence test; unknown versions rejected)

## Stage 3/4 — Sailfish OS

- [x] Sailfish Silica frontend (`harbour-sailfish-assistant`): chat, model settings, About/Cover, launcher icon + desktop entry
- [x] Sailfish timed backend for timers (live-tested on phone)
- [x] RPM packaging / `mbuild` script (`sailfish-assistant-0.1.0-96.aarch64.rpm`, installed on phone; GUI, Models & voice and on-device models verified)
- [x] Test headless binary on Xperia 10 IV (timed, notes, WASM package install)
- [ ] On-device embedded LLM packaging/cross-build (PC feature works; HTTP adapter on Sailfish works)
- [ ] Permissions/confirmation UI for dangerous plugin tools
- [x] Voice: local STT (`whisper-cli`) + TTS (`piper`), model download/reuse, hold-to-talk and auto/button spoken replies

## Design corrections (from docs/ARCHITECTURE.md review)

- [x] English-only PoC (D-045): English command parser/default recognition/English replies; Extensions page shows live registered plugins/tools; note create/read-last `bread`/`read` bug fixed
- [x] Split built-in extensions into separate timers/notes/time packages; move main options to pull-up drawer under prompt input (D-048)
- [x] Uniform extension packages + install/delete controls (D-047): built-in seeded as normal package; Extensions page delete + install from file/archive/URL; zip/tar extraction; live reload
- [x] Release 64 PoC architecture (D-046): shared Rust rule engine + extension `commands.en.toml` rules + optional WASM actions in GUI; no LLM/MCP in app; example WASM extension; tests 92
- [x] Explicit deterministic command fast path (legacy D-044/63): `assistant-intents`/`IntentModel` restored for recognized timers/notes/read-last-note/time-date commands; calls real MCP tools through Core; works with or without a downloaded model; free-form delegated to LLM (D-043 interface retained)
- [x] Rules Language v2 in assistant (D-064): `[is]` definitions, `if` predicate guards, `else` branches, AST/checker/`rulesc` support (`--fact`, branch/guard output), host predicates `file_exists`/`note_exists`/`timer_active`, policy validation for else actions
- [x] Model-facing MCP interface (D-043): resource-grouped tool catalog with schemas/help instructions in prompts; generated `<resource>_help` with arguments/examples/error guidance; actionable field-level errors + `Hint:` on every plugin/host miscall; exact prompt documented in `docs/LLM_PROMPT.md`
- [ ] Inject current time/timezone into Core model context (documented in ARCHITECTURE; still missing)
- [ ] Make actionable error requirements normative in contract 0.2 (keep frozen 0.1 untouched)
- [x] Improve STT command accuracy: English Whisper initial prompt + broadened time/date grammar variants
- [ ] Add host capability imports/permissions to extension WASM ABI (currently sandboxed action ABI has no OS capability imports)
- [ ] Evaluate grammar libraries for the English PoC: Hassil templates + Duckling durations, optional Vosk/PocketSphinx constrained ASR; plugin-provided sentence templates (`intents/en.yaml`) in contract 0.2 so new MCPs extend the fast path automatically
- [ ] Benchmark and choose a genuinely reliable on-device LLM runtime/model on Xperia 10 IV (structured/constrained tool calls + latency budget); only list models as ready after on-device tool-call checks (measured: Qwen2.5 0.5B candle turn ~80 s with ~755-token prompt; weak-model JSON/schema slips observed)
- [ ] Enforce per-turn wall-clock timeout/cancel and progress/streaming limits in the model worker (Core currently limits steps, not time)
- [ ] Add on-screen confirmation UI for destructive tools (e.g. notes delete) before exposing `notes_delete`; keep notes delete out of v1 until then
- [x] Reconcile README/ROADMAP/DECISIONS with actual architecture; keep frozen contract snapshots immutable (normative error changes go to contract 0.2)

## Open questions

- [ ] final app/project name and package id (remember Sailfish `APPLICATION` identifiers must avoid hyphens)
- [ ] local LLM runtime/model choice and speed on Xperia 10 IV
- [ ] exact permission sheet UX and how capability grants are stored/revoked
- [ ] whether/when to support non-Rust plugin authoring via WASM languages
