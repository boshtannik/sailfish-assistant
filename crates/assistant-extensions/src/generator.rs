//! Experimental constrained sentence generator and grammar diagnostics.
//!
//! Expands the compiled pattern ASTs, annotates tokens with their lexicon
//! group provenance, and filters combinations through the prototype grammar
//! checks in `grammar.rs`. The runtime matcher remains permissive; this module
//! is for previews, diagnostics and corpus generation.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::grammar::{
    check_article_agreement_with_features, check_determiner_phrase_with_features,
    check_frame_preposition, check_frame_verb, check_subject_auxiliary, is_copula_auxiliary,
    is_determiner, noun_features_for_word, FeatureTable, FrameId, ARTICLE_A, ARTICLE_AN, AUX_ARE,
    AUX_IS, AUX_WAS, AUX_WERE, WORD_ALL, WORD_ANY, WORD_BOTH, WORD_DID, WORD_EACH, WORD_EVERY,
    WORD_SOME, WORD_THESE, WORD_THOSE,
};
use crate::{rules_ast, PatternAstNode};

const COMMAND_TIMER_CREATE: &str = "timer_create";
const COMMAND_TIMER_LIST: &str = "timer_list";
const COMMAND_TIMER_GET: &str = "timer_get";
const COMMAND_TIMER_CANCEL: &str = "timer_cancel";
const COMMAND_WAKE_UP: &str = "wake_up";
const PREFIX_NOTE_APPEND: &str = "note_append";
const PREFIX_NOTE_REMOVE_TEXT: &str = "note_remove_text";
const PREFIX_NOTE_DELETE: &str = "note_delete";

const GROUP_PREP_PREFIX: &str = "prep_";
const GROUP_VERB_SCHEDULE: &str = "verb_schedule";
const GROUP_VERB_SHOW: &str = "verb_show";
const GROUP_PREP_TIME: &str = "prep_time";
const GROUP_APPEND_VERB: &str = "append_verb";
const GROUP_EXTEND_VERB: &str = "extend_verb";
const GROUP_APPEND_ONLY: &str = "append_only";
const GROUP_DELETE_VERB: &str = "delete_verb";

const SLOT_NAME_ID: &str = "id";
const SLOT_NAME_TITLE: &str = "title";
const SLOT_NAME_NAME: &str = "name";
const SLOT_NAME_BODY: &str = "body";
const SLOT_NAME_TEXT: &str = "text";
const SLOT_NAME_QUERY: &str = "query";

const PARSER_DURATION: &str = "duration";
const PARSER_CLOCK: &str = "clock";
const PARSER_DATE: &str = "date";
const PARSER_TIME_OFFSET: &str = "time_offset";
const PARSER_NUMBER: &str = "number";
const PARSER_DIGITS: &str = "digits";
const PARSER_WORD: &str = "word";
const PARSER_REST: &str = "rest";

const SAMPLE_ID: &str = "timed:249";
const SAMPLE_TITLE: &str = "tea";
const SAMPLE_BODY: &str = "buy milk";
const SAMPLE_QUERY: &str = "milk";
const SAMPLE_DURATION: &str = "5 minutes";
const SAMPLE_CLOCK: &str = "6 pm";
const SAMPLE_DATE: &str = "tomorrow";
const SAMPLE_TIME_OFFSET: &str = "in 2 hours";
const SAMPLE_NUMBER: &str = "5";
const SAMPLE_DIGITS: &str = "1";
const SAMPLE_WORD: &str = "t1";

const FINAL_AUXILIARIES: &[&str] = &[AUX_IS, AUX_ARE, AUX_WAS, AUX_WERE];
const QUANTIFIED_TARGET_WORDS: &[&str] = &[
    WORD_ALL, WORD_BOTH, WORD_EVERY, WORD_EACH, WORD_SOME, WORD_ANY, WORD_THESE, WORD_THOSE,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GrammarMode {
    /// Apply grammar/agreement/frame checks during generation.
    Strict,
    /// Disable grammar filtering and generate every raw template expansion
    /// (matches the old permissive behaviour).
    Permissive,
}

#[derive(Debug, Clone)]
pub struct GeneratedSentence {
    pub command: String,
    pub action: String,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GrammarIssueKind {
    ArticleAgreement,
    DeterminerAgreement,
    AuxiliaryAgreement,
    AsrRepairQuestion,
    FramePreposition,
    FrameVerb,
    QuantifierTarget,
    IncompleteSentence,
}

#[derive(Debug, Clone, Serialize)]
pub struct GrammarDiagnostic {
    pub kind: GrammarIssueKind,
    pub command: String,
    pub pattern: String,
    pub example: String,
    pub message: String,
    pub count: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct GrammarReport {
    pub raw_sentences: usize,
    pub valid_sentences: usize,
    pub diagnostics: Vec<GrammarDiagnostic>,
}

#[derive(Debug, Clone)]
struct GenToken {
    text: String,
    groups: Vec<String>,
}

#[derive(Debug, Clone)]
struct Violation {
    kind: GrammarIssueKind,
    message: String,
}

pub fn generate_sentences(
    source: &str,
    mode: GrammarMode,
) -> Result<Vec<GeneratedSentence>, String> {
    let ast = rules_ast(source)?;
    let features = &ast.features;
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for command in &ast.commands {
        for pattern in &command.patterns {
            for tokens in expand_node(&pattern.ast) {
                if tokens.is_empty() {
                    continue;
                }
                if mode == GrammarMode::Strict
                    && !sentence_violations(&tokens, features, &command.name).is_empty()
                {
                    continue;
                }
                let text = render_tokens(&tokens);
                if text.is_empty() || !seen.insert(text.clone()) {
                    continue;
                }
                out.push(GeneratedSentence {
                    command: command.name.clone(),
                    action: command.action.clone(),
                    text,
                });
            }
        }
    }
    Ok(out)
}

/// Bounded strict generation for runtime helpers such as canonical-example
/// prompts. Unlike [`generate_sentences`], this samples at most
/// `max_per_pattern` expansions per pattern instead of expanding the full
/// Cartesian product.
pub fn generate_sentences_limited(
    source: &str,
    mode: GrammarMode,
    max_per_pattern: usize,
) -> Result<Vec<GeneratedSentence>, String> {
    Ok(
        generate_sentences_limited_with_pattern(source, mode, max_per_pattern)?
            .into_iter()
            .map(|(_, sentence)| sentence)
            .collect(),
    )
}

/// Like [`generate_sentences_limited`], retaining the command pattern index so
/// callers can pick diverse examples across different phrasings.
pub fn generate_sentences_limited_with_pattern(
    source: &str,
    mode: GrammarMode,
    max_per_pattern: usize,
) -> Result<Vec<(usize, GeneratedSentence)>, String> {
    let ast = rules_ast(source)?;
    let features = &ast.features;
    let limit = max_per_pattern.max(1);
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for command in &ast.commands {
        for (pattern_index, pattern) in command.patterns.iter().enumerate() {
            for tokens in expand_node_limited(&pattern.ast, limit) {
                if tokens.is_empty() {
                    continue;
                }
                if mode == GrammarMode::Strict
                    && !sentence_violations(&tokens, features, &command.name).is_empty()
                {
                    continue;
                }
                let text = render_tokens(&tokens);
                if text.is_empty() || !seen.insert(text.clone()) {
                    continue;
                }
                out.push((
                    pattern_index,
                    GeneratedSentence {
                        command: command.name.clone(),
                        action: command.action.clone(),
                        text,
                    },
                ));
            }
        }
    }
    Ok(out)
}

fn expand_node_limited(node: &PatternAstNode, limit: usize) -> Vec<Vec<GenToken>> {
    if limit == 0 {
        return Vec::new();
    }
    match node {
        PatternAstNode::Literal { text } => vec![vec![GenToken {
            text: text.clone(),
            groups: Vec::new(),
        }]],
        PatternAstNode::Slot { name, parser } => vec![vec![GenToken {
            text: sample_slot(name, parser),
            groups: Vec::new(),
        }]],
        PatternAstNode::And { children } => expand_children_limited(children, limit),
        PatternAstNode::Or { choices, group } => {
            let per_choice = limit.div_ceil(choices.len().max(1)).max(1);
            let mut out = Vec::new();
            for choice in choices {
                for mut sequence in expand_node_limited(choice, per_choice) {
                    if let Some(group) = group {
                        for token in &mut sequence {
                            token.groups.push(group.clone());
                        }
                    }
                    out.push(sequence);
                    if out.len() >= limit {
                        return out;
                    }
                }
            }
            out
        }
        PatternAstNode::Optional { children } => {
            let mut out = vec![Vec::new()];
            out.extend(expand_children_limited(children, limit.saturating_sub(1)));
            out.truncate(limit);
            out
        }
    }
}

fn expand_children_limited(children: &[PatternAstNode], limit: usize) -> Vec<Vec<GenToken>> {
    if limit == 0 {
        return Vec::new();
    }
    let mut sequences = vec![Vec::new()];
    for child in children {
        let choices = expand_node_limited(child, limit);
        if choices.is_empty() {
            return Vec::new();
        }
        let per_prefix = limit.div_ceil(sequences.len().max(1)).max(1);
        let mut next = Vec::new();
        for prefix in &sequences {
            for suffix in choices.iter().take(per_prefix) {
                let mut joined = prefix.clone();
                joined.extend(suffix.iter().cloned());
                next.push(joined);
                if next.len() >= limit {
                    break;
                }
            }
            if next.len() >= limit {
                break;
            }
        }
        sequences = next;
    }
    sequences
}

pub fn generate_constrained_sentences(source: &str) -> Result<Vec<GeneratedSentence>, String> {
    generate_sentences(source, GrammarMode::Strict)
}

pub fn generate_permissive_sentences(source: &str) -> Result<Vec<GeneratedSentence>, String> {
    generate_sentences(source, GrammarMode::Permissive)
}

/// Analyze every raw template expansion and report grammar warnings without
/// rejecting the pack or changing the permissive runtime matcher.
pub fn analyze_grammar(source: &str) -> Result<GrammarReport, String> {
    let ast = rules_ast(source)?;
    let features = &ast.features;
    let mut raw_seen = BTreeSet::new();
    let mut valid_seen = BTreeSet::new();
    let mut diagnostics: BTreeMap<(GrammarIssueKind, String, String), (String, String, usize)> =
        BTreeMap::new();
    for command in &ast.commands {
        for pattern in &command.patterns {
            for tokens in expand_node(&pattern.ast) {
                if tokens.is_empty() {
                    continue;
                }
                let text = render_tokens(&tokens);
                if text.is_empty() {
                    continue;
                }
                raw_seen.insert(text.clone());
                let violations = sentence_violations(&tokens, features, &command.name);
                if violations.is_empty() {
                    valid_seen.insert(text);
                    continue;
                }
                for violation in violations {
                    let key = (violation.kind, command.name.clone(), pattern.source.clone());
                    let entry = diagnostics
                        .entry(key)
                        .or_insert_with(|| (text.clone(), violation.message.clone(), 0));
                    entry.2 += 1;
                }
            }
        }
    }
    let diagnostics = diagnostics
        .into_iter()
        .map(
            |((kind, command, pattern), (example, message, count))| GrammarDiagnostic {
                kind,
                command,
                pattern,
                example,
                message,
                count,
            },
        )
        .collect();
    Ok(GrammarReport {
        raw_sentences: raw_seen.len(),
        valid_sentences: valid_seen.len(),
        diagnostics,
    })
}

fn render_tokens(tokens: &[GenToken]) -> String {
    tokens
        .iter()
        .map(|token| token.text.as_str())
        .collect::<Vec<_>>()
        .join(" ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn expand_node(node: &PatternAstNode) -> Vec<Vec<GenToken>> {
    match node {
        PatternAstNode::Literal { text } => vec![vec![GenToken {
            text: text.clone(),
            groups: Vec::new(),
        }]],
        PatternAstNode::Slot { name, parser } => vec![vec![GenToken {
            text: sample_slot(name, parser),
            groups: Vec::new(),
        }]],
        PatternAstNode::And { children } => {
            let mut sequences = vec![Vec::new()];
            for child in children {
                let choices = expand_node(child);
                let mut next = Vec::new();
                for prefix in &sequences {
                    for suffix in &choices {
                        let mut joined = prefix.clone();
                        joined.extend(suffix.iter().cloned());
                        next.push(joined);
                    }
                }
                sequences = next;
            }
            sequences
        }
        PatternAstNode::Or { choices, group } => {
            let mut out = Vec::new();
            for choice in choices {
                for mut sequence in expand_node(choice) {
                    if let Some(group) = group {
                        for token in &mut sequence {
                            token.groups.push(group.clone());
                        }
                    }
                    out.push(sequence);
                }
            }
            out
        }
        PatternAstNode::Optional { children } => {
            let mut selected = vec![Vec::new()];
            for child in children {
                let choices = expand_node(child);
                let mut next = Vec::new();
                for prefix in &selected {
                    for suffix in &choices {
                        let mut joined = prefix.clone();
                        joined.extend(suffix.iter().cloned());
                        next.push(joined);
                    }
                }
                selected = next;
            }
            let mut out = vec![Vec::new()];
            out.extend(selected);
            out
        }
    }
}

fn sample_slot(name: &str, parser: &str) -> String {
    match name.to_lowercase().as_str() {
        SLOT_NAME_ID => SAMPLE_ID.to_string(),
        SLOT_NAME_TITLE | SLOT_NAME_NAME => SAMPLE_TITLE.to_string(),
        SLOT_NAME_BODY | SLOT_NAME_TEXT => SAMPLE_BODY.to_string(),
        SLOT_NAME_QUERY => SAMPLE_QUERY.to_string(),
        _ => sample_for_parser(parser),
    }
}

fn sample_for_parser(parser: &str) -> String {
    match parser {
        PARSER_DURATION => SAMPLE_DURATION.to_string(),
        PARSER_CLOCK => SAMPLE_CLOCK.to_string(),
        PARSER_DATE => SAMPLE_DATE.to_string(),
        PARSER_TIME_OFFSET => SAMPLE_TIME_OFFSET.to_string(),
        PARSER_NUMBER => SAMPLE_NUMBER.to_string(),
        PARSER_DIGITS => SAMPLE_DIGITS.to_string(),
        PARSER_WORD | PARSER_REST => SAMPLE_WORD.to_string(),
        _ => SAMPLE_WORD.to_string(),
    }
}

fn push_violation(out: &mut Vec<Violation>, kind: GrammarIssueKind, message: String) {
    if !out
        .iter()
        .any(|existing| existing.kind == kind && existing.message == message)
    {
        out.push(Violation { kind, message });
    }
}

fn sentence_violations(
    tokens: &[GenToken],
    features: &FeatureTable,
    command: &str,
) -> Vec<Violation> {
    let words: Vec<String> = tokens.iter().map(|t| t.text.to_lowercase()).collect();
    let mut violations = Vec::new();

    if let Some(last) = words.last() {
        if FINAL_AUXILIARIES.contains(&last.as_str()) {
            push_violation(
                &mut violations,
                GrammarIssueKind::IncompleteSentence,
                format!("sentence cannot end with auxiliary `{last}`"),
            );
        }
    }

    // The ASR-repair form "what did ... are ..." is permitted by the parser
    // for tolerance, but must not be generated as a normal sentence.
    if words.iter().any(|w| w == WORD_DID)
        && words.iter().any(|w| matches!(w.as_str(), AUX_IS | AUX_ARE))
    {
        push_violation(
            &mut violations,
            GrammarIssueKind::AsrRepairQuestion,
            format!("`{WORD_DID}` question cannot combine with `{AUX_IS}`/`{AUX_ARE}` in generated English"),
        );
    }

    // Article sound agreement (including next word even if not in features).
    for index in 0..tokens.len().saturating_sub(1) {
        if matches!(words[index].as_str(), ARTICLE_A | ARTICLE_AN) {
            if let Err(message) = check_article_agreement_with_features(
                &words[index],
                &tokens[index + 1].text,
                features,
            ) {
                push_violation(&mut violations, GrammarIssueKind::ArticleAgreement, message);
            }
        }
    }

    // Determiner–noun and nearby aux agreement for known nouns.
    for index in 0..tokens.len() {
        let Some(noun_features) = noun_features_for_word(&tokens[index].text, features) else {
            continue;
        };
        let mut start = index;
        while start > 0 && is_determiner(&tokens[start - 1].text) {
            start -= 1;
        }
        let determiners: Vec<&str> = tokens[start..index]
            .iter()
            .map(|token| token.text.as_str())
            .collect();
        if let Err(message) = check_determiner_phrase_with_features(
            &determiners,
            &tokens[index].text,
            noun_features,
            features,
        ) {
            push_violation(
                &mut violations,
                GrammarIssueKind::DeterminerAgreement,
                message,
            );
        }
        if start > 0
            && is_copula_auxiliary(&words[start - 1])
            && check_subject_auxiliary(noun_features, &words[start - 1]).is_err()
        {
            push_violation(
                &mut violations,
                GrammarIssueKind::AuxiliaryAgreement,
                format!(
                    "auxiliary `{}` does not agree with subject `{}`",
                    words[start - 1],
                    tokens[index].text
                ),
            );
        }
        if index + 1 < tokens.len()
            && is_copula_auxiliary(&words[index + 1])
            && check_subject_auxiliary(noun_features, &words[index + 1]).is_err()
        {
            push_violation(
                &mut violations,
                GrammarIssueKind::AuxiliaryAgreement,
                format!(
                    "auxiliary `{}` does not agree with subject `{}`",
                    words[index + 1],
                    tokens[index].text
                ),
            );
        }
    }

    // Frame/collocation constraints.
    if command == COMMAND_TIMER_CREATE {
        for token in tokens {
            if token
                .groups
                .iter()
                .any(|group| group.starts_with(GROUP_PREP_PREFIX))
            {
                if let Err(message) = check_frame_preposition(FrameId::TimerCreate, &token.text) {
                    push_violation(&mut violations, GrammarIssueKind::FramePreposition, message);
                }
            }
            if token
                .groups
                .iter()
                .any(|group| group == GROUP_VERB_SCHEDULE)
            {
                if let Err(message) = check_frame_verb(FrameId::TimerCreate, &token.text) {
                    push_violation(&mut violations, GrammarIssueKind::FrameVerb, message);
                }
            }
        }
    }
    if matches!(command, COMMAND_TIMER_LIST | COMMAND_TIMER_GET) {
        for token in tokens {
            if token.groups.iter().any(|group| group == GROUP_VERB_SHOW) {
                if let Err(message) = check_frame_verb(FrameId::TimerList, &token.text) {
                    push_violation(&mut violations, GrammarIssueKind::FrameVerb, message);
                }
            }
        }
    }
    if command == COMMAND_WAKE_UP {
        for token in tokens {
            if token.groups.iter().any(|group| group == GROUP_PREP_TIME) {
                if let Err(message) = check_frame_preposition(FrameId::WakeUp, &token.text) {
                    push_violation(&mut violations, GrammarIssueKind::FramePreposition, message);
                }
            }
        }
    }
    if matches!(command, COMMAND_TIMER_CANCEL | COMMAND_TIMER_GET)
        && tokens
            .iter()
            .any(|token| QUANTIFIED_TARGET_WORDS.contains(&token.text.to_lowercase().as_str()))
    {
        push_violation(
            &mut violations,
            GrammarIssueKind::QuantifierTarget,
            "quantified timers cannot be combined with a specific timer id".to_string(),
        );
    }
    if command.starts_with(PREFIX_NOTE_APPEND) {
        for token in tokens {
            if token.groups.iter().any(|group| {
                matches!(
                    group.as_str(),
                    GROUP_APPEND_VERB | GROUP_EXTEND_VERB | GROUP_APPEND_ONLY
                )
            }) {
                if let Err(message) = check_frame_verb(FrameId::NoteAppend, &token.text) {
                    push_violation(&mut violations, GrammarIssueKind::FrameVerb, message);
                }
            }
        }
    }
    if command.starts_with(PREFIX_NOTE_REMOVE_TEXT) || command.starts_with(PREFIX_NOTE_DELETE) {
        for token in tokens {
            if token.groups.iter().any(|group| group == GROUP_DELETE_VERB) {
                if let Err(message) = check_frame_verb(FrameId::NoteRemove, &token.text) {
                    push_violation(&mut violations, GrammarIssueKind::FrameVerb, message);
                }
            }
        }
    }
    violations
}

#[cfg(test)]
mod tests {
    use super::*;

    fn timers_source() -> String {
        extension_timers::template_json()
    }

    #[test]
    fn timer_generation_filters_ungrammatical_combinations() {
        let source = timers_source();
        let sentences = generate_constrained_sentences(&source).unwrap();
        let lines: Vec<String> = sentences.iter().map(|s| s.text.clone()).collect();
        assert!(lines.iter().any(|line| line == "set a timer for 5 minutes"));
        assert!(lines.iter().any(|line| line == "show me the timers"));
        assert!(lines.iter().any(|line| line == "stop the timer"));
        assert!(!lines
            .iter()
            .any(|line| line == "set timer for 5 minutes to"));
        assert!(!lines.iter().any(|line| line.contains("set an timer")));
        assert!(!lines.iter().any(|line| line.contains("all timer ")));
        assert!(!lines.iter().any(|line| line.contains("what are a timer")));
        assert!(!lines.iter().any(|line| line.contains(" did ")));
        assert!(!lines.iter().any(|line| line.contains("towards tea")));
        assert!(!lines
            .iter()
            .any(|line| line.starts_with("print ") && line.contains(" timers")));
        assert!(!lines.iter().any(|line| line.contains("delete every timer")));
        assert!(!lines.iter().any(|line| line.contains("launch a timer")));
    }

    #[test]
    fn alarm_generation_filters_ungrammatical_combinations() {
        let source = extension_alarms::template_json();
        let sentences = generate_constrained_sentences(&source).unwrap();
        let lines: Vec<String> = sentences.iter().map(|s| s.text.clone()).collect();
        assert!(lines.iter().any(|line| line == "set an alarm in 5 minutes"));
        assert!(lines.iter().any(|line| line == "show me the alarms"));
        assert!(lines.iter().any(|line| line == "cancel the alarm"));
        assert!(!lines.iter().any(|line| line.contains("set a alarm")));
        assert!(!lines.iter().any(|line| line.contains("wake up until")));
        assert!(!lines.iter().any(|line| line.contains("set alarm on")));
        assert!(!lines.iter().any(|line| line.contains("all alarm ")));
    }

    #[test]
    fn permissive_mode_keeps_poor_grammar_expansions() {
        let source = timers_source();
        let strict = generate_sentences(&source, GrammarMode::Strict).unwrap();
        let permissive = generate_sentences(&source, GrammarMode::Permissive).unwrap();
        let report = analyze_grammar(&source).unwrap();
        assert_eq!(permissive.len(), report.raw_sentences);
        assert_eq!(strict.len(), report.valid_sentences);
        assert!(permissive.len() > strict.len());
        assert!(permissive
            .iter()
            .any(|item| item.text.contains("set an timer")));
        assert!(permissive
            .iter()
            .any(|item| item.text.contains("what did the timer are")));
        assert!(!strict.iter().any(|item| item.text.contains("set an timer")));
        assert!(!strict
            .iter()
            .any(|item| item.text.contains("what did the timer are")));
    }

    #[test]
    fn grammar_report_diagnoses_without_rejecting_permissive_matcher() {
        let source = timers_source();
        let report = analyze_grammar(&source).unwrap();
        let generated = generate_constrained_sentences(&source).unwrap();
        assert_eq!(report.valid_sentences, generated.len());
        assert!(report.raw_sentences > report.valid_sentences);
        for kind in [
            GrammarIssueKind::ArticleAgreement,
            GrammarIssueKind::DeterminerAgreement,
            GrammarIssueKind::AuxiliaryAgreement,
            GrammarIssueKind::AsrRepairQuestion,
            GrammarIssueKind::FramePreposition,
            GrammarIssueKind::FrameVerb,
            GrammarIssueKind::QuantifierTarget,
            GrammarIssueKind::IncompleteSentence,
        ] {
            assert!(
                report.diagnostics.iter().any(|d| d.kind == kind),
                "missing diagnostic kind {kind:?}"
            );
        }
        let compiled = crate::CompiledRules::from_source(&source).unwrap();
        assert!(compiled.find_match("set an timer for 5 minutes").is_some());
        assert!(compiled.find_match("what did the timer are?").is_some());
    }
}
