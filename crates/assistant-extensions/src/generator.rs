//! Experimental constrained sentence generator and grammar diagnostics.
//!
//! Expands the compiled pattern ASTs, annotates tokens with their lexicon
//! group provenance, and filters combinations through the prototype grammar
//! checks in `grammar.rs`. The runtime matcher remains permissive; this module
//! is for previews, diagnostics and corpus generation.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use crate::grammar::{
    check_article_agreement_with_features, check_determiner_phrase_with_features,
    check_frame_preposition, check_frame_verb, check_subject_auxiliary, is_determiner,
    noun_features_for_word, FeatureTable,
};
use crate::{rules_ast, PatternAstNode};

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

pub fn generate_constrained_sentences(source: &str) -> Result<Vec<GeneratedSentence>, String> {
    let ast = rules_ast(source)?;
    let features = &ast.features;
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for command in &ast.commands {
        for pattern in &command.patterns {
            for tokens in expand_node(&pattern.ast) {
                if tokens.is_empty()
                    || !sentence_violations(&tokens, features, &command.name).is_empty()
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
        "id" => "timed:249".to_string(),
        "title" | "name" => "tea".to_string(),
        "body" | "text" => "buy milk".to_string(),
        "query" => "milk".to_string(),
        _ => match parser {
            "duration" => "5 minutes".to_string(),
            "clock" => "6 pm".to_string(),
            "date" => "tomorrow".to_string(),
            "time_offset" => "in 2 hours".to_string(),
            "number" => "5".to_string(),
            "digits" => "1".to_string(),
            "word" => "t1".to_string(),
            "rest" => "tea".to_string(),
            _ => "t1".to_string(),
        },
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
        if matches!(
            last.as_str(),
            "is" | "are" | "was" | "were" | "did" | "do" | "does"
        ) {
            push_violation(
                &mut violations,
                GrammarIssueKind::IncompleteSentence,
                format!("sentence cannot end with auxiliary `{last}`"),
            );
        }
    }

    // The ASR-repair form "what did ... are ..." is permitted by the parser
    // for tolerance, but must not be generated as a normal sentence.
    if words.iter().any(|w| w == "did") && words.iter().any(|w| matches!(w.as_str(), "is" | "are"))
    {
        push_violation(
            &mut violations,
            GrammarIssueKind::AsrRepairQuestion,
            "`did` question cannot combine with `is`/`are` in generated English".to_string(),
        );
    }

    // Article sound agreement (including next word even if not in features).
    for index in 0..tokens.len().saturating_sub(1) {
        if matches!(words[index].as_str(), "a" | "an") {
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
        if start > 0 && matches!(words[start - 1].as_str(), "is" | "are" | "was" | "were") {
            if let Err(message) = check_subject_auxiliary(noun_features, &words[start - 1]) {
                push_violation(
                    &mut violations,
                    GrammarIssueKind::AuxiliaryAgreement,
                    message,
                );
            }
        }
        if index + 1 < tokens.len()
            && matches!(words[index + 1].as_str(), "is" | "are" | "was" | "were")
        {
            if let Err(message) = check_subject_auxiliary(noun_features, &words[index + 1]) {
                push_violation(
                    &mut violations,
                    GrammarIssueKind::AuxiliaryAgreement,
                    message,
                );
            }
        }
    }

    // Frame/collocation constraints.
    if command == "timer_create" {
        for token in tokens {
            if token.groups.iter().any(|group| group.starts_with("prep_")) {
                if let Err(message) = check_frame_preposition("timer_create", &token.text) {
                    push_violation(&mut violations, GrammarIssueKind::FramePreposition, message);
                }
            }
            if token.groups.iter().any(|group| group == "verb_schedule") {
                if let Err(message) = check_frame_verb("timer_create", &token.text) {
                    push_violation(&mut violations, GrammarIssueKind::FrameVerb, message);
                }
            }
        }
    }
    if matches!(command, "timer_list" | "timer_get") {
        for token in tokens {
            if token.groups.iter().any(|group| group == "verb_show") {
                if let Err(message) = check_frame_verb("timer_list", &token.text) {
                    push_violation(&mut violations, GrammarIssueKind::FrameVerb, message);
                }
            }
        }
    }
    if command == "wake_up" {
        for token in tokens {
            if token.groups.iter().any(|group| group == "prep_time") {
                if let Err(message) = check_frame_preposition("wake_up", &token.text) {
                    push_violation(&mut violations, GrammarIssueKind::FramePreposition, message);
                }
            }
        }
    }
    if matches!(command, "timer_cancel" | "timer_get")
        && tokens.iter().any(|token| {
            matches!(
                token.text.to_lowercase().as_str(),
                "all" | "both" | "every" | "each" | "some" | "any" | "these" | "those"
            )
        })
    {
        push_violation(
            &mut violations,
            GrammarIssueKind::QuantifierTarget,
            "quantified timers cannot be combined with a specific timer id".to_string(),
        );
    }
    if command.starts_with("note_append") {
        for token in tokens {
            if token.groups.iter().any(|group| {
                matches!(
                    group.as_str(),
                    "append_verb" | "extend_verb" | "append_only"
                )
            }) {
                if let Err(message) = check_frame_verb("note_append", &token.text) {
                    push_violation(&mut violations, GrammarIssueKind::FrameVerb, message);
                }
            }
        }
    }
    if command.starts_with("note_remove_text") || command.starts_with("note_delete") {
        for token in tokens {
            if token.groups.iter().any(|group| group == "delete_verb") {
                if let Err(message) = check_frame_verb("note_remove", &token.text) {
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

    #[test]
    fn timer_generation_filters_ungrammatical_combinations() {
        let sentences =
            generate_constrained_sentences(include_str!("../rules/timers.commands.en.toml"))
                .unwrap();
        let lines: Vec<String> = sentences.iter().map(|s| s.text.clone()).collect();
        assert!(lines.iter().any(|line| line == "set a timer for 5 minutes"));
        assert!(lines.iter().any(|line| line == "set an alarm in 5 minutes"));
        assert!(lines.iter().any(|line| line == "show me the timers"));
        assert!(lines.iter().any(|line| line == "stop the timer"));
        assert!(!lines
            .iter()
            .any(|line| line == "set timer for 5 minutes to"));
        assert!(!lines.iter().any(|line| line.contains("set an timer")));
        assert!(!lines.iter().any(|line| line.contains("set a alarm")));
        assert!(!lines.iter().any(|line| line.contains("all timer ")));
        assert!(!lines.iter().any(|line| line.contains("what are a timer")));
        assert!(!lines.iter().any(|line| line.contains(" did ")));
        assert!(!lines.iter().any(|line| line.contains("towards tea")));
        assert!(!lines
            .iter()
            .any(|line| line.starts_with("print ") && line.contains(" timers")));
        assert!(!lines.iter().any(|line| line.contains("wake up until")));
        assert!(!lines.iter().any(|line| line.contains("set alarm on")));
        assert!(!lines.iter().any(|line| line.contains("delete every timer")));
        assert!(!lines.iter().any(|line| line.contains("launch a timer")));
    }

    #[test]
    fn grammar_report_diagnoses_without_rejecting_permissive_matcher() {
        let source = include_str!("../rules/timers.commands.en.toml");
        let report = analyze_grammar(source).unwrap();
        let generated = generate_constrained_sentences(source).unwrap();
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
        let compiled = crate::CompiledRules::from_source(source).unwrap();
        assert!(compiled.find_match("set an timer for 5 minutes").is_some());
        assert!(compiled.find_match("what did the timer are?").is_some());
    }
}
