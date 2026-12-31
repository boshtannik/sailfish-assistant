//! Compiler/parser trace and debugger support.
//!
//! This module consumes the same compiled [`CompiledRule`] / [`CompiledPattern`]
//! structures and slot parsers used by the runtime matcher. It never parses
//! template source separately, so AST/compiler changes automatically appear in
//! the `rulesc trace` / `rulesc tui` views.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;
use serde_json::Value;
use unicode_width::UnicodeWidthStr;

use crate::predicate::PredicateProvider;
use crate::rules::{
    decide_fuzzy, evaluate_fuzzy, extra_penalty_for, finalize_match, slot_match_options, tokenize,
    AmbiguityInfo, CompiledPattern, CompiledRule, FuzzyPath, FuzzyStep, FuzzyStepKind, MatchStatus,
    SlotKind, Token, TraceAst, TraceAstKind, FUZZY_AMBIGUITY_MARGIN, FUZZY_MIN_CONFIDENCE,
};

const MAX_PARSE_ATTEMPTS_PER_PATTERN: usize = 128;
const MAX_CANDIDATES: usize = 80;

#[derive(Debug, Clone, Serialize)]
pub struct TokenView {
    pub index: usize,
    pub raw: String,
    pub text: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct NodeTrace {
    pub id: usize,
    pub kind: String,
    pub label: String,
    pub start: Option<usize>,
    pub end: Option<usize>,
    pub input: Option<String>,
    pub confidence: f64,
    pub matched_weight: f64,
    pub required_weight: f64,
    pub extra_penalty: f64,
    /// matched | approximate | skipped | missing | mismatch | not_taken | partial
    pub status: String,
    pub detail: Option<String>,
    pub local_ambiguity: bool,
    pub subtree_ambiguity: bool,
    pub variants: usize,
    pub children: Vec<NodeTrace>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ExtraTokenInfo {
    pub index: usize,
    pub raw: String,
    pub penalty: f64,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct ConfidenceBreakdown {
    pub matched_literal_weight: f64,
    pub required_literal_weight: f64,
    pub extra_token_penalty: f64,
    pub denominator: f64,
    pub confidence: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct TraceProgress {
    pub consumed_tokens: usize,
    pub total_tokens: usize,
    pub remaining_tokens: Vec<String>,
    pub failed_node: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CandidateTrace {
    pub extension_id: String,
    pub language_version: u32,
    pub command: String,
    pub action: String,
    pub primary_action: String,
    pub pattern: String,
    pub pattern_score: usize,
    /// exact | approximate | partial
    pub kind: String,
    /// selected | exact | approximate | ambiguous | below_threshold | candidate | incomplete
    pub status: String,
    pub selected: bool,
    pub qualifies: bool,
    pub confidence: f64,
    pub formula: ConfidenceBreakdown,
    pub captures: BTreeMap<String, Value>,
    pub nodes: Vec<NodeTrace>,
    pub extra_tokens: Vec<ExtraTokenInfo>,
    pub parse_variants: usize,
    pub condition: Option<bool>,
    pub condition_error: Option<String>,
    pub branch: String,
    pub reply: Option<String>,
    pub progress: Option<TraceProgress>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ChartLineKind {
    Input,
    Tokens,
    Ast,
    Template,
}

#[derive(Debug, Clone, Serialize)]
pub struct ChartLine {
    pub tag: String,
    pub text: String,
    pub kind: ChartLineKind,
}

#[derive(Debug, Clone, Serialize)]
pub struct CandidateChart {
    pub width: usize,
    pub lines: Vec<ChartLine>,
    pub notes: Vec<String>,
}

/// Display width in terminal cells (wide CJK/emoji characters count as 2,
/// combining characters as 0) using the same Unicode rules as the TUI padding.
pub fn display_width(text: &str) -> usize {
    UnicodeWidthStr::width(text)
}

/// Truncate to at most `width` terminal cells, appending `…` when truncated.
pub fn truncate_display(text: &str, width: usize) -> String {
    if width == 0 {
        return String::new();
    }
    if display_width(text) <= width {
        return text.to_string();
    }
    if width == 1 {
        return "…".to_string();
    }
    let target = width - 1;
    let mut out = String::new();
    let mut used = 0;
    for ch in text.chars() {
        let ch_width = ch.to_string().width();
        if used + ch_width > target {
            break;
        }
        out.push(ch);
        used += ch_width;
    }
    out.push('…');
    out
}

/// Slice a string by terminal display columns, preserving alignment for wide
/// characters. Partial wide characters at either boundary become spaces.
pub fn slice_display(text: &str, start_col: usize, width: usize) -> String {
    if width == 0 {
        return String::new();
    }
    let end_col = start_col.saturating_add(width);
    let mut out = String::new();
    let mut col = 0usize;
    for ch in text.chars() {
        let ch_width = ch.to_string().width();
        if ch_width == 0 {
            continue;
        }
        let ch_end = col + ch_width;
        if ch_end <= start_col {
            col = ch_end;
            continue;
        }
        if col >= end_col {
            break;
        }
        let visible_start = col.max(start_col);
        let visible_end = ch_end.min(end_col);
        if visible_start == col && visible_end == ch_end {
            out.push(ch);
        } else if visible_end > visible_start {
            out.push_str(&" ".repeat(visible_end - visible_start));
        }
        col = ch_end;
    }
    out
}

#[derive(Debug, Clone, Serialize)]
pub struct DebugReport {
    pub input: String,
    pub tokens: Vec<TokenView>,
    pub outcome: MatchStatus,
    pub ambiguity: Option<AmbiguityInfo>,
    pub selected: Option<CandidateTrace>,
    pub exact_candidates: Vec<CandidateTrace>,
    pub fuzzy_candidates: Vec<CandidateTrace>,
    pub incomplete_candidates: Vec<CandidateTrace>,
    pub not_taken: Vec<String>,
    pub notes: Vec<String>,
}

impl DebugReport {
    pub fn candidates(&self) -> impl Iterator<Item = &CandidateTrace> {
        self.exact_candidates
            .iter()
            .chain(self.incomplete_candidates.iter())
            .chain(self.fuzzy_candidates.iter())
    }
}

/// Trace `input` against compiled rules using the default host predicate provider.
pub fn trace_input(rules: &[CompiledRule], input: &str) -> DebugReport {
    trace_input_with_provider(
        rules,
        input,
        &crate::predicate::HostPredicateProvider::default(),
    )
}

/// Trace `input` against compiled rules with a custom predicate provider.
pub fn trace_input_with_provider(
    rules: &[CompiledRule],
    input: &str,
    provider: &dyn PredicateProvider,
) -> DebugReport {
    let tokens = tokenize(input);
    let token_views: Vec<TokenView> = tokens
        .iter()
        .enumerate()
        .map(|(index, token)| TokenView {
            index,
            raw: token.raw.clone(),
            text: token.text.clone(),
        })
        .collect();

    let mut exact_candidates = Vec::new();
    let mut exact_attempts_by_pattern: Vec<(usize, usize, Vec<ExactBranch>)> = Vec::new();
    let mut incomplete_raw: Vec<(CandidateTrace, usize)> = Vec::new();
    let mut not_taken = Vec::new();

    for (rule_index, rule) in rules.iter().enumerate() {
        for (pattern_index, pattern) in rule.patterns.iter().enumerate() {
            let attempts = trace_exact_pattern(pattern, &tokens);
            let full: Vec<ExactBranch> = attempts
                .iter()
                .filter(|branch| branch.end == tokens.len())
                .cloned()
                .collect();
            if !full.is_empty() {
                exact_attempts_by_pattern.push((rule_index, pattern_index, full));
            } else {
                let probe = probe_partial_pattern(pattern, &tokens);
                if probe.consumed > 0 || probe.failed_node.is_some() {
                    let mut nodes = probe.nodes;
                    mark_single_attempt_nodes(&mut nodes);
                    let progress = TraceProgress {
                        consumed_tokens: probe.consumed,
                        total_tokens: tokens.len(),
                        remaining_tokens: tokens
                            .get(probe.consumed..)
                            .unwrap_or(&[])
                            .iter()
                            .map(|token| token.raw.clone())
                            .collect(),
                        failed_node: probe.failed_node.clone(),
                    };
                    let rule_match = finalize_match(
                        rule,
                        probe.captures.clone(),
                        pattern.source.clone(),
                        pattern.score,
                        0.0,
                        false,
                        provider,
                    );
                    incomplete_raw.push((
                        CandidateTrace {
                            extension_id: rule.extension_id.clone(),
                            language_version: rule.language_version,
                            command: rule.command.clone(),
                            action: rule_match.action.clone(),
                            primary_action: rule.action.clone(),
                            pattern: pattern.source.clone(),
                            pattern_score: pattern.score,
                            kind: "partial".to_string(),
                            status: "incomplete".to_string(),
                            selected: false,
                            qualifies: false,
                            confidence: 0.0,
                            formula: ConfidenceBreakdown::default(),
                            captures: probe.captures,
                            nodes,
                            extra_tokens: Vec::new(),
                            parse_variants: 1,
                            condition: rule_match.condition,
                            condition_error: rule_match.condition_error,
                            branch: rule_match.branch,
                            reply: rule_match.reply,
                            progress: Some(progress),
                        },
                        probe.consumed,
                    ));
                } else {
                    not_taken.push(format!(
                        "{}/{}:{}",
                        rule.extension_id, rule.command, pattern.source
                    ));
                }
            }
        }
    }

    // Build exact candidates per pattern and mark AST-level ambiguity within
    // each pattern across its multiple exact parse attempts.
    for (rule_index, pattern_index, mut attempts) in exact_attempts_by_pattern {
        let rule = &rules[rule_index];
        let pattern = &rule.patterns[pattern_index];
        mark_exact_ambiguity(&mut attempts);
        let parse_variants = attempts.len();
        for branch in attempts {
            let nodes = branch.nodes;
            let rule_match = finalize_match(
                rule,
                branch.captures.clone(),
                pattern.source.clone(),
                pattern.score,
                1.0,
                false,
                provider,
            );
            let required_weight = exact_required_weight(&nodes);
            exact_candidates.push(CandidateTrace {
                extension_id: rule.extension_id.clone(),
                language_version: rule.language_version,
                command: rule.command.clone(),
                action: rule_match.action.clone(),
                primary_action: rule.action.clone(),
                pattern: pattern.source.clone(),
                pattern_score: pattern.score,
                kind: "exact".to_string(),
                status: if parse_variants > 1 {
                    "ambiguous".to_string()
                } else {
                    "exact".to_string()
                },
                selected: false,
                qualifies: true,
                confidence: 1.0,
                formula: ConfidenceBreakdown {
                    matched_literal_weight: required_weight,
                    required_literal_weight: required_weight,
                    extra_token_penalty: 0.0,
                    denominator: required_weight,
                    confidence: 1.0,
                },
                captures: branch.captures,
                nodes,
                extra_tokens: Vec::new(),
                parse_variants,
                condition: rule_match.condition,
                condition_error: rule_match.condition_error,
                branch: rule_match.branch,
                reply: rule_match.reply,
                progress: None,
            });
        }
    }

    // Runtime exact selection: highest pattern specificity score, first in
    // rule/pattern/attempt order on ties.
    let mut selected_exact_index: Option<usize> = None;
    for (index, candidate) in exact_candidates.iter().enumerate() {
        if selected_exact_index
            .map(|best| candidate.pattern_score > exact_candidates[best].pattern_score)
            .unwrap_or(true)
        {
            selected_exact_index = Some(index);
        }
    }
    if let Some(index) = selected_exact_index {
        for (i, candidate) in exact_candidates.iter_mut().enumerate() {
            if i == index {
                candidate.selected = true;
                candidate.status = "selected".to_string();
            } else if candidate.status != "ambiguous" {
                candidate.status = "exact".to_string();
            }
        }
    }

    let mut notes = Vec::new();
    if exact_candidates.len() > 1 {
        let distinct: BTreeSet<(String, String, String)> = exact_candidates
            .iter()
            .map(|c| {
                (
                    c.command.clone(),
                    c.primary_action.clone(),
                    format!("{:?}", c.captures),
                )
            })
            .collect();
        if distinct.len() > 1 {
            notes.push(format!(
                "{} exact parse variants survived; runtime selects the highest-specificity pattern (score {:?})",
                exact_candidates.len(),
                exact_candidates
                    .iter()
                    .find(|c| c.selected)
                    .map(|c| c.pattern_score)
            ));
        }
    }

    // Fuzzy candidates (including below-threshold ones) from the same evaluator
    // used by the runtime. If an exact parse exists, runtime never runs the
    // fuzzy pass; keep the trace focused on the exact stage too.
    let (evaluations, selected_fuzzy_index, fuzzy_status, ambiguity) =
        if exact_candidates.is_empty() {
            let evaluations = evaluate_fuzzy(rules, &tokens);
            let (selected, status, ambiguity) = if evaluations.is_empty() {
                (None, MatchStatus::NoMatch, None)
            } else {
                decide_fuzzy(rules, &evaluations)
            };
            (evaluations, selected, status, ambiguity)
        } else {
            (Vec::new(), None, MatchStatus::Exact, None)
        };
    let mut fuzzy_candidates = Vec::new();
    for (index, eval) in evaluations.iter().enumerate() {
        if fuzzy_candidates.len() >= MAX_CANDIDATES {
            break;
        }
        let rule = &rules[eval.rule_index];
        let pattern = rule
            .patterns
            .iter()
            .find(|pattern| pattern.source == eval.pattern_source)
            .or_else(|| rule.patterns.first());
        let Some(pattern) = pattern else {
            continue;
        };
        let nodes = render_fuzzy_nodes(pattern, &eval.path.steps, &tokens);
        let extra_tokens = fuzzy_extra_tokens(&eval.path.steps, &tokens);
        let rule_match = finalize_match(
            rule,
            eval.path.captures.clone(),
            eval.pattern_source.clone(),
            eval.pattern_score,
            eval.confidence,
            true,
            provider,
        );
        let selected = selected_fuzzy_index == Some(index);
        let qualifies = eval.confidence >= FUZZY_MIN_CONFIDENCE;
        let status = if selected {
            "selected".to_string()
        } else if matches!(fuzzy_status, MatchStatus::Ambiguous { .. }) && qualifies {
            "ambiguous".to_string()
        } else if qualifies {
            "candidate".to_string()
        } else {
            "below_threshold".to_string()
        };
        fuzzy_candidates.push(CandidateTrace {
            extension_id: rule.extension_id.clone(),
            language_version: rule.language_version,
            command: rule.command.clone(),
            action: rule_match.action.clone(),
            primary_action: rule.action.clone(),
            pattern: pattern.source.clone(),
            pattern_score: eval.pattern_score,
            kind: "approximate".to_string(),
            status,
            selected,
            qualifies,
            confidence: eval.confidence,
            formula: ConfidenceBreakdown {
                matched_literal_weight: eval.path.matched,
                required_literal_weight: eval.path.required,
                extra_token_penalty: eval.path.extra_penalty,
                denominator: eval.path.required + eval.path.extra_penalty,
                confidence: eval.confidence,
            },
            captures: eval.path.captures.clone(),
            nodes,
            extra_tokens,
            parse_variants: 1,
            condition: rule_match.condition,
            condition_error: rule_match.condition_error,
            branch: rule_match.branch,
            reply: rule_match.reply,
            progress: None,
        });
    }

    let selected = if !exact_candidates.is_empty() {
        exact_candidates.iter().find(|c| c.selected).cloned()
    } else {
        fuzzy_candidates.iter().find(|c| c.selected).cloned()
    };
    let outcome = if !exact_candidates.is_empty() {
        MatchStatus::Exact
    } else {
        fuzzy_status
    };

    incomplete_raw.sort_by(|a, b| {
        b.1.cmp(&a.1)
            .then_with(|| b.0.pattern_score.cmp(&a.0.pattern_score))
    });
    let incomplete_candidates = if exact_candidates.is_empty() && selected.is_none() {
        incomplete_raw
            .into_iter()
            .take(16)
            .map(|(candidate, _)| candidate)
            .collect()
    } else {
        Vec::new()
    };

    if exact_candidates.len() > MAX_CANDIDATES {
        exact_candidates.truncate(MAX_CANDIDATES);
    }

    DebugReport {
        input: input.to_string(),
        tokens: token_views,
        outcome,
        ambiguity,
        selected,
        exact_candidates,
        fuzzy_candidates,
        incomplete_candidates,
        not_taken: not_taken.into_iter().take(16).collect(),
        notes,
    }
}

// ---------------------------------------------------------------------------
// Exact trace parsing over the compiled AST
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct ExactBranch {
    end: usize,
    captures: BTreeMap<String, Value>,
    nodes: Vec<NodeTrace>,
}

#[derive(Debug, Clone)]
struct PartialProbe {
    consumed: usize,
    captures: BTreeMap<String, Value>,
    nodes: Vec<NodeTrace>,
    failed_node: Option<String>,
}

fn trace_exact_pattern(pattern: &CompiledPattern, tokens: &[Token]) -> Vec<ExactBranch> {
    let mut budget = MAX_PARSE_ATTEMPTS_PER_PATTERN;
    parse_exact_seq(
        &pattern.trace_ast,
        &pattern.trace_ast.root,
        tokens,
        0,
        &BTreeMap::new(),
        &mut budget,
    )
}

fn parse_exact_seq(
    ast: &TraceAst,
    seq: &[usize],
    tokens: &[Token],
    pos: usize,
    captures: &BTreeMap<String, Value>,
    budget: &mut usize,
) -> Vec<ExactBranch> {
    if *budget == 0 {
        return Vec::new();
    }
    let Some((&node_id, rest_seq)) = seq.split_first() else {
        return vec![ExactBranch {
            end: pos,
            captures: captures.clone(),
            nodes: Vec::new(),
        }];
    };
    let mut results = Vec::new();
    for choice in exact_node_choices(ast, node_id, tokens, pos, captures, budget) {
        if *budget == 0 {
            break;
        }
        for mut tail in parse_exact_seq(ast, rest_seq, tokens, choice.end, &choice.captures, budget)
        {
            let mut nodes = vec![choice.node.clone()];
            nodes.append(&mut tail.nodes);
            tail.nodes = nodes;
            results.push(tail);
            if results.len() >= MAX_PARSE_ATTEMPTS_PER_PATTERN {
                return results;
            }
        }
    }
    results
}

struct NodeChoice {
    end: usize,
    captures: BTreeMap<String, Value>,
    node: NodeTrace,
}

fn exact_node_choices(
    ast: &TraceAst,
    node_id: usize,
    tokens: &[Token],
    pos: usize,
    captures: &BTreeMap<String, Value>,
    budget: &mut usize,
) -> Vec<NodeChoice> {
    let Some(node) = ast.nodes.get(node_id) else {
        return Vec::new();
    };
    match &node.kind {
        TraceAstKind::Literal { word } => {
            if let Some(token) = tokens.get(pos) {
                if token.text == *word {
                    return vec![NodeChoice {
                        end: pos + 1,
                        captures: captures.clone(),
                        node: literal_node(
                            node_id,
                            word,
                            Some(pos),
                            Some(pos + 1),
                            tokens,
                            1.0,
                            "matched",
                            None,
                        ),
                    }];
                }
            }
            Vec::new()
        }
        TraceAstKind::Slot { name, kind } => {
            let mut out = Vec::new();
            for (end, capture) in slot_match_options(*kind, tokens, pos) {
                let mut next_caps = captures.clone();
                next_caps.insert(name.clone(), capture.clone());
                out.push(NodeChoice {
                    end,
                    captures: next_caps,
                    node: slot_node(
                        node_id,
                        name,
                        *kind,
                        Some(pos),
                        Some(end),
                        tokens,
                        1.0,
                        "matched",
                        Some(format!("capture = {}", compact_json(&capture))),
                    ),
                });
            }
            out
        }
        TraceAstKind::Alt { group, branches } => {
            let mut out = Vec::new();
            let previews: Vec<String> = branches.iter().map(|b| ast_seq_preview(ast, b)).collect();
            for (branch_index, branch) in branches.iter().enumerate() {
                if *budget == 0 {
                    break;
                }
                let parsed = parse_exact_seq(ast, branch, tokens, pos, captures, budget);
                for branch_result in parsed {
                    out.push(NodeChoice {
                        end: branch_result.end,
                        captures: branch_result.captures,
                        node: NodeTrace {
                            id: node_id,
                            kind: if group.is_some() {
                                "group".to_string()
                            } else {
                                "alternative".to_string()
                            },
                            label: if let Some(group) = group {
                                format!("@{group}")
                            } else {
                                format!("({})", previews.join(" | "))
                            },
                            start: Some(pos),
                            end: Some(branch_result.end),
                            input: Some(tokens_text(tokens, pos, branch_result.end)),
                            confidence: 1.0,
                            matched_weight: subtree_weight(&branch_result.nodes, true),
                            required_weight: subtree_weight(&branch_result.nodes, false),
                            extra_penalty: 0.0,
                            status: "matched".to_string(),
                            detail: Some(format!(
                                "branch {}/{}: {}",
                                branch_index + 1,
                                branches.len(),
                                previews.get(branch_index).map(String::as_str).unwrap_or("")
                            )),
                            local_ambiguity: false,
                            subtree_ambiguity: false,
                            variants: 1,
                            children: branch_result.nodes,
                        },
                    });
                }
            }
            out
        }
        TraceAstKind::Optional { children } => {
            let mut out = Vec::new();
            let preview = ast_seq_preview(ast, children);
            if *budget > 0 {
                let taken = parse_exact_seq(ast, children, tokens, pos, captures, budget);
                for branch_result in taken {
                    out.push(NodeChoice {
                        end: branch_result.end,
                        captures: branch_result.captures,
                        node: NodeTrace {
                            id: node_id,
                            kind: "optional".to_string(),
                            label: format!("[{preview}]"),
                            start: Some(pos),
                            end: Some(branch_result.end),
                            input: Some(tokens_text(tokens, pos, branch_result.end)),
                            confidence: 1.0,
                            matched_weight: subtree_weight(&branch_result.nodes, true),
                            required_weight: subtree_weight(&branch_result.nodes, false),
                            extra_penalty: 0.0,
                            status: "matched".to_string(),
                            detail: Some("included".to_string()),
                            local_ambiguity: false,
                            subtree_ambiguity: false,
                            variants: 1,
                            children: branch_result.nodes,
                        },
                    });
                }
            }
            out.push(NodeChoice {
                end: pos,
                captures: captures.clone(),
                node: NodeTrace {
                    id: node_id,
                    kind: "optional".to_string(),
                    label: format!("[{preview}]"),
                    start: Some(pos),
                    end: Some(pos),
                    input: None,
                    confidence: 1.0,
                    matched_weight: 0.0,
                    required_weight: 0.0,
                    extra_penalty: 0.0,
                    status: "skipped".to_string(),
                    detail: Some("skipped".to_string()),
                    local_ambiguity: false,
                    subtree_ambiguity: false,
                    variants: 1,
                    children: children
                        .iter()
                        .map(|child| not_taken_node_from_ast(ast, *child, 1.0))
                        .collect(),
                },
            });
            out
        }
    }
}

fn mark_single_attempt_nodes(nodes: &mut [NodeTrace]) {
    for node in nodes {
        node.local_ambiguity = false;
        node.subtree_ambiguity = false;
        node.variants = 1;
        mark_single_attempt_nodes(&mut node.children);
    }
}

fn mark_exact_ambiguity(attempts: &mut [ExactBranch]) {
    if attempts.len() <= 1 {
        return;
    }
    let mut signatures: BTreeMap<usize, Vec<String>> = BTreeMap::new();
    for attempt in attempts.iter() {
        collect_signatures(&attempt.nodes, &mut signatures);
    }
    let ambiguous_ids: BTreeMap<usize, usize> = signatures
        .into_iter()
        .filter_map(|(id, sigs)| {
            let distinct: BTreeSet<String> = sigs.into_iter().collect();
            (distinct.len() > 1).then_some((id, distinct.len()))
        })
        .collect();
    for attempt in attempts.iter_mut() {
        annotate_ambiguity(&mut attempt.nodes, &ambiguous_ids);
    }
}

fn collect_signatures(nodes: &[NodeTrace], out: &mut BTreeMap<usize, Vec<String>>) {
    for node in nodes {
        let child_sig = node
            .children
            .iter()
            .map(node_signature)
            .collect::<Vec<_>>()
            .join(",");
        out.entry(node.id).or_default().push(format!(
            "{}:{}:{:?}:{:?}:{}:{}",
            node.kind, node.label, node.start, node.end, node.status, child_sig
        ));
        collect_signatures(&node.children, out);
    }
}

fn node_signature(node: &NodeTrace) -> String {
    let children = node
        .children
        .iter()
        .map(node_signature)
        .collect::<Vec<_>>()
        .join(",");
    format!(
        "{}:{}:{:?}:{:?}:{}:{}",
        node.kind, node.label, node.start, node.end, node.status, children
    )
}

fn annotate_ambiguity(nodes: &mut [NodeTrace], ambiguous_ids: &BTreeMap<usize, usize>) -> bool {
    let mut subtree = false;
    for node in nodes {
        let child_sub = annotate_ambiguity(&mut node.children, ambiguous_ids);
        if let Some(&variants) = ambiguous_ids.get(&node.id) {
            node.local_ambiguity = true;
            node.subtree_ambiguity = true;
            node.variants = variants;
            node.detail = Some(match &node.detail {
                Some(detail) => format!("{detail}; {variants} variants diverge at this node"),
                None => format!("{variants} variants diverge at this node"),
            });
        } else if child_sub {
            node.subtree_ambiguity = true;
            node.variants = node
                .children
                .iter()
                .map(|child| child.variants)
                .max()
                .unwrap_or(1);
        }
        if node.local_ambiguity || node.subtree_ambiguity {
            subtree = true;
        }
    }
    subtree
}

#[allow(clippy::too_many_arguments)]
fn literal_node(
    id: usize,
    word: &str,
    start: Option<usize>,
    end: Option<usize>,
    tokens: &[Token],
    confidence: f64,
    status: &str,
    detail: Option<String>,
) -> NodeTrace {
    NodeTrace {
        id,
        kind: "literal".to_string(),
        label: word.to_string(),
        start,
        end,
        input: start
            .zip(end)
            .map(|(start, end)| tokens_text(tokens, start, end)),
        confidence,
        matched_weight: confidence,
        required_weight: 1.0,
        extra_penalty: 0.0,
        status: status.to_string(),
        detail,
        local_ambiguity: false,
        subtree_ambiguity: false,
        variants: 1,
        children: Vec::new(),
    }
}

#[allow(clippy::too_many_arguments)]
fn slot_node(
    id: usize,
    name: &str,
    kind: SlotKind,
    start: Option<usize>,
    end: Option<usize>,
    tokens: &[Token],
    confidence: f64,
    status: &str,
    detail: Option<String>,
) -> NodeTrace {
    NodeTrace {
        id,
        kind: "slot".to_string(),
        label: format!("{{{name}:{}}}", slot_kind_name(kind)),
        start,
        end,
        input: start
            .zip(end)
            .map(|(start, end)| tokens_text(tokens, start, end)),
        confidence,
        matched_weight: 0.0,
        required_weight: 0.0,
        extra_penalty: 0.0,
        status: status.to_string(),
        detail,
        local_ambiguity: false,
        subtree_ambiguity: false,
        variants: 1,
        children: Vec::new(),
    }
}

fn not_taken_node_from_ast(ast: &TraceAst, id: usize, confidence: f64) -> NodeTrace {
    let Some(node) = ast.nodes.get(id) else {
        return NodeTrace {
            id,
            kind: "unknown".to_string(),
            label: "?".to_string(),
            start: None,
            end: None,
            input: None,
            confidence,
            matched_weight: 0.0,
            required_weight: 0.0,
            extra_penalty: 0.0,
            status: "not_taken".to_string(),
            detail: None,
            local_ambiguity: false,
            subtree_ambiguity: false,
            variants: 1,
            children: Vec::new(),
        };
    };
    let (kind, label, children) = match &node.kind {
        TraceAstKind::Literal { word } => ("literal".to_string(), word.clone(), Vec::new()),
        TraceAstKind::Slot { name, kind } => (
            "slot".to_string(),
            format!("{{{name}:{}}}", slot_kind_name(*kind)),
            Vec::new(),
        ),
        TraceAstKind::Alt { group, branches } => (
            if group.is_some() {
                "group".to_string()
            } else {
                "alternative".to_string()
            },
            if let Some(group) = group {
                format!("@{group}")
            } else {
                format!(
                    "({})",
                    branches
                        .iter()
                        .map(|b| ast_seq_preview(ast, b))
                        .collect::<Vec<_>>()
                        .join(" | ")
                )
            },
            Vec::new(),
        ),
        TraceAstKind::Optional { children } => (
            "optional".to_string(),
            format!("[{}]", ast_seq_preview(ast, children)),
            Vec::new(),
        ),
    };
    NodeTrace {
        id,
        kind,
        label,
        start: None,
        end: None,
        input: None,
        confidence,
        matched_weight: 0.0,
        required_weight: 0.0,
        extra_penalty: 0.0,
        status: "not_taken".to_string(),
        detail: Some("not on selected branch".to_string()),
        local_ambiguity: false,
        subtree_ambiguity: false,
        variants: 1,
        children,
    }
}

fn exact_required_weight(nodes: &[NodeTrace]) -> f64 {
    subtree_weight(nodes, false)
}

fn subtree_weight(nodes: &[NodeTrace], matched: bool) -> f64 {
    nodes
        .iter()
        .map(|node| match node.kind.as_str() {
            "literal" => {
                if matched {
                    node.matched_weight
                } else {
                    node.required_weight
                }
            }
            "slot" => 0.0,
            _ => subtree_weight(&node.children, matched),
        })
        .sum()
}

// ---------------------------------------------------------------------------
// Partial / incomplete sentence probing
// ---------------------------------------------------------------------------

fn probe_partial_pattern(pattern: &CompiledPattern, tokens: &[Token]) -> PartialProbe {
    let mut budget = MAX_PARSE_ATTEMPTS_PER_PATTERN;
    let mut probe = probe_seq(
        &pattern.trace_ast,
        &pattern.trace_ast.root,
        tokens,
        0,
        &BTreeMap::new(),
        &mut budget,
    );
    if probe.failed_node.is_none() && probe.consumed < tokens.len() {
        probe.failed_node = Some(format!(
            "pattern ended, trailing tokens: {}",
            tokens[probe.consumed..]
                .iter()
                .map(|token| token.raw.as_str())
                .collect::<Vec<_>>()
                .join(" ")
        ));
    }
    probe
}

/// Mirror of the exact parser that keeps the furthest successful path and the
/// node at which parsing stopped. A returned probe with `failed_node == None`
/// means the sequence consumed its part successfully; the caller continues
/// with the following sequence/AST continuation.
fn probe_seq(
    ast: &TraceAst,
    seq: &[usize],
    tokens: &[Token],
    pos: usize,
    captures: &BTreeMap<String, Value>,
    budget: &mut usize,
) -> PartialProbe {
    let Some((&node_id, rest_seq)) = seq.split_first() else {
        return PartialProbe {
            consumed: pos,
            captures: captures.clone(),
            nodes: Vec::new(),
            failed_node: None,
        };
    };
    let Some(node) = ast.nodes.get(node_id) else {
        return PartialProbe {
            consumed: pos,
            captures: captures.clone(),
            nodes: Vec::new(),
            failed_node: Some(format!("unknown AST node {node_id}")),
        };
    };
    match &node.kind {
        TraceAstKind::Literal { word } => {
            if let Some(token) = tokens.get(pos) {
                if token.text == *word {
                    let child = literal_node(
                        node_id,
                        word,
                        Some(pos),
                        Some(pos + 1),
                        tokens,
                        1.0,
                        "matched",
                        None,
                    );
                    let mut tail = probe_seq(ast, rest_seq, tokens, pos + 1, captures, budget);
                    let mut nodes = vec![child];
                    nodes.append(&mut tail.nodes);
                    tail.nodes = nodes;
                    return tail;
                }
            }
            let (status, detail) = match tokens.get(pos) {
                Some(token) => (
                    "mismatch".to_string(),
                    format!("expected literal `{word}`, got `{}`", token.raw),
                ),
                None => (
                    "missing".to_string(),
                    format!("expected literal `{word}`, input ended"),
                ),
            };
            let node_trace = literal_node(
                node_id,
                word,
                Some(pos),
                Some(pos),
                tokens,
                0.0,
                &status,
                Some(detail.clone()),
            );
            PartialProbe {
                consumed: pos,
                captures: captures.clone(),
                nodes: vec![node_trace],
                failed_node: Some(detail),
            }
        }
        TraceAstKind::Slot { name, kind } => {
            let options = slot_match_options(*kind, tokens, pos);
            if options.is_empty() {
                let detail = match tokens.get(pos) {
                    Some(token) => format!(
                        "slot {{{name}:{}}} could not parse starting at `{}` (token {pos})",
                        slot_kind_name(*kind),
                        token.raw
                    ),
                    None => format!(
                        "slot {{{name}:{}}} requires more input (input ended at token {pos})",
                        slot_kind_name(*kind)
                    ),
                };
                let node_trace = slot_node(
                    node_id,
                    name,
                    *kind,
                    Some(pos),
                    Some(pos),
                    tokens,
                    0.0,
                    "missing",
                    Some(detail.clone()),
                );
                return PartialProbe {
                    consumed: pos,
                    captures: captures.clone(),
                    nodes: vec![node_trace],
                    failed_node: Some(detail),
                };
            }
            let mut best: Option<PartialProbe> = None;
            for (end, capture) in options {
                if *budget == 0 {
                    break;
                }
                *budget -= 1;
                let mut next_caps = captures.clone();
                next_caps.insert(name.clone(), capture.clone());
                let mut probe = probe_seq(ast, rest_seq, tokens, end, &next_caps, budget);
                let child = slot_node(
                    node_id,
                    name,
                    *kind,
                    Some(pos),
                    Some(end),
                    tokens,
                    1.0,
                    "matched",
                    Some(format!("capture = {}", compact_json(&capture))),
                );
                let mut nodes = vec![child];
                nodes.append(&mut probe.nodes);
                probe.nodes = nodes;
                if best
                    .as_ref()
                    .map(|old| probe_better(&probe, old))
                    .unwrap_or(true)
                {
                    best = Some(probe);
                }
            }
            best.unwrap_or(PartialProbe {
                consumed: pos,
                captures: captures.clone(),
                nodes: Vec::new(),
                failed_node: Some(format!("slot {{{name}}} had no parse path")),
            })
        }
        TraceAstKind::Alt { group, branches } => {
            let previews: Vec<String> = branches.iter().map(|b| ast_seq_preview(ast, b)).collect();
            let mut best: Option<PartialProbe> = None;
            for (branch_index, branch) in branches.iter().enumerate() {
                if *budget == 0 {
                    break;
                }
                let branch_probe = probe_seq(ast, branch, tokens, pos, captures, budget);
                let node_trace = NodeTrace {
                    id: node_id,
                    kind: if group.is_some() {
                        "group".to_string()
                    } else {
                        "alternative".to_string()
                    },
                    label: if let Some(group) = group {
                        format!("@{group}")
                    } else {
                        format!("({})", previews.join(" | "))
                    },
                    start: Some(pos),
                    end: Some(branch_probe.consumed),
                    input: (branch_probe.consumed > pos)
                        .then(|| tokens_text(tokens, pos, branch_probe.consumed)),
                    confidence: if branch_probe.failed_node.is_none() {
                        1.0
                    } else {
                        0.0
                    },
                    matched_weight: subtree_weight(&branch_probe.nodes, true),
                    required_weight: subtree_weight(&branch_probe.nodes, false),
                    extra_penalty: 0.0,
                    status: if branch_probe.failed_node.is_none() {
                        "matched"
                    } else {
                        "partial"
                    }
                    .to_string(),
                    detail: Some(format!(
                        "branch {}/{}: {}",
                        branch_index + 1,
                        branches.len(),
                        previews.get(branch_index).map(String::as_str).unwrap_or("")
                    )),
                    local_ambiguity: false,
                    subtree_ambiguity: false,
                    variants: 1,
                    children: branch_probe.nodes.clone(),
                };
                let mut probe = if branch_probe.failed_node.is_none() {
                    let tail = probe_seq(
                        ast,
                        rest_seq,
                        tokens,
                        branch_probe.consumed,
                        &branch_probe.captures,
                        budget,
                    );
                    let mut nodes = vec![node_trace];
                    let mut tail_nodes = tail.nodes;
                    nodes.append(&mut tail_nodes);
                    PartialProbe {
                        consumed: tail.consumed,
                        captures: tail.captures,
                        nodes,
                        failed_node: tail.failed_node,
                    }
                } else {
                    PartialProbe {
                        consumed: branch_probe.consumed,
                        captures: branch_probe.captures.clone(),
                        nodes: vec![node_trace],
                        failed_node: branch_probe.failed_node.clone(),
                    }
                };
                if best
                    .as_ref()
                    .map(|old| probe_better(&probe, old))
                    .unwrap_or(true)
                {
                    let _ = &mut probe;
                    best = Some(probe);
                }
            }
            best.unwrap_or(PartialProbe {
                consumed: pos,
                captures: captures.clone(),
                nodes: Vec::new(),
                failed_node: Some(format!("no alternative matched at token {pos}")),
            })
        }
        TraceAstKind::Optional { children } => {
            let preview = ast_seq_preview(ast, children);
            let mut best: Option<PartialProbe> = None;
            // Try taking the optional block first.
            let inner_probe = probe_seq(ast, children, tokens, pos, captures, budget);
            if inner_probe.failed_node.is_none() {
                let optional_node = NodeTrace {
                    id: node_id,
                    kind: "optional".to_string(),
                    label: format!("[{preview}]"),
                    start: Some(pos),
                    end: Some(inner_probe.consumed),
                    input: (inner_probe.consumed > pos)
                        .then(|| tokens_text(tokens, pos, inner_probe.consumed)),
                    confidence: 1.0,
                    matched_weight: subtree_weight(&inner_probe.nodes, true),
                    required_weight: subtree_weight(&inner_probe.nodes, false),
                    extra_penalty: 0.0,
                    status: "matched".to_string(),
                    detail: Some("included".to_string()),
                    local_ambiguity: false,
                    subtree_ambiguity: false,
                    variants: 1,
                    children: inner_probe.nodes.clone(),
                };
                let tail = probe_seq(
                    ast,
                    rest_seq,
                    tokens,
                    inner_probe.consumed,
                    &inner_probe.captures,
                    budget,
                );
                let mut nodes = vec![optional_node];
                let mut tail_nodes = tail.nodes;
                nodes.append(&mut tail_nodes);
                best = Some(PartialProbe {
                    consumed: tail.consumed,
                    captures: tail.captures,
                    nodes,
                    failed_node: tail.failed_node,
                });
            }
            // Also try skipping the optional block.
            let skipped = probe_seq(ast, rest_seq, tokens, pos, captures, budget);
            let skipped_node = NodeTrace {
                id: node_id,
                kind: "optional".to_string(),
                label: format!("[{preview}]"),
                start: Some(pos),
                end: Some(pos),
                input: None,
                confidence: 1.0,
                matched_weight: 0.0,
                required_weight: 0.0,
                extra_penalty: 0.0,
                status: "skipped".to_string(),
                detail: Some("skipped".to_string()),
                local_ambiguity: false,
                subtree_ambiguity: false,
                variants: 1,
                children: children
                    .iter()
                    .map(|child| not_taken_node_from_ast(ast, *child, 1.0))
                    .collect(),
            };
            let mut skipped_nodes = vec![skipped_node];
            skipped_nodes.append(&mut skipped.clone().nodes);
            let skipped_probe = PartialProbe {
                consumed: skipped.consumed,
                captures: skipped.captures,
                nodes: skipped_nodes,
                failed_node: skipped.failed_node,
            };
            best = match best {
                Some(current) if probe_better(&current, &skipped_probe) => Some(current),
                _ => Some(skipped_probe),
            };
            best.unwrap()
        }
    }
}

fn probe_better(candidate: &PartialProbe, current: &PartialProbe) -> bool {
    if candidate.consumed != current.consumed {
        return candidate.consumed > current.consumed;
    }
    match (
        candidate.failed_node.is_none(),
        current.failed_node.is_none(),
    ) {
        (true, false) => true,
        (false, true) => false,
        _ => candidate.nodes.len() > current.nodes.len(),
    }
}

// ---------------------------------------------------------------------------
// Fuzzy trace rendering
// ---------------------------------------------------------------------------

#[derive(Default)]
struct FuzzyStepIndex {
    forks: BTreeMap<usize, usize>,
    literals: BTreeMap<usize, (usize, Option<usize>, f64)>,
    slots: BTreeMap<usize, (usize, usize, Value)>,
    extra_tokens: Vec<usize>,
}

fn index_fuzzy_steps(path: &FuzzyPath) -> FuzzyStepIndex {
    let mut index = FuzzyStepIndex::default();
    for step in &path.steps {
        match &step.kind {
            FuzzyStepKind::Extra { token } => index.extra_tokens.push(*token),
            FuzzyStepKind::Fork { origin, choice } => {
                index.forks.insert(*origin, *choice);
            }
            FuzzyStepKind::Literal {
                origin,
                position,
                token,
                similarity,
            } => {
                index
                    .literals
                    .insert(*origin, (*position, *token, *similarity));
            }
            FuzzyStepKind::Slot {
                origin,
                start,
                end,
                capture,
                ..
            } => {
                index.slots.insert(*origin, (*start, *end, capture.clone()));
            }
        }
    }
    index
}

fn render_fuzzy_nodes(
    pattern: &CompiledPattern,
    steps: &[FuzzyStep],
    tokens: &[Token],
) -> Vec<NodeTrace> {
    let path = FuzzyPath {
        matched: 0.0,
        required: 0.0,
        extra_penalty: 0.0,
        captures: BTreeMap::new(),
        steps: steps.to_vec(),
    };
    let index = index_fuzzy_steps(&path);
    let ast = &pattern.trace_ast;
    ast.root
        .iter()
        .map(|id| render_fuzzy_node(ast, *id, &index, tokens))
        .collect()
}

fn render_fuzzy_node(
    ast: &TraceAst,
    node_id: usize,
    index: &FuzzyStepIndex,
    tokens: &[Token],
) -> NodeTrace {
    let Some(node) = ast.nodes.get(node_id) else {
        return not_taken_node_from_ast(ast, node_id, 0.0);
    };
    match &node.kind {
        TraceAstKind::Literal { word } => {
            let (position, token, similarity) = index
                .literals
                .get(&node_id)
                .copied()
                .unwrap_or((0, None, 0.0));
            if let Some(token_index) = token {
                let status = if similarity >= 0.999 {
                    "matched"
                } else {
                    "approximate"
                };
                literal_node(
                    node_id,
                    word,
                    Some(token_index),
                    Some(token_index + 1),
                    tokens,
                    similarity,
                    status,
                    if similarity < 0.999 {
                        Some(format!(
                            "similarity {:.2} (required weight 1.0)",
                            similarity
                        ))
                    } else {
                        None
                    },
                )
            } else {
                literal_node(
                    node_id,
                    word,
                    Some(position),
                    Some(position),
                    tokens,
                    0.0,
                    "missing",
                    Some("required literal missing (penalty 1.0)".to_string()),
                )
            }
        }
        TraceAstKind::Slot { name, kind } => {
            if let Some((start, end, capture)) = index.slots.get(&node_id) {
                slot_node(
                    node_id,
                    name,
                    *kind,
                    Some(*start),
                    Some(*end),
                    tokens,
                    1.0,
                    "matched",
                    Some(format!("capture = {}", compact_json(capture))),
                )
            } else {
                slot_node(
                    node_id,
                    name,
                    *kind,
                    None,
                    None,
                    tokens,
                    0.0,
                    "not_taken",
                    Some("slot skipped by alignment".to_string()),
                )
            }
        }
        TraceAstKind::Alt { group, branches } => {
            let previews: Vec<String> = branches.iter().map(|b| ast_seq_preview(ast, b)).collect();
            let choice = index.forks.get(&node_id).copied().unwrap_or(0);
            let children: Vec<NodeTrace> = branches
                .get(choice)
                .map(|branch| {
                    branch
                        .iter()
                        .map(|child_id| render_fuzzy_node(ast, *child_id, index, tokens))
                        .collect()
                })
                .unwrap_or_default();
            let start = children.iter().filter_map(|child| child.start).min();
            let end = children.iter().filter_map(|child| child.end).max();
            let matched_weight = subtree_weight(&children, true);
            let required_weight = subtree_weight(&children, false);
            let confidence = ratio(matched_weight, required_weight);
            NodeTrace {
                id: node_id,
                kind: if group.is_some() {
                    "group".to_string()
                } else {
                    "alternative".to_string()
                },
                label: if let Some(group) = group {
                    format!("@{group}")
                } else {
                    format!("({})", previews.join(" | "))
                },
                start,
                end,
                input: start
                    .zip(end)
                    .map(|(start, end)| tokens_text(tokens, start, end)),
                confidence,
                matched_weight,
                required_weight,
                extra_penalty: 0.0,
                status: if children
                    .iter()
                    .any(|child| child.status != "matched" && child.status != "not_taken")
                {
                    "partial".to_string()
                } else {
                    "matched".to_string()
                },
                detail: Some(format!(
                    "chooses branch {}/{}: {}",
                    choice + 1,
                    branches.len(),
                    previews.get(choice).map(String::as_str).unwrap_or("")
                )),
                local_ambiguity: false,
                subtree_ambiguity: false,
                variants: 1,
                children,
            }
        }
        TraceAstKind::Optional { children: inner } => {
            let preview = ast_seq_preview(ast, inner);
            let choice = index.forks.get(&node_id).copied().unwrap_or(0);
            if choice == 0 {
                NodeTrace {
                    id: node_id,
                    kind: "optional".to_string(),
                    label: format!("[{preview}]"),
                    start: None,
                    end: None,
                    input: None,
                    confidence: 1.0,
                    matched_weight: 0.0,
                    required_weight: 0.0,
                    extra_penalty: 0.0,
                    status: "skipped".to_string(),
                    detail: Some("skipped (optional)".to_string()),
                    local_ambiguity: false,
                    subtree_ambiguity: false,
                    variants: 1,
                    children: inner
                        .iter()
                        .map(|child_id| not_taken_node_from_ast(ast, *child_id, 1.0))
                        .collect(),
                }
            } else {
                let children: Vec<NodeTrace> = inner
                    .iter()
                    .map(|child_id| render_fuzzy_node(ast, *child_id, index, tokens))
                    .collect();
                let start = children.iter().filter_map(|child| child.start).min();
                let end = children.iter().filter_map(|child| child.end).max();
                let matched_weight = subtree_weight(&children, true);
                let required_weight = subtree_weight(&children, false);
                NodeTrace {
                    id: node_id,
                    kind: "optional".to_string(),
                    label: format!("[{preview}]"),
                    start,
                    end,
                    input: start
                        .zip(end)
                        .map(|(start, end)| tokens_text(tokens, start, end)),
                    confidence: ratio(matched_weight, required_weight),
                    matched_weight,
                    required_weight,
                    extra_penalty: 0.0,
                    status: "matched".to_string(),
                    detail: Some("included".to_string()),
                    local_ambiguity: false,
                    subtree_ambiguity: false,
                    variants: 1,
                    children,
                }
            }
        }
    }
}

fn fuzzy_extra_tokens(steps: &[FuzzyStep], tokens: &[Token]) -> Vec<ExtraTokenInfo> {
    let index = index_fuzzy_steps(&FuzzyPath {
        matched: 0.0,
        required: 0.0,
        extra_penalty: 0.0,
        captures: BTreeMap::new(),
        steps: steps.to_vec(),
    });
    let mut out: Vec<ExtraTokenInfo> = index
        .extra_tokens
        .into_iter()
        .filter_map(|token_index| {
            tokens.get(token_index).map(|token| ExtraTokenInfo {
                index: token_index,
                raw: token.raw.clone(),
                penalty: extra_penalty_for(&token.text),
            })
        })
        .collect();
    out.sort_by_key(|item| item.index);
    out
}

fn ratio(matched: f64, required: f64) -> f64 {
    if required > f64::EPSILON {
        (matched / required).clamp(0.0, 1.0)
    } else {
        1.0
    }
}

// ---------------------------------------------------------------------------
// Formatting helpers
// ---------------------------------------------------------------------------

fn tokens_text(tokens: &[Token], start: usize, end: usize) -> String {
    tokens
        .get(start..end)
        .unwrap_or(&[])
        .iter()
        .map(|token| token.raw.as_str())
        .collect::<Vec<_>>()
        .join(" ")
}

fn compact_json(value: &Value) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "?".to_string())
}

fn slot_kind_name(kind: SlotKind) -> &'static str {
    match kind {
        SlotKind::Word => "word",
        SlotKind::Rest => "rest",
        SlotKind::Duration => "duration",
        SlotKind::Number => "number",
        SlotKind::Date => "date",
        SlotKind::Clock => "clock",
        SlotKind::TimeOffset => "time_offset",
        SlotKind::Digits => "digits",
    }
}

fn ast_seq_preview(ast: &TraceAst, seq: &[usize]) -> String {
    seq.iter()
        .map(|id| ast_node_preview(ast, *id))
        .collect::<Vec<_>>()
        .join(" ")
}

fn ast_node_preview(ast: &TraceAst, id: usize) -> String {
    let Some(node) = ast.nodes.get(id) else {
        return "?".to_string();
    };
    match &node.kind {
        TraceAstKind::Literal { word } => word.clone(),
        TraceAstKind::Slot { name, kind } => format!("{{{name}:{}}}", slot_kind_name(*kind)),
        TraceAstKind::Alt { group, branches } => {
            if let Some(group) = group {
                format!("@{group}")
            } else {
                format!(
                    "({})",
                    branches
                        .iter()
                        .map(|branch| ast_seq_preview(ast, branch))
                        .collect::<Vec<_>>()
                        .join(" | ")
                )
            }
        }
        TraceAstKind::Optional { children } => format!("[{}]", ast_seq_preview(ast, children)),
    }
}

#[derive(Debug, Clone)]
struct ChartEntry {
    start: usize,
    end: usize,
    layer: usize,
    label: String,
}

fn chartable_node(node: &NodeTrace) -> bool {
    matches!((node.start, node.end), (Some(start), Some(end)) if start < end)
        && !matches!(
            node.status.as_str(),
            "skipped" | "not_taken" | "missing" | "mismatch"
        )
}

fn chart_node_height(node: &NodeTrace) -> usize {
    node.children
        .iter()
        .filter(|child| chartable_node(child))
        .map(chart_node_height)
        .max()
        .map(|height| height + 1)
        .unwrap_or(0)
}

fn collect_chart_entries(node: &NodeTrace, entries: &mut Vec<ChartEntry>, notes: &mut Vec<String>) {
    if chartable_node(node) {
        entries.push(ChartEntry {
            start: node.start.unwrap_or(0),
            end: node.end.unwrap_or(0),
            layer: chart_node_height(node),
            label: chart_node_label(node),
        });
        for child in &node.children {
            collect_chart_entries(child, entries, notes);
        }
        return;
    }
    match node.status.as_str() {
        "skipped" => notes.push(format!(
            "skipped at token {}: {}",
            node.start.unwrap_or(0),
            node.label
        )),
        "missing" | "mismatch" => {
            let detail = node
                .detail
                .as_deref()
                .map(|detail| format!(" ({detail})"))
                .unwrap_or_default();
            notes.push(format!(
                "{} at token {}: {}{}",
                node.status,
                node.start.unwrap_or(0),
                node.label,
                detail
            ));
        }
        "not_taken" => {}
        _ => {
            for child in &node.children {
                collect_chart_entries(child, entries, notes);
            }
        }
    }
}

fn compact_slot_label(label: &str) -> String {
    if let Some(inner) = label.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
        if let Some((name, kind)) = inner.split_once(':') {
            if name == kind {
                return format!("{{{name}}}");
            }
        }
    }
    label.to_string()
}

fn confidence_percent(confidence: f64) -> String {
    let pct = (confidence.clamp(0.0, 1.0) * 100.0).round();
    if (pct - (confidence.clamp(0.0, 1.0) * 100.0)).abs() < 0.05 {
        format!("{pct:.0}%")
    } else {
        format!("{:.1}%", confidence.clamp(0.0, 1.0) * 100.0)
    }
}

fn chart_node_label(node: &NodeTrace) -> String {
    let base = match node.kind.as_str() {
        "literal" => format!("\"{}\"", node.label),
        "slot" => compact_slot_label(&node.label),
        "group" => node.label.clone(),
        "alternative" => "alt".to_string(),
        "optional" => "[opt]".to_string(),
        _ => node.label.clone(),
    };
    let mut label = match node.status.as_str() {
        "approximate" => format!("{base} ≈{}", confidence_percent(node.confidence)),
        "partial" => format!("{base} …{}", confidence_percent(node.confidence)),
        "missing" | "mismatch" => format!("{base} ✗"),
        _ => format!("{base} {}", confidence_percent(node.confidence)),
    };
    if node.local_ambiguity {
        label.push_str(&format!(" ⚠{}", node.variants));
    } else if node.subtree_ambiguity {
        label.push_str(" ⚠↓");
    }
    label
}

fn chart_template_label(candidate: &CandidateTrace) -> String {
    if candidate.kind == "partial" {
        format!("{} → {} · incomplete", candidate.command, candidate.action)
    } else {
        let variants = if candidate.parse_variants > 1 {
            format!(" · {} parse variants", candidate.parse_variants)
        } else {
            String::new()
        };
        format!(
            "{} → {} · {} · score {}{}",
            candidate.command,
            candidate.action,
            confidence_percent(candidate.confidence),
            candidate.pattern_score,
            variants
        )
    }
}

/// Build the aligned, layer-by-layer chart for one candidate.
///
/// Lines run top-down: raw input tokens, normalized tokens, bottom AST layer
/// (literals/slots), higher AST layers (groups/optionals/alternatives), then
/// the template/command layer. Every entity is centered over the input span it
/// covers; spaces are computed with Unicode terminal display widths.
pub fn render_candidate_chart(report: &DebugReport, candidate: &CandidateTrace) -> CandidateChart {
    const GAP: usize = 2;
    let tokens = &report.tokens;
    let n = tokens.len();
    if n == 0 {
        return CandidateChart {
            width: 0,
            lines: Vec::new(),
            notes: Vec::new(),
        };
    }

    let mut entries = Vec::new();
    let mut notes = Vec::new();
    for node in &candidate.nodes {
        collect_chart_entries(node, &mut entries, &mut notes);
    }
    let max_ast_layer = entries.iter().map(|entry| entry.layer).max();
    let template_layer = max_ast_layer.map(|layer| layer + 1).unwrap_or(0);
    let template_label = chart_template_label(candidate);
    entries.push(ChartEntry {
        start: 0,
        end: n,
        layer: template_layer,
        label: template_label.clone(),
    });
    // Clamp spans defensively; malformed/extending traces still render.
    for entry in &mut entries {
        entry.start = entry.start.min(n);
        entry.end = entry.end.min(n).max(entry.start);
    }

    let mut widths: Vec<usize> = tokens
        .iter()
        .map(|token| {
            display_width(&token.raw)
                .max(display_width(&token.text))
                .max(1)
        })
        .collect();
    let span_width = |widths: &[usize], start: usize, end: usize| -> usize {
        if start >= end {
            0
        } else {
            widths[start..end].iter().sum::<usize>() + GAP * (end - start - 1)
        }
    };
    // Grow token columns until every AST entity fits within its input span.
    // The template summary is allowed to extend beyond the token grid and is
    // centered over the full chart width afterward instead of stretching short
    // inputs.
    loop {
        let mut changed = false;
        for entry in &entries {
            if entry.layer == template_layer || entry.start >= entry.end {
                continue;
            }
            let required = display_width(&entry.label);
            let available = span_width(&widths, entry.start, entry.end);
            if required > available {
                let deficit = required - available;
                let count = entry.end - entry.start;
                let share = deficit / count;
                let remainder = deficit % count;
                for offset in 0..count {
                    widths[entry.start + offset] += share + usize::from(offset < remainder);
                }
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    let token_width = widths.iter().sum::<usize>() + GAP * (n - 1);
    let total_width = token_width.max(display_width(&template_label));

    let column_start = |index: usize| -> usize {
        widths[..index].iter().sum::<usize>() + GAP * index.min(n.saturating_sub(1))
    };
    let centered_tokens = |field: &dyn Fn(&TokenView) -> &str| -> String {
        let mut out = String::new();
        for (index, token) in tokens.iter().enumerate() {
            if index > 0 {
                out.push_str(&" ".repeat(GAP));
            }
            let text = field(token);
            let field_width = widths[index];
            let text_width = display_width(text);
            let left = field_width.saturating_sub(text_width) / 2;
            let right = field_width.saturating_sub(text_width + left);
            out.push_str(&" ".repeat(left));
            out.push_str(text);
            out.push_str(&" ".repeat(right));
        }
        out
    };

    let mut lines = Vec::new();
    lines.push(ChartLine {
        tag: "input".to_string(),
        text: centered_tokens(&|token| token.raw.as_str()),
        kind: ChartLineKind::Input,
    });
    lines.push(ChartLine {
        tag: "tokens".to_string(),
        text: centered_tokens(&|token| token.text.as_str()),
        kind: ChartLineKind::Tokens,
    });

    let numeric_layers: Vec<usize> = entries
        .iter()
        .map(|entry| entry.layer)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    for layer in numeric_layers {
        let mut placements: Vec<(usize, &str)> = if layer == template_layer {
            let label_width = display_width(&template_label);
            vec![(
                total_width.saturating_sub(label_width) / 2,
                template_label.as_str(),
            )]
        } else {
            entries
                .iter()
                .filter(|entry| entry.layer == layer && entry.start < entry.end)
                .map(|entry| {
                    let span_start = column_start(entry.start);
                    let span_end = column_start(entry.end - 1) + widths[entry.end - 1];
                    let span_width = span_end - span_start;
                    let label_width = display_width(&entry.label);
                    let offset = span_width.saturating_sub(label_width) / 2;
                    (span_start + offset, entry.label.as_str())
                })
                .collect()
        };
        placements.sort_by_key(|(col, _)| *col);
        let mut out = String::new();
        let mut cursor = 0usize;
        for (col, text) in placements {
            let col = col.max(cursor);
            if col > cursor {
                out.push_str(&" ".repeat(col - cursor));
            }
            out.push_str(text);
            cursor = col + display_width(text);
        }
        let text = truncate_display(&out, total_width);
        let kind = if layer == template_layer && max_ast_layer.is_none_or(|max| layer > max) {
            ChartLineKind::Template
        } else {
            ChartLineKind::Ast
        };
        let tag = if kind == ChartLineKind::Template {
            "template".to_string()
        } else {
            format!("ast {layer}")
        };
        lines.push(ChartLine { tag, text, kind });
    }
    if let Some(extra) = notes
        .iter()
        .position(|note| note.starts_with("extra tokens:"))
    {
        let _ = extra;
    }
    if !candidate.extra_tokens.is_empty() {
        let extras = candidate
            .extra_tokens
            .iter()
            .map(|item| format!("`{}`(-{:.2})", item.raw, item.penalty))
            .collect::<Vec<_>>()
            .join(", ");
        notes.push(format!("extra tokens: {extras}"));
    }

    CandidateChart {
        width: total_width,
        lines,
        notes,
    }
}

/// A compact human-readable summary used by `rulesc trace` and tests.
pub fn format_report(report: &DebugReport) -> String {
    let mut out = String::new();
    out.push_str(&format!("INPUT: {}\n", report.input));
    out.push_str(&format!("OUTCOME: {:?}\n", report.outcome));
    if let Some(ambiguity) = &report.ambiguity {
        out.push_str(&format!(
            "AMBIGUITY: {}:{} vs {}:{} (margin {:.2}, threshold {:.2})\n",
            ambiguity.best_command,
            ambiguity.best_action,
            ambiguity.runner_up_command,
            ambiguity.runner_up_action,
            ambiguity.margin,
            FUZZY_AMBIGUITY_MARGIN
        ));
    }
    for candidate in report.candidates() {
        out.push_str(&format!(
            "\n[{}] {} :: {} ({}) score={} confidence={:.4} {} selected={} {}\n",
            candidate.kind,
            candidate.extension_id,
            candidate.command,
            candidate.pattern,
            candidate.pattern_score,
            candidate.confidence,
            candidate.status,
            candidate.selected,
            if candidate.qualifies {
                "qualifies"
            } else {
                "below-threshold"
            }
        ));
        let chart = render_candidate_chart(report, candidate);
        for line in &chart.lines {
            out.push_str(&format!("{:<8} {}\n", line.tag, line.text.trim_end()));
        }
        for note in &chart.notes {
            out.push_str(&format!("  note: {note}\n"));
        }
        out.push_str(&format!(
            "  formula: matched={:.4} / (required={:.4} + extra={:.4}) = confidence {:.4}\n",
            candidate.formula.matched_literal_weight,
            candidate.formula.required_literal_weight,
            candidate.formula.extra_token_penalty,
            candidate.formula.confidence
        ));
        if let Some(progress) = &candidate.progress {
            out.push_str(&format!(
                "  progress: {}/{} tokens consumed; remaining={:?}; failed={:?}\n",
                progress.consumed_tokens,
                progress.total_tokens,
                progress.remaining_tokens,
                progress.failed_node
            ));
        }
    }
    for line in &report.notes {
        out.push_str(&format!("NOTE: {line}\n"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn timer_rules() -> Vec<CompiledRule> {
        serde_json::from_str::<crate::rules::RulePack>(&extension_timers::template_json())
            .map(|pack| crate::rules::compile_pack("timers", &pack).unwrap())
            .unwrap()
    }

    fn notes_rules() -> Vec<CompiledRule> {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../extensions/notes/package");
        crate::compiled_extension_dir(&dir)
            .unwrap()
            .rules()
            .to_vec()
    }

    fn find_display_col(line: &str, needle: &str) -> usize {
        let byte = line
            .find(needle)
            .unwrap_or_else(|| panic!("missing `{needle}` in `{line}`"));
        display_width(&line[..byte])
    }

    #[test]
    fn trace_exact_and_fuzzy_examples_match_runtime_selection() {
        let timers = timer_rules();
        let exact = trace_input(&timers, "set a timer for 5 minutes");
        assert!(matches!(exact.outcome, MatchStatus::Exact));
        let selected = exact.selected.as_ref().unwrap();
        assert_eq!(selected.command, "timer_create");
        assert_eq!(selected.confidence, 1.0);
        assert!(selected
            .nodes
            .iter()
            .any(|node| node.kind == "literal" && node.label == "timer"));
        let runtime = crate::rules::find_match(&timers, "set a timer for 5 minutes").unwrap();
        assert_eq!(runtime.command, selected.command);
        assert_eq!(runtime.action, selected.action);

        let notes = notes_rules();
        let fuzzy = trace_input(&notes, "extend an last node with butter");
        let selected = fuzzy.selected.as_ref().unwrap();
        assert!(selected.kind == "approximate");
        assert_eq!(selected.command, "note_append_latest");
        assert_eq!(selected.action, "notes_append_latest");
        assert!(selected.confidence >= FUZZY_MIN_CONFIDENCE && selected.confidence < 1.0);
        let runtime = crate::rules::find_match(&notes, "extend an last node with butter").unwrap();
        assert!((runtime.confidence - selected.confidence).abs() < 1e-9);
        assert_eq!(runtime.action, selected.action);
        assert!(selected.nodes.iter().any(|node| node.kind == "literal"
            && node.label == "note"
            && node.status == "approximate"
            && node.confidence < 1.0));
    }

    #[test]
    fn trace_reports_incomplete_sentence_node_and_progress() {
        let timers = timer_rules();
        let report = trace_input(&timers, "set a timer for");
        assert!(!report.incomplete_candidates.is_empty());
        let best = report
            .incomplete_candidates
            .iter()
            .find(|candidate| candidate.command == "timer_create")
            .expect("timer_create incomplete trace");
        assert_eq!(best.kind, "partial");
        let progress = best.progress.as_ref().unwrap();
        assert_eq!(progress.consumed_tokens, 4);
        assert!(progress
            .failed_node
            .as_deref()
            .unwrap_or("")
            .contains("duration"));
        assert!(report.selected.is_none());
    }

    #[test]
    fn trace_marks_ast_node_ambiguity_across_parse_variants() {
        let pack: crate::rules::RulePack = serde_json::from_str(
            r#"{
                "language_version": 1,
                "commands": [{
                    "name": "double",
                    "action": "demo",
                    "patterns": ["[note] [note]"]
                }]
            }"#,
        )
        .unwrap();
        let rules = crate::rules::compile_pack("demo", &pack).unwrap();
        let report = trace_input(&rules, "note");
        assert_eq!(report.exact_candidates.len(), 2);
        assert!(report
            .exact_candidates
            .iter()
            .flat_map(|candidate| candidate.nodes.iter())
            .any(|node| node.local_ambiguity));
    }

    #[test]
    fn chart_layers_align_entities_over_token_columns() {
        let timers = timer_rules();
        let report = trace_input(&timers, "set a timer for 5 minutes");
        let selected = report.selected.as_ref().unwrap();
        let chart = render_candidate_chart(&report, selected);
        let tags: Vec<&str> = chart.lines.iter().map(|line| line.tag.as_str()).collect();
        assert_eq!(
            tags,
            vec!["input", "tokens", "ast 0", "ast 1", "ast 2", "template"]
        );
        for line in &chart.lines {
            assert!(
                display_width(&line.text) <= chart.width,
                "line exceeds chart width: `{}`",
                line.text
            );
        }
        // Raw-word line and token line align the same word at the same column.
        assert_eq!(
            find_display_col(&chart.lines[0].text, "set"),
            find_display_col(&chart.lines[1].text, "set")
        );
        // The literal AST cell and lexicon group cell are centered over the
        // same token column as raw `set`.
        let token_center = find_display_col(&chart.lines[0].text, "set") as f64
            + display_width("set") as f64 / 2.0;
        let literal_center = find_display_col(&chart.lines[2].text, "\"set\" 100%") as f64
            + display_width("\"set\" 100%") as f64 / 2.0;
        let group_center = find_display_col(&chart.lines[3].text, "@verb_schedule 100%") as f64
            + display_width("@verb_schedule 100%") as f64 / 2.0;
        assert!((token_center - literal_center).abs() <= 1.0);
        assert!((token_center - group_center).abs() <= 1.0);
        assert!(chart
            .lines
            .last()
            .unwrap()
            .text
            .contains("timer_create → timers_create"));
    }

    #[test]
    fn chart_uses_unicode_display_widths_and_marks_missing_slots() {
        assert_eq!(display_width("你好"), 4);
        assert_eq!(display_width("abc"), 3);
        assert_eq!(truncate_display("你好世界", 5), "你好…");
        assert_eq!(slice_display("a你b", 1, 2), "你");
        assert_eq!(slice_display("a你b", 2, 2), " b");

        let timers = timer_rules();
        let report = trace_input(&timers, "set a timer for");
        let partial = report
            .incomplete_candidates
            .iter()
            .find(|candidate| candidate.command == "timer_create")
            .unwrap();
        let chart = render_candidate_chart(&report, partial);
        assert!(chart.lines.iter().any(|line| line.tag == "template"
            && line
                .text
                .contains("timer_create → timers_create · incomplete")));
        assert!(chart
            .notes
            .iter()
            .any(|note| note.contains("missing at token 4: {duration:duration}")));
    }
}
