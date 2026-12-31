//! Optional semantic canonicalizer between raw user text and the template parser.
//!
//! The parser remains the source of truth. When a direct match is missing or
//! low-confidence, an optional [`Canonicalizer`] (for example a small local
//! Qwen model) rewrites the utterance into one canonical sentence taken from
//! an installed extension template. The rewritten sentence is fed back
//! through the same parser and must reach an automatic-execution confidence
//! band before anything runs.

use std::collections::{BTreeMap, BTreeSet};

use crate::generator::{generate_sentences_limited_with_pattern, GeneratedSentence, GrammarMode};

pub const CANONICALIZER_TOP_K: usize = 5;
pub const MAX_CANONICAL_EXAMPLES_PER_COMMAND: usize = 2;
pub const MAX_CONTEXT_LINE_CHARS: usize = 180;
pub const MAX_CANONICAL_ANSWER_CHARS: usize = 300;

pub const CANONICALIZER_SYSTEM_PROMPT: &str = "\
You are a command canonicalizer for a local phone assistant.\n\
Rewrite the user's message into ONE short canonical English command sentence using ONLY the allowed command examples.\n\
Do not call tools, do not output JSON, do not explain, and do not invent commands or arguments.\n\
Use the context only to resolve references such as it, that, those, or the other one.\n\
Use the user's actual values for times, titles and text; do not copy sample numbers from the examples.\n\
If no allowed command fits, or the context is insufficient, reply exactly NONE.\n\
Reply with only the canonical sentence or NONE.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CanonicalExample {
    pub extension: String,
    pub command: String,
    pub action: String,
    pub text: String,
}

#[derive(Debug, Clone)]
pub struct CanonicalizeRequest {
    pub input: String,
    pub context: Vec<String>,
    pub examples: Vec<CanonicalExample>,
}

impl CanonicalizeRequest {
    /// Render the user-side prompt. The system instructions are provided
    /// separately through [`CANONICALIZER_SYSTEM_PROMPT`].
    pub fn render_user_prompt(&self) -> String {
        let mut out = String::new();
        if !self.context.is_empty() {
            out.push_str("CONTEXT:\n");
            for line in &self.context {
                out.push_str("- ");
                out.push_str(line);
                out.push('\n');
            }
        }
        out.push_str("ALLOWED COMMANDS:\n");
        if self.examples.is_empty() {
            out.push_str("- (none)\n");
        } else {
            for example in &self.examples {
                out.push_str("- ");
                out.push_str(&example.text);
                out.push('\n');
            }
        }
        out.push_str("USER:\n");
        out.push_str(&self.input);
        out.push_str("\nOUTPUT:");
        out
    }
}

/// Rewrites raw user input into a canonical sentence for the AST parser.
///
/// Returning `Ok(None)` means "no rewrite / NONE". Errors are treated as
/// fallback-to-parser failures by the runtime.
pub trait Canonicalizer: Send {
    fn canonicalize(&mut self, request: &CanonicalizeRequest) -> Result<Option<String>, String>;
}

/// Normalize a model/rewriter answer into a canonical sentence. `NONE`,
/// empty output, code fences and common answer prefixes are handled here.
pub fn parse_canonical_answer(raw: &str) -> Option<String> {
    let mut line = raw
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with("```"))?;
    line = line.trim_matches(|ch| {
        matches!(
            ch,
            '`' | '"' | '\'' | '\u{201c}' | '\u{201d}' | '\u{2018}' | '\u{2019}'
        )
    });
    let lower = line.to_lowercase();
    for prefix in ["output:", "canonical:", "sentence:", "command:"] {
        if lower.starts_with(prefix) {
            line = line[prefix.len()..].trim();
            break;
        }
    }
    line = line.trim_matches(|ch| {
        matches!(
            ch,
            '`' | '"' | '\'' | '\u{201c}' | '\u{201d}' | '\u{2018}' | '\u{2019}'
        )
    });
    let lower = line.trim().to_lowercase();
    if lower.is_empty()
        || lower == "none"
        || lower == "none."
        || lower == "null"
        || lower == "n/a"
        || line.chars().count() > MAX_CANONICAL_ANSWER_CHARS
    {
        return None;
    }
    Some(line.trim().to_string())
}

/// Generate one compact canonical example per command from a template JSON.
pub fn examples_from_template(
    extension_id: &str,
    template_json: &str,
    max_per_command: usize,
) -> Vec<CanonicalExample> {
    let Ok(sentences) =
        generate_sentences_limited_with_pattern(template_json, GrammarMode::Strict, 64)
    else {
        return Vec::new();
    };
    let mut by_command: BTreeMap<String, (String, BTreeMap<usize, Vec<GeneratedSentence>>)> =
        BTreeMap::new();
    for (pattern_index, sentence) in sentences {
        by_command
            .entry(sentence.command.clone())
            .or_insert_with(|| (sentence.action.clone(), BTreeMap::new()))
            .1
            .entry(pattern_index)
            .or_default()
            .push(sentence);
    }
    let mut out = Vec::new();
    for (command, (action, patterns)) in by_command {
        // Keep the best sentence per pattern, then take the best distinct
        // patterns so examples cover different phrasings of the command.
        let mut candidates: Vec<GeneratedSentence> = patterns
            .into_values()
            .filter_map(|mut group| {
                group.sort_by(|left, right| {
                    canonical_example_score(&command, &right.text)
                        .cmp(&canonical_example_score(&command, &left.text))
                        .then_with(|| left.text.chars().count().cmp(&right.text.chars().count()))
                });
                group.into_iter().next()
            })
            .collect();
        candidates.sort_by(|left, right| {
            canonical_example_score(&command, &right.text)
                .cmp(&canonical_example_score(&command, &left.text))
                .then_with(|| left.text.chars().count().cmp(&right.text.chars().count()))
        });
        let mut seen = BTreeSet::new();
        let mut added = 0;
        for candidate in candidates {
            let lower = candidate.text.to_lowercase();
            if lower.contains("timed:") || lower.split_whitespace().any(|word| word == "t1") {
                continue;
            }
            if !seen.insert(candidate.text.clone()) {
                continue;
            }
            out.push(CanonicalExample {
                extension: extension_id.to_string(),
                command: command.clone(),
                action: action.clone(),
                text: candidate.text,
            });
            added += 1;
            if added >= max_per_command.max(1) {
                break;
            }
        }
    }
    out
}

fn canonical_example_score(command: &str, text: &str) -> i32 {
    let lower = text.to_lowercase();
    let length = text.chars().count() as i32;
    let mut score = 100 - (length / 4);
    if length < 10 {
        score -= 30;
    } else if length > 70 {
        score -= (length - 70) * 2;
    } else if length <= 40 {
        score += 10;
    }
    let words: Vec<&str> = lower
        .split(|ch: char| !ch.is_alphanumeric() && ch != ':')
        .filter(|word| !word.is_empty())
        .collect();
    for bad in [
        "t1",
        "timed:249",
        "timed",
        "towards",
        "toward",
        "into",
        "regarding",
        "concerning",
        "his",
        "her",
        "its",
        "their",
        "our",
        "your",
        "these",
        "those",
        "both",
        "each",
        "every",
        "any",
        "some",
    ] {
        if words.contains(&bad) {
            score -= 25;
        }
    }
    if words.windows(2).any(|pair| pair[0] == pair[1]) {
        score -= 40;
    }
    let has_clock_marker = words.iter().any(|word| matches!(*word, "am" | "pm"));
    let has_duration_marker = words.iter().any(|word| {
        matches!(
            *word,
            "second" | "seconds" | "minute" | "minutes" | "hour" | "hours" | "min" | "mins"
        )
    });
    if words.contains(&"in") && has_clock_marker {
        score -= 25;
    }
    if words.contains(&"at") && has_duration_marker {
        score -= 25;
    }
    if has_clock_marker && !words.contains(&"at") {
        score -= 15;
    }
    let mut good_bonus = 0;
    for (good, weight) in [
        (" in ", 3),
        (" to ", 2),
        (" for ", 2),
        (" the ", 1),
        (" a ", 1),
        (" an ", 1),
        (" at ", 1),
        (" my ", 1),
        (" me ", 1),
        (" is ", 1),
        (" are ", 1),
    ] {
        if lower.contains(good) {
            good_bonus += weight;
        }
    }
    score += good_bonus.min(6);
    for part in command.split('_').filter(|part| part.len() >= 2) {
        if words.contains(&part) {
            score += 5;
        }
    }
    score
}

/// Token-set retrieval for the top-K canonical examples. This is deliberately
/// dependency-free for the prototype; it can later be swapped for embeddings.
pub fn select_examples(
    examples: &[CanonicalExample],
    input: &str,
    limit: usize,
) -> Vec<CanonicalExample> {
    if examples.is_empty() || limit == 0 {
        return Vec::new();
    }
    let query = retrieval_tokens(input);
    let mut scored: Vec<(usize, usize, CanonicalExample)> = examples
        .iter()
        .enumerate()
        .map(|(index, example)| {
            let mut haystack = String::new();
            haystack.push_str(&example.text);
            haystack.push(' ');
            haystack.push_str(&example.command.replace('_', " "));
            haystack.push(' ');
            haystack.push_str(&example.action.replace('_', " "));
            haystack.push(' ');
            haystack.push_str(&example.extension);
            let haystack = retrieval_tokens(&haystack);
            let overlap = query
                .iter()
                .filter(|token| haystack.iter().any(|item| token_matches(item, token)))
                .count();
            (overlap, index, example.clone())
        })
        .collect();
    scored.sort_by(|left, right| right.0.cmp(&left.0).then_with(|| left.1.cmp(&right.1)));
    scored
        .into_iter()
        .take(limit)
        .map(|(_, _, example)| example)
        .collect()
}

fn token_matches(haystack: &str, needle: &str) -> bool {
    haystack == needle
        || (haystack.len() >= 4
            && needle.len() >= 4
            && (haystack.starts_with(needle) || needle.starts_with(haystack)))
}

fn retrieval_tokens(input: &str) -> BTreeSet<String> {
    const STOP_WORDS: &[&str] = &[
        "a", "an", "the", "to", "for", "in", "on", "of", "me", "my", "it", "is", "are", "at",
        "with", "by", "from", "and", "or", "this", "that", "please", "could", "you", "can",
        "would", "some", "any",
    ];
    let mut out = BTreeSet::new();
    for word in input
        .split(|ch: char| !ch.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
    {
        if STOP_WORDS.contains(&word.as_str()) {
            continue;
        }
        out.insert(word.clone());
        if let Some(category) = synonym_category(&word) {
            out.insert(category.to_string());
        }
    }
    out
}

fn synonym_category(word: &str) -> Option<&'static str> {
    match word {
        "cancel" | "stop" | "delete" | "remove" | "erase" | "clear" | "eliminate" | "terminate"
        | "abort" | "kill" | "purge" | "end" => Some("cancel"),
        "timer" | "timers" | "timepiece" | "countdown" => Some("timer"),
        "alarm" | "alarms" | "wakeup" | "wake" => Some("alarm"),
        "note" | "notes" | "memo" => Some("note"),
        "set" | "start" | "create" | "make" | "schedule" | "add" | "write" => Some("create"),
        "show" | "list" | "display" | "see" | "read" | "what" | "which" => Some("list"),
        "find" | "search" | "look" => Some("search"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_canonical_answer_and_none() {
        assert_eq!(
            parse_canonical_answer("  set a timer for 5 minutes. \n"),
            Some("set a timer for 5 minutes.".to_string())
        );
        assert_eq!(
            parse_canonical_answer("Output: \"wake me up in 30 minutes\""),
            Some("wake me up in 30 minutes".to_string())
        );
        assert_eq!(parse_canonical_answer("NONE"), None);
        assert_eq!(parse_canonical_answer("none."), None);
        assert_eq!(parse_canonical_answer("```\n```"), None);
    }

    #[test]
    fn generated_examples_are_sensible_and_retrievable() {
        let timers = examples_from_template("timers", &extension_timers::template_json(), 2);
        for example in &timers {
            println!("timer-example {:?}: {}", example.command, example.text);
        }
        let timer_create = timers
            .iter()
            .find(|example| example.command == "timer_create")
            .expect("timer_create example");
        assert!(
            timer_create.text.contains("timer for 5 minutes"),
            "{}",
            timer_create.text
        );

        let alarms = examples_from_template("alarms", &extension_alarms::template_json(), 2);
        for example in &alarms {
            println!("alarm-example {:?}: {}", example.command, example.text);
        }
        let wake_examples: Vec<&CanonicalExample> = alarms
            .iter()
            .filter(|example| example.command == "wake_up")
            .collect();
        assert!(!wake_examples.is_empty());
        assert!(wake_examples
            .iter()
            .any(|example| example.text.contains("wake me up")));
        assert!(wake_examples
            .iter()
            .any(|example| example.text.contains("5 minutes")));

        let notes = examples_from_template("notes", &extension_notes::template_json(), 2);
        for example in &notes {
            println!("note-example {:?}: {}", example.command, example.text);
        }
        assert!(!notes.is_empty());
        for example in timers.iter().chain(alarms.iter()).chain(notes.iter()) {
            assert!(!example.text.contains("timed:"), "{example:?}");
            assert!(
                !example.text.split_whitespace().any(|word| word == "t1"),
                "{example:?}"
            );
        }
        let time = examples_from_template("time", &extension_time::template_json(), 2);
        for example in &time {
            println!("time-example {:?}: {}", example.command, example.text);
        }
        assert!(!time.is_empty());

        let selected = select_examples(&alarms, "wake me up in half an hour", 3);
        assert_eq!(selected[0].command, "wake_up", "{selected:?}");
    }

    #[test]
    fn renders_prompt_with_context_examples_and_input() {
        let request = CanonicalizeRequest {
            input: "destroy the tea timer".into(),
            context: vec!["Active timers: \"tea\" (5 minutes)".into()],
            examples: vec![CanonicalExample {
                extension: "timers".into(),
                command: "timer_cancel_current".into(),
                action: "timers_cancel".into(),
                text: "cancel the timer".into(),
            }],
        };
        let prompt = request.render_user_prompt();
        assert!(prompt.contains("CONTEXT:\n- Active timers"));
        assert!(prompt.contains("ALLOWED COMMANDS:\n- cancel the timer"));
        assert!(prompt.ends_with("destroy the tea timer\nOUTPUT:"));
    }

    #[cfg(feature = "qwen-canonicalizer")]
    #[test]
    #[ignore = "requires SA_TEST_GGUF pointing to a local Qwen2.5-0.5B Q4 GGUF"]
    fn qwen_canonicalizer_smoke() {
        let path = std::env::var("SA_TEST_GGUF").expect("SA_TEST_GGUF");
        let mut canonicalizer = super::qwen::QwenCanonicalizer::from_gguf(path).unwrap();
        let request = CanonicalizeRequest {
            input: "put my alarm clock on for half an hour from now".into(),
            context: Vec::new(),
            examples: vec![CanonicalExample {
                extension: "alarms".into(),
                command: "wake_up".into(),
                action: "alarms_wake".into(),
                text: "wake me up in 5 minutes".into(),
            }],
        };
        let output = canonicalizer.canonicalize(&request).unwrap();
        if let Some(sentence) = output {
            assert!(
                sentence.contains("wake") || sentence.contains("alarm"),
                "{sentence}"
            );
        }
    }
}

/// Optional real-model canonicalizer using the existing pure-Rust Candle
/// Qwen/Llama GGUF loader. Disabled unless the `qwen-canonicalizer` feature is
/// enabled, so the normal GUI/parser build stays lean.
#[cfg(feature = "qwen-canonicalizer")]
pub mod qwen {
    use std::path::PathBuf;

    use assistant_llm::{CandleConfig, CandleModel};

    use super::{
        parse_canonical_answer, CanonicalizeRequest, Canonicalizer, CANONICALIZER_SYSTEM_PROMPT,
    };

    const DEFAULT_N_CTX: usize = 1024;
    const DEFAULT_MAX_TOKENS: usize = 24;

    pub struct QwenCanonicalizer {
        model: CandleModel,
    }

    impl QwenCanonicalizer {
        pub fn from_gguf(model_path: impl Into<PathBuf>) -> Result<Self, String> {
            Self::from_gguf_with_limits(model_path, DEFAULT_N_CTX, DEFAULT_MAX_TOKENS)
        }

        pub fn from_gguf_with_limits(
            model_path: impl Into<PathBuf>,
            n_ctx: usize,
            max_tokens: usize,
        ) -> Result<Self, String> {
            let mut config = CandleConfig::new(model_path.into());
            config.n_ctx = n_ctx;
            config.max_tokens = max_tokens;
            config.system_instructions = CANONICALIZER_SYSTEM_PROMPT.to_string();
            let model = CandleModel::new(config).map_err(|error| error.to_string())?;
            Ok(Self { model })
        }
    }

    impl Canonicalizer for QwenCanonicalizer {
        fn canonicalize(
            &mut self,
            request: &CanonicalizeRequest,
        ) -> Result<Option<String>, String> {
            let prompt = request.render_user_prompt();
            if std::env::var_os("SAILFISH_ASSISTANT_DEBUG_CANONICALIZER").is_some() {
                eprintln!("[canonicalizer prompt]\n{prompt}");
            }
            let raw = self
                .model
                .generate_text(&prompt)
                .map_err(|error| error.to_string())?;
            if std::env::var_os("SAILFISH_ASSISTANT_DEBUG_CANONICALIZER").is_some() {
                eprintln!("[canonicalizer raw] {raw}");
            }
            Ok(parse_canonical_answer(&raw))
        }
    }
}
