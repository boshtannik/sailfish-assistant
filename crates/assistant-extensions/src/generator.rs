//! Experimental constrained sentence generator.
//!
//! Expands the compiled pattern ASTs, annotates tokens with their lexicon
//! group provenance, and filters combinations through the prototype grammar
//! checks in `grammar.rs`. The runtime matcher remains permissive; this module
//! is for previews, diagnostics and corpus generation.

use std::collections::BTreeSet;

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

#[derive(Debug, Clone)]
struct GenToken {
    text: String,
    groups: Vec<String>,
}

pub fn generate_constrained_sentences(source: &str) -> Result<Vec<GeneratedSentence>, String> {
    let ast = rules_ast(source)?;
    let features = &ast.features;
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for command in &ast.commands {
        for pattern in &command.patterns {
            for sequence in expand_node(&pattern.ast) {
                let tokens = sequence;
                if tokens.is_empty() {
                    continue;
                }
                if !sentence_is_valid(&tokens, features, &command.name) {
                    continue;
                }
                let text = tokens
                    .iter()
                    .map(|token| token.text.as_str())
                    .collect::<Vec<_>>()
                    .join(" ");
                let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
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

fn sentence_is_valid(tokens: &[GenToken], features: &FeatureTable, command: &str) -> bool {
    let words: Vec<String> = tokens.iter().map(|t| t.text.to_lowercase()).collect();
    // The ASR-repair form "what did ... are ..." must not be generated as a
    // normal sentence, even though the permissive matcher still accepts it.
    if words.iter().any(|w| w == "did") && words.iter().any(|w| matches!(w.as_str(), "is" | "are"))
    {
        return false;
    }

    // Article sound agreement (including next word even if not in features).
    for index in 0..tokens.len().saturating_sub(1) {
        if matches!(words[index].as_str(), "a" | "an")
            && check_article_agreement_with_features(
                &words[index],
                &tokens[index + 1].text,
                features,
            )
            .is_err()
        {
            return false;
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
        if check_determiner_phrase_with_features(
            &determiners,
            &tokens[index].text,
            noun_features,
            features,
        )
        .is_err()
        {
            return false;
        }
        if start > 0
            && matches!(words[start - 1].as_str(), "is" | "are" | "was" | "were")
            && check_subject_auxiliary(noun_features, &words[start - 1]).is_err()
        {
            return false;
        }
        if index + 1 < tokens.len()
            && matches!(words[index + 1].as_str(), "is" | "are" | "was" | "were")
            && check_subject_auxiliary(noun_features, &words[index + 1]).is_err()
        {
            return false;
        }
    }

    // Frame/collocation constraints for timer templates.
    if command == "timer_create" {
        for token in tokens {
            if token.groups.iter().any(|group| group.starts_with("prep_"))
                && check_frame_preposition("timer_title", &token.text).is_err()
            {
                return false;
            }
        }
    }
    if matches!(command, "timer_list" | "timer_get") {
        for token in tokens {
            if token.groups.iter().any(|group| group == "verb_show")
                && check_frame_verb("timer_list", &token.text).is_err()
            {
                return false;
            }
        }
    }
    if command == "wake_up" {
        for token in tokens {
            if token.groups.iter().any(|group| group == "prep_time")
                && check_frame_preposition("wake_up", &token.text).is_err()
            {
                return false;
            }
        }
    }
    true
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
    }
}
