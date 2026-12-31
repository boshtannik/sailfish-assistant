use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::datetime;
use crate::grammar::FeatureTable;
use crate::lexicon::standard_lexicons;
use crate::predicate::{
    collect_refs, evaluate_condition, parse_condition, HostPredicateProvider, PredicateExpr,
    PredicateProvider,
};

/// Latest rules language version implemented by this compiler.
pub const RULE_LANGUAGE_VERSION: u32 = 2;
/// Oldest rules language version still accepted by this compiler.
pub const MIN_RULE_LANGUAGE_VERSION: u32 = 1;

fn default_language_version() -> u32 {
    RULE_LANGUAGE_VERSION
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RulePack {
    /// Version of the declarative template language this pack targets.
    #[serde(default = "default_language_version")]
    pub language_version: u32,
    #[serde(default)]
    pub locale: String,
    /// Named reusable word/phrase classes referenced as `@name` in patterns.
    #[serde(default)]
    pub lexicons: BTreeMap<String, Vec<String>>,
    /// Named reusable pattern fragments referenced as `@name` in patterns.
    #[serde(default)]
    pub macros: BTreeMap<String, String>,
    /// `[is]` (or `[definitions]`) values referenced as `$name` in conditions.
    #[serde(default, alias = "is")]
    pub definitions: BTreeMap<String, Value>,
    /// Optional word/noun feature annotations (`[features]` table).
    #[serde(default)]
    pub features: FeatureTable,
    #[serde(default)]
    pub commands: Vec<CommandRule>,
}

impl Default for RulePack {
    fn default() -> Self {
        Self {
            language_version: RULE_LANGUAGE_VERSION,
            locale: String::new(),
            lexicons: BTreeMap::new(),
            macros: BTreeMap::new(),
            definitions: BTreeMap::new(),
            features: BTreeMap::new(),
            commands: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ElseBranchRule {
    #[serde(default)]
    pub action: Option<String>,
    #[serde(default)]
    pub arguments: BTreeMap<String, String>,
    #[serde(default)]
    pub reply: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CommandRule {
    pub name: String,
    pub action: String,
    pub patterns: Vec<String>,
    #[serde(default)]
    pub arguments: BTreeMap<String, String>,
    #[serde(default)]
    pub reply: Option<String>,
    /// Optional runtime guard: `if = "file_exists($path)"`.
    #[serde(default, rename = "if", alias = "when", alias = "condition")]
    pub condition: Option<String>,
    /// Optional branch when `if` is false; omitted means implicit empty/no-op.
    /// JSON accepts either `else` or `otherwise`.
    #[serde(default, rename = "else", alias = "otherwise")]
    pub else_branch: Option<ElseBranchRule>,
}

#[derive(Debug, Clone)]
pub struct CompiledRule {
    pub extension_id: String,
    pub language_version: u32,
    pub command: String,
    pub action: String,
    pub arguments: BTreeMap<String, String>,
    pub reply: Option<String>,
    pub condition: Option<PredicateExpr>,
    pub else_branch: Option<ElseBranchRule>,
    pub definitions: BTreeMap<String, Value>,
    pub patterns: Vec<CompiledPattern>,
}

#[derive(Debug, Clone)]
pub struct CompiledPattern {
    pub source: String,
    pub parts: Vec<Part>,
    pub(crate) program: Vec<ProgramNode>,
    pub(crate) start: usize,
    pub(crate) trace_ast: TraceAst,
    pub score: usize,
}

/// Internal AST nodes kept alongside the matching program so the debugger can
/// report per-node matches, ambiguity and confidence without reimplementing the
/// template parser. Every `Part` node gets an id; the program nodes point back
/// to their origin AST node.
#[derive(Debug, Clone, Default)]
pub(crate) struct TraceAst {
    pub nodes: Vec<TraceAstNode>,
    pub root: Vec<usize>,
}

#[derive(Debug, Clone)]
pub(crate) struct TraceAstNode {
    pub kind: TraceAstKind,
}

#[derive(Debug, Clone)]
pub(crate) enum TraceAstKind {
    Literal {
        word: String,
    },
    Slot {
        name: String,
        kind: SlotKind,
    },
    Alt {
        group: Option<String>,
        branches: Vec<Vec<usize>>,
    },
    Optional {
        children: Vec<usize>,
    },
}

#[derive(Debug, Clone)]
pub(crate) enum ProgramNode {
    Accept,
    Literal {
        word: String,
        next: usize,
        origin: usize,
    },
    Slot {
        name: String,
        kind: SlotKind,
        next: usize,
        origin: usize,
    },
    Fork {
        starts: Vec<usize>,
        origin: usize,
    },
}

#[derive(Debug, Clone)]
pub enum Part {
    Literal(String),
    Alt {
        branches: Vec<Vec<Part>>,
        /// Original lexicon group name when this alternative came from `@name`.
        group: Option<String>,
    },
    Optional(Vec<Part>),
    Slot {
        name: String,
        kind: SlotKind,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlotKind {
    Word,
    Rest,
    Duration,
    Number,
    Date,
    Clock,
    TimeOffset,
    Digits,
}

#[derive(Debug, Clone, Serialize)]
pub struct RuleMatch {
    pub extension_id: String,
    pub language_version: u32,
    pub command: String,
    pub action: String,
    pub arguments: BTreeMap<String, String>,
    pub reply: Option<String>,
    pub captures: BTreeMap<String, Value>,
    pub pattern: String,
    pub score: usize,
    /// 0..=1 match confidence; 1.0 for exact template matches.
    pub confidence: f64,
    /// True when returned by the approximate/fuzzy fallback matcher.
    pub approximate: bool,
    /// Result of the command `if` guard, if present.
    pub condition: Option<bool>,
    /// Predicate evaluation error when the guard could not be decided.
    pub condition_error: Option<String>,
    /// Selected execution branch: direct | then | else | empty.
    pub branch: String,
}

/// Outcome of a ranked match search. Includes candidates below the normal
/// execution threshold and ambiguity metadata so callers can ask for
/// confirmation or show "did you mean" suggestions.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MatchStatus {
    Exact,
    Approximate {
        confidence: f64,
    },
    Ambiguous {
        best_confidence: f64,
        runner_up_confidence: f64,
        margin: f64,
    },
    BelowThreshold {
        best_confidence: f64,
    },
    NoMatch,
}

#[derive(Debug, Clone, Serialize)]
pub struct AmbiguityInfo {
    pub best_command: String,
    pub best_action: String,
    pub best_confidence: f64,
    pub runner_up_command: String,
    pub runner_up_action: String,
    pub runner_up_confidence: f64,
    pub margin: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct MatchSearch {
    pub status: MatchStatus,
    /// Ranked candidates. Exact searches contain the selected exact match;
    /// fuzzy searches include all patterns with a positive confidence score,
    /// including below-threshold candidates.
    pub candidates: Vec<RuleMatch>,
    pub selected: Option<RuleMatch>,
    pub ambiguity: Option<AmbiguityInfo>,
}

/// Collect ranked fuzzy candidates including those below the execution
/// threshold. Used by the debugger and by suggestion/confirmation logic.
pub fn search_matches(rules: &[CompiledRule], input: &str) -> MatchSearch {
    search_matches_with_provider(rules, input, &HostPredicateProvider::default())
}

pub fn search_matches_with_provider(
    rules: &[CompiledRule],
    input: &str,
    provider: &dyn PredicateProvider,
) -> MatchSearch {
    let tokens = tokenize(input);
    if tokens.is_empty() {
        return MatchSearch {
            status: MatchStatus::NoMatch,
            candidates: Vec::new(),
            selected: None,
            ambiguity: None,
        };
    }
    if let Some(exact) = find_exact_match(rules, &tokens, provider) {
        return MatchSearch {
            status: MatchStatus::Exact,
            candidates: vec![exact.clone()],
            selected: Some(exact),
            ambiguity: None,
        };
    }
    let evaluations = evaluate_fuzzy(rules, &tokens);
    if evaluations.is_empty() {
        return MatchSearch {
            status: MatchStatus::NoMatch,
            candidates: Vec::new(),
            selected: None,
            ambiguity: None,
        };
    }
    let (selected_eval_index, status, ambiguity) = decide_fuzzy(rules, &evaluations);
    let candidates: Vec<RuleMatch> = evaluations
        .iter()
        .map(|eval| {
            finalize_match(
                &rules[eval.rule_index],
                eval.path.captures.clone(),
                eval.pattern_source.clone(),
                eval.pattern_score,
                eval.confidence,
                true,
                provider,
            )
        })
        .collect();
    let selected = selected_eval_index.and_then(|index| candidates.get(index).cloned());
    MatchSearch {
        status,
        candidates,
        selected,
        ambiguity,
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Token {
    pub(crate) text: String,
    pub(crate) raw: String,
}

/// Versioned template compiler dispatcher.
///
/// Extensions embed declarative template JSON with a `language_version`, not a
/// serialized host AST. The current dispatcher accepts 1..=2 and enforces the
/// version gates (v2 definitions/guards/else are rejected in v1 packs). When a
/// future AST/semantic change cannot stay backward-compatible, add a new
/// language version and keep the old compiler semantics routed by version.
pub fn compile_pack(extension_id: &str, pack: &RulePack) -> Result<Vec<CompiledRule>, String> {
    if !(MIN_RULE_LANGUAGE_VERSION..=RULE_LANGUAGE_VERSION).contains(&pack.language_version) {
        return Err(format!(
            "extension `{extension_id}`: unsupported rules language_version {} (host supports {}..={})",
            pack.language_version, MIN_RULE_LANGUAGE_VERSION, RULE_LANGUAGE_VERSION
        ));
    }
    if pack.language_version < 2 {
        if !pack.definitions.is_empty() {
            return Err(format!(
                "extension `{extension_id}`: `[is]` definitions require rules language_version 2 (pack declares {})",
                pack.language_version
            ));
        }
        for command in &pack.commands {
            if command.condition.is_some() {
                return Err(format!(
                    "extension `{extension_id}`: command `{}` `if` guard requires rules language_version 2 (pack declares {})",
                    command.name, pack.language_version
                ));
            }
            if command.else_branch.is_some() {
                return Err(format!(
                    "extension `{extension_id}`: command `{}` `else` branch requires rules language_version 2 (pack declares {})",
                    command.name, pack.language_version
                ));
            }
        }
    }
    let mut lexicons = standard_lexicons();
    for (name, entries) in &pack.lexicons {
        lexicons.insert(name.clone(), entries.clone());
    }
    if let Some(name) = pack.macros.keys().find(|name| lexicons.contains_key(*name)) {
        return Err(format!(
            "extension `{extension_id}`: `@{name}` is defined as both a lexicon and a macro"
        ));
    }
    let context = TemplateContext {
        lexicons: &lexicons,
        macros: &pack.macros,
    };
    let mut out = Vec::new();
    let mut names = std::collections::BTreeSet::new();
    for command in &pack.commands {
        if !names.insert(command.name.as_str()) {
            return Err(format!(
                "extension `{extension_id}`: duplicate command `{}`",
                command.name
            ));
        }
        if command.patterns.is_empty() {
            return Err(format!(
                "extension `{extension_id}`: command `{}` has no patterns",
                command.name
            ));
        }
        let mut patterns = Vec::new();
        for source in &command.patterns {
            let (parts, score) = parse_template(source, &context, &[]).map_err(|error| {
                format!(
                    "extension `{extension_id}`: command `{}` pattern `{source}`: {error}",
                    command.name
                )
            })?;
            let (program, start, trace_ast) = compile_program(&parts);
            patterns.push(CompiledPattern {
                source: source.clone(),
                parts,
                program,
                start,
                trace_ast,
                score,
            });
        }
        for pattern in &patterns {
            validate_argument_bindings(
                extension_id,
                &command.name,
                &pattern.source,
                &pattern.parts,
                &command.arguments,
            )?;
        }
        let condition = command
            .condition
            .as_ref()
            .map(|source| {
                parse_condition(source).map_err(|error| {
                    format!(
                        "extension `{extension_id}`: command `{}` if condition `{source}`: {error}",
                        command.name
                    )
                })
            })
            .transpose()?;
        if command.else_branch.is_some() && condition.is_none() {
            return Err(format!(
                "extension `{extension_id}`: command `{}` has `else` without `if`",
                command.name
            ));
        }
        if let Some(else_branch) = &command.else_branch {
            if else_branch.action.as_deref() == Some("") {
                return Err(format!(
                    "extension `{extension_id}`: command `{}` else branch action must not be empty",
                    command.name
                ));
            }
            if else_branch.action.is_none() && !else_branch.arguments.is_empty() {
                return Err(format!(
                    "extension `{extension_id}`: command `{}` else branch without `action` cannot declare `arguments`",
                    command.name
                ));
            }
            if else_branch.action.is_some() {
                let else_label = format!("{} (else)", command.name);
                for pattern in &patterns {
                    validate_argument_bindings(
                        extension_id,
                        &else_label,
                        &pattern.source,
                        &pattern.parts,
                        &else_branch.arguments,
                    )?;
                }
            }
        }
        if let Some(condition) = &condition {
            for pattern in &patterns {
                validate_condition_refs(
                    extension_id,
                    &command.name,
                    &pattern.source,
                    &pattern.parts,
                    condition,
                    &pack.definitions,
                )?;
            }
        }
        out.push(CompiledRule {
            extension_id: extension_id.to_string(),
            language_version: pack.language_version,
            command: command.name.clone(),
            action: command.action.clone(),
            arguments: command.arguments.clone(),
            reply: command.reply.clone(),
            condition,
            else_branch: command.else_branch.clone(),
            definitions: pack.definitions.clone(),
            patterns,
        });
    }
    Ok(out)
}

fn parse_template(
    source: &str,
    context: &TemplateContext<'_>,
    stack: &[String],
) -> Result<(Vec<Part>, usize), String> {
    let mut parser = TemplateParser {
        chars: source.chars().collect(),
        pos: 0,
        context,
        stack: stack.to_vec(),
    };
    let parts = parser.parse_sequence(&[])?;
    parser.skip_space();
    if parser.pos != parser.chars.len() {
        return Err(format!(
            "unexpected character `{}`",
            parser.chars[parser.pos]
        ));
    }
    let score = required_literal_count(&parts) * 100
        + count_slots(&parts) * 10
        + total_literal_count(&parts) * 5
        + required_literal_chars(&parts);
    Ok((parts, score))
}

struct TemplateContext<'a> {
    lexicons: &'a BTreeMap<String, Vec<String>>,
    macros: &'a BTreeMap<String, String>,
}

fn validate_argument_bindings(
    extension_id: &str,
    command_name: &str,
    pattern_source: &str,
    parts: &[Part],
    arguments: &BTreeMap<String, String>,
) -> Result<(), String> {
    let mut slots = BTreeMap::new();
    collect_slots(parts, &mut slots).map_err(|error| {
        format!(
            "extension `{extension_id}`: command `{command_name}` pattern `{pattern_source}`: {error}"
        )
    })?;
    for (arg_name, template) in arguments {
        let chars: Vec<char> = template.chars().collect();
        let mut index = 0;
        while index < chars.len() {
            if chars[index] == '}' {
                return Err(format!(
                    "extension `{extension_id}`: command `{command_name}` argument `{arg_name}` template `{template}` has unmatched `}}`"
                ));
            }
            if chars[index] != '{' {
                index += 1;
                continue;
            }
            let Some(close_offset) = chars[index + 1..].iter().position(|ch| *ch == '}') else {
                return Err(format!(
                    "extension `{extension_id}`: command `{command_name}` argument `{arg_name}` template `{template}` has unclosed `{{`"
                ));
            };
            let close = index + 1 + close_offset;
            let expr: String = chars[index + 1..close].iter().collect();
            index = close + 1;
            let (path, default) = match expr.split_once('|') {
                Some((path, default)) => (path.trim(), Some(default)),
                None => (expr.trim(), None),
            };
            let mut path_parts = path.split('.');
            let Some(slot_name) = path_parts.next().filter(|name| !name.is_empty()) else {
                return Err(format!(
                    "extension `{extension_id}`: command `{command_name}` argument `{arg_name}` template `{template}` has an empty slot reference"
                ));
            };
            let Some(kind) = slots.get(slot_name) else {
                if default.is_none() {
                    return Err(format!(
                        "extension `{extension_id}`: command `{command_name}` pattern `{pattern_source}` argument `{arg_name}` template `{template}` references slot `{{{slot_name}}}` which the pattern never captures (add a default with `|...` or capture the slot)"
                    ));
                }
                continue;
            };
            let fields: Vec<&str> = path_parts.collect();
            if !fields.is_empty() {
                let allowed = match kind {
                    SlotKind::Date => Some(&["days", "months", "years"][..]),
                    SlotKind::Clock => Some(&["hour", "minute", "second", "period"][..]),
                    SlotKind::Duration | SlotKind::TimeOffset => Some(&["seconds"][..]),
                    SlotKind::Word | SlotKind::Rest | SlotKind::Number | SlotKind::Digits => None,
                };
                for field in &fields {
                    if allowed.is_none_or(|allowed| !allowed.contains(field)) {
                        return Err(format!(
                            "extension `{extension_id}`: command `{command_name}` pattern `{pattern_source}` argument `{arg_name}` template `{template}` references field `{field}` which slot `{slot_name}` of type `{}` does not provide",
                            slot_kind_name(*kind)
                        ));
                    }
                }
            }
        }
    }
    Ok(())
}

fn validate_condition_refs(
    extension_id: &str,
    command_name: &str,
    pattern_source: &str,
    parts: &[Part],
    condition: &PredicateExpr,
    definitions: &BTreeMap<String, Value>,
) -> Result<(), String> {
    let mut slots = BTreeMap::new();
    collect_slots(parts, &mut slots).map_err(|error| {
        format!(
            "extension `{extension_id}`: command `{command_name}` pattern `{pattern_source}`: {error}"
        )
    })?;
    let mut refs = Vec::new();
    collect_refs(condition, &mut refs);
    for (name, fields) in refs {
        if let Some(kind) = slots.get(&name) {
            let allowed = match kind {
                SlotKind::Date => Some(&["days", "months", "years"][..]),
                SlotKind::Clock => Some(&["hour", "minute", "second", "period"][..]),
                SlotKind::Duration | SlotKind::TimeOffset => Some(&["seconds"][..]),
                SlotKind::Word | SlotKind::Rest | SlotKind::Number | SlotKind::Digits => None,
            };
            for field in &fields {
                if allowed.is_none_or(|allowed| !allowed.contains(&field.as_str())) {
                    return Err(format!(
                        "extension `{extension_id}`: command `{command_name}` pattern `{pattern_source}` if condition references `${name}.{field}`; slot `{name}` of type `{}` does not provide field `{field}`",
                        slot_kind_name(*kind)
                    ));
                }
            }
        } else if let Some(value) = definitions.get(&name) {
            let mut current = value;
            for field in &fields {
                let Some(object) = current.as_object() else {
                    return Err(format!(
                        "extension `{extension_id}`: command `{command_name}` pattern `{pattern_source}` if condition references `${name}.{}`; definition `{name}` is not an object before field `{field}`",
                        fields.join(".")
                    ));
                };
                match object.get(field) {
                    Some(next) => current = next,
                    None => {
                        return Err(format!(
                            "extension `{extension_id}`: command `{command_name}` pattern `{pattern_source}` if condition references `${name}.{}`; definition `{name}` has no field `{field}`",
                            fields.join(".")
                        ));
                    }
                }
            }
        } else {
            return Err(format!(
                "extension `{extension_id}`: command `{command_name}` pattern `{pattern_source}` if condition references `${name}` which is neither a captured slot nor an `[is]` definition"
            ));
        }
    }
    Ok(())
}

fn collect_slots(parts: &[Part], slots: &mut BTreeMap<String, SlotKind>) -> Result<(), String> {
    for part in parts {
        match part {
            Part::Literal(_) => {}
            Part::Alt { branches, .. } => {
                for branch in branches {
                    collect_slots(branch, slots)?;
                }
            }
            Part::Optional(inner) => collect_slots(inner, slots)?,
            Part::Slot { name, kind } => {
                if let Some(existing) = slots.get(name) {
                    if existing != kind {
                        return Err(format!(
                            "slot `{name}` is used with conflicting types `{}` and `{}`",
                            slot_kind_name(*existing),
                            slot_kind_name(*kind)
                        ));
                    }
                } else {
                    slots.insert(name.clone(), *kind);
                }
            }
        }
    }
    Ok(())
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

pub fn find_match(rules: &[CompiledRule], input: &str) -> Option<RuleMatch> {
    find_match_with_provider(rules, input, &HostPredicateProvider::default())
}

pub fn find_match_with_provider(
    rules: &[CompiledRule],
    input: &str,
    provider: &dyn PredicateProvider,
) -> Option<RuleMatch> {
    let tokens = tokenize(input);
    if tokens.is_empty() {
        return None;
    }
    if let Some(exact) = find_exact_match(rules, &tokens, provider) {
        return Some(exact);
    }
    find_approximate_match(rules, &tokens, provider)
}

pub fn find_exact_text(rules: &[CompiledRule], input: &str) -> Option<RuleMatch> {
    find_exact_text_with_provider(rules, input, &HostPredicateProvider::default())
}

pub fn find_exact_text_with_provider(
    rules: &[CompiledRule],
    input: &str,
    provider: &dyn PredicateProvider,
) -> Option<RuleMatch> {
    let tokens = tokenize(input);
    if tokens.is_empty() {
        None
    } else {
        find_exact_match(rules, &tokens, provider)
    }
}

pub(crate) fn finalize_match(
    rule: &CompiledRule,
    captures: BTreeMap<String, Value>,
    pattern: String,
    score: usize,
    confidence: f64,
    approximate: bool,
    provider: &dyn PredicateProvider,
) -> RuleMatch {
    let mut condition_result = None;
    let mut condition_error = None;
    let mut use_else = false;
    if let Some(condition) = &rule.condition {
        match evaluate_condition(condition, &captures, &rule.definitions, provider) {
            Ok(value) => {
                condition_result = Some(value);
                use_else = !value;
            }
            Err(error) => {
                condition_error = Some(error);
                use_else = true;
            }
        }
    }
    let (action, arguments, reply, branch) = if use_else {
        match &rule.else_branch {
            Some(else_branch) if else_branch.action.is_some() => (
                else_branch.action.clone().unwrap_or_default(),
                else_branch.arguments.clone(),
                else_branch.reply.clone(),
                "else".to_string(),
            ),
            Some(else_branch) => (
                String::new(),
                BTreeMap::new(),
                else_branch.reply.clone(),
                "empty".to_string(),
            ),
            None => (String::new(), BTreeMap::new(), None, "empty".to_string()),
        }
    } else {
        (
            rule.action.clone(),
            rule.arguments.clone(),
            rule.reply.clone(),
            if condition_result.is_some() {
                "then".to_string()
            } else {
                "direct".to_string()
            },
        )
    };
    RuleMatch {
        extension_id: rule.extension_id.clone(),
        language_version: rule.language_version,
        command: rule.command.clone(),
        action,
        arguments,
        reply,
        captures,
        pattern,
        score,
        confidence,
        approximate,
        condition: condition_result,
        condition_error,
        branch,
    }
}

fn find_exact_match(
    rules: &[CompiledRule],
    tokens: &[Token],
    provider: &dyn PredicateProvider,
) -> Option<RuleMatch> {
    let mut best: Option<(&CompiledRule, BTreeMap<String, Value>, String, usize)> = None;
    for rule in rules {
        for pattern in &rule.patterns {
            let results = match_seq(&pattern.parts, tokens, 0, &BTreeMap::new());
            for (end, captures) in results {
                if end != tokens.len() {
                    continue;
                }
                let replace = match &best {
                    None => true,
                    Some((_, _, _, score)) => pattern.score > *score,
                };
                if replace {
                    best = Some((rule, captures, pattern.source.clone(), pattern.score));
                }
            }
        }
    }
    best.map(|(rule, captures, pattern, score)| {
        finalize_match(rule, captures, pattern, score, 1.0, false, provider)
    })
}

pub(crate) const FUZZY_MIN_CONFIDENCE: f64 = 0.76;
pub(crate) const FUZZY_MIN_LITERAL_SIMILARITY: f64 = 0.75;
pub(crate) const FUZZY_AMBIGUITY_MARGIN: f64 = 0.04;
const EXTRA_TOKEN_PENALTY: f64 = 0.5;
const FILLER_TOKEN_PENALTY: f64 = 0.25;
const FILLER_WORDS: &[&str] = &[
    "please",
    "pls",
    "kindly",
    "hey",
    "hi",
    "assistant",
    "just",
    "um",
    "uh",
];

pub(crate) fn compile_program(parts: &[Part]) -> (Vec<ProgramNode>, usize, TraceAst) {
    let mut nodes = vec![ProgramNode::Accept];
    let mut ast = TraceAst::default();
    let (root, start) = build_program_seq(parts, 0, &mut nodes, &mut ast);
    ast.root = root;
    (nodes, start, ast)
}

fn build_program_seq(
    parts: &[Part],
    next: usize,
    nodes: &mut Vec<ProgramNode>,
    ast: &mut TraceAst,
) -> (Vec<usize>, usize) {
    let mut next = next;
    let mut root = Vec::new();
    for part in parts.iter().rev() {
        let (part_ast_id, new_next) = match part {
            Part::Literal(word) => {
                let program_node = nodes.len();
                let ast_id = ast.nodes.len();
                nodes.push(ProgramNode::Literal {
                    word: word.clone(),
                    next,
                    origin: ast_id,
                });
                ast.nodes.push(TraceAstNode {
                    kind: TraceAstKind::Literal { word: word.clone() },
                });
                (ast_id, program_node)
            }
            Part::Slot { name, kind } => {
                let program_node = nodes.len();
                let ast_id = ast.nodes.len();
                nodes.push(ProgramNode::Slot {
                    name: name.clone(),
                    kind: *kind,
                    next,
                    origin: ast_id,
                });
                ast.nodes.push(TraceAstNode {
                    kind: TraceAstKind::Slot {
                        name: name.clone(),
                        kind: *kind,
                    },
                });
                (ast_id, program_node)
            }
            Part::Alt { branches, group } => {
                let mut branch_nodes = Vec::new();
                let mut starts = Vec::new();
                for branch in branches {
                    let (branch_ast, branch_start) = build_program_seq(branch, next, nodes, ast);
                    branch_nodes.push(branch_ast);
                    starts.push(branch_start);
                }
                let program_node = nodes.len();
                let ast_id = ast.nodes.len();
                nodes.push(ProgramNode::Fork {
                    starts,
                    origin: ast_id,
                });
                ast.nodes.push(TraceAstNode {
                    kind: TraceAstKind::Alt {
                        group: group.clone(),
                        branches: branch_nodes,
                    },
                });
                (ast_id, program_node)
            }
            Part::Optional(inner) => {
                let (inner_ast, inner_start) = build_program_seq(inner, next, nodes, ast);
                let program_node = nodes.len();
                let ast_id = ast.nodes.len();
                nodes.push(ProgramNode::Fork {
                    starts: vec![next, inner_start],
                    origin: ast_id,
                });
                ast.nodes.push(TraceAstNode {
                    kind: TraceAstKind::Optional {
                        children: inner_ast,
                    },
                });
                (ast_id, program_node)
            }
        };
        root.push(part_ast_id);
        next = new_next;
    }
    root.reverse();
    (root, next)
}

#[derive(Debug, Clone)]
pub(crate) enum FuzzyStepKind {
    Extra {
        token: usize,
    },
    Fork {
        origin: usize,
        choice: usize,
    },
    Literal {
        origin: usize,
        position: usize,
        token: Option<usize>,
        similarity: f64,
    },
    Slot {
        origin: usize,
        start: usize,
        end: usize,
        capture: Value,
    },
}

#[derive(Debug, Clone)]
pub(crate) struct FuzzyStep {
    pub kind: FuzzyStepKind,
}

#[derive(Debug, Clone)]
pub(crate) struct FuzzyPath {
    pub(crate) matched: f64,
    pub(crate) required: f64,
    pub(crate) extra_penalty: f64,
    pub(crate) captures: BTreeMap<String, Value>,
    pub(crate) steps: Vec<FuzzyStep>,
}

impl FuzzyPath {
    fn new() -> Self {
        Self {
            matched: 0.0,
            required: 0.0,
            extra_penalty: 0.0,
            captures: BTreeMap::new(),
            steps: Vec::new(),
        }
    }

    pub(crate) fn penalty(&self) -> f64 {
        (self.required - self.matched) + self.extra_penalty
    }

    pub(crate) fn confidence(&self) -> f64 {
        let denominator = self.required + self.extra_penalty;
        if denominator <= f64::EPSILON || self.required <= 0.0 {
            0.0
        } else {
            (self.matched / denominator).clamp(0.0, 1.0)
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct FuzzyEvaluation {
    pub(crate) rule_index: usize,
    pub(crate) pattern_source: String,
    pub(crate) pattern_score: usize,
    pub(crate) confidence: f64,
    pub(crate) path: FuzzyPath,
}

/// Evaluate every pattern with the fuzzy alignment matcher and return ranked
/// candidates (highest confidence first). Includes below-threshold candidates.
pub(crate) fn evaluate_fuzzy(rules: &[CompiledRule], tokens: &[Token]) -> Vec<FuzzyEvaluation> {
    let mut evaluations = Vec::new();
    for (rule_index, rule) in rules.iter().enumerate() {
        for pattern in &rule.patterns {
            let Some(path) = fuzzy_match_program(pattern, tokens) else {
                continue;
            };
            let confidence = path.confidence();
            if confidence <= 0.0 {
                continue;
            }
            evaluations.push(FuzzyEvaluation {
                rule_index,
                pattern_source: pattern.source.clone(),
                pattern_score: pattern.score,
                confidence,
                path,
            });
        }
    }
    evaluations.sort_by(|a, b| {
        b.confidence
            .partial_cmp(&a.confidence)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| b.pattern_score.cmp(&a.pattern_score))
    });
    evaluations
}

pub(crate) fn decide_fuzzy(
    rules: &[CompiledRule],
    evaluations: &[FuzzyEvaluation],
) -> (Option<usize>, MatchStatus, Option<AmbiguityInfo>) {
    let qualifying: Vec<usize> = evaluations
        .iter()
        .enumerate()
        .filter(|(_, eval)| eval.confidence >= FUZZY_MIN_CONFIDENCE)
        .map(|(index, _)| index)
        .collect();
    let Some(&best_index) = qualifying.first() else {
        return (
            None,
            MatchStatus::BelowThreshold {
                best_confidence: evaluations[0].confidence,
            },
            None,
        );
    };
    let best = &evaluations[best_index];
    let best_rule = &rules[best.rule_index];
    for &other_index in qualifying.iter().skip(1) {
        let other = &evaluations[other_index];
        let other_rule = &rules[other.rule_index];
        let different = other_rule.action != best_rule.action
            || other_rule.command != best_rule.command
            || other_rule.arguments != best_rule.arguments;
        if different && best.confidence - other.confidence < FUZZY_AMBIGUITY_MARGIN {
            let margin = best.confidence - other.confidence;
            return (
                None,
                MatchStatus::Ambiguous {
                    best_confidence: best.confidence,
                    runner_up_confidence: other.confidence,
                    margin,
                },
                Some(AmbiguityInfo {
                    best_command: best_rule.command.clone(),
                    best_action: best_rule.action.clone(),
                    best_confidence: best.confidence,
                    runner_up_command: other_rule.command.clone(),
                    runner_up_action: other_rule.action.clone(),
                    runner_up_confidence: other.confidence,
                    margin,
                }),
            );
        }
    }
    (
        Some(best_index),
        MatchStatus::Approximate {
            confidence: best.confidence,
        },
        None,
    )
}

fn find_approximate_match(
    rules: &[CompiledRule],
    tokens: &[Token],
    provider: &dyn PredicateProvider,
) -> Option<RuleMatch> {
    let evaluations = evaluate_fuzzy(rules, tokens);
    if evaluations.is_empty() {
        return None;
    }
    let (selected, _, _) = decide_fuzzy(rules, &evaluations);
    let index = selected?;
    let best = &evaluations[index];
    Some(finalize_match(
        &rules[best.rule_index],
        best.path.captures.clone(),
        best.pattern_source.clone(),
        best.pattern_score,
        best.confidence,
        true,
        provider,
    ))
}

pub(crate) fn fuzzy_match_program(
    pattern: &CompiledPattern,
    tokens: &[Token],
) -> Option<FuzzyPath> {
    let nodes = &pattern.program;
    let n = tokens.len();
    let width = n + 1;
    let mut grid: Vec<Option<FuzzyPath>> = vec![None; nodes.len() * width];
    grid[pattern.start * width] = Some(FuzzyPath::new());

    // Edges always go to a lower node index (built backwards), so process nodes
    // in reverse order and input positions left-to-right.
    for node_index in (0..nodes.len()).rev() {
        for i in 0..=n {
            let index = node_index * width + i;
            let Some(path) = grid[index].clone() else {
                continue;
            };

            // Skip an input token that the template does not describe.
            if i < n {
                let mut next = path.clone();
                next.extra_penalty += extra_penalty_for(&tokens[i].text);
                next.steps.push(FuzzyStep {
                    kind: FuzzyStepKind::Extra { token: i },
                });
                relax(&mut grid, node_index * width + i + 1, next);
            }

            match &nodes[node_index] {
                ProgramNode::Accept => {}
                ProgramNode::Fork { starts, origin } => {
                    for (choice, start) in starts.iter().enumerate() {
                        let mut next = path.clone();
                        next.steps.push(FuzzyStep {
                            kind: FuzzyStepKind::Fork {
                                origin: *origin,
                                choice,
                            },
                        });
                        relax(&mut grid, start * width + i, next);
                    }
                }
                ProgramNode::Literal { word, next, origin } => {
                    let target = *next * width;
                    if i < n {
                        if let Some(similarity) = literal_similarity(word, &tokens[i].text) {
                            if similarity >= FUZZY_MIN_LITERAL_SIMILARITY {
                                let mut matched = path.clone();
                                matched.required += 1.0;
                                matched.matched += similarity;
                                matched.steps.push(FuzzyStep {
                                    kind: FuzzyStepKind::Literal {
                                        origin: *origin,
                                        position: i,
                                        token: Some(i),
                                        similarity,
                                    },
                                });
                                relax(&mut grid, target + i + 1, matched);
                            }
                        }
                    }
                    // Missing required template word: keep going at a large cost.
                    let mut missing = path;
                    missing.required += 1.0;
                    missing.steps.push(FuzzyStep {
                        kind: FuzzyStepKind::Literal {
                            origin: *origin,
                            position: i,
                            token: None,
                            similarity: 0.0,
                        },
                    });
                    relax(&mut grid, target + i, missing);
                }
                ProgramNode::Slot {
                    name,
                    kind,
                    next,
                    origin,
                } => {
                    let target = *next * width;
                    for (end, capture) in slot_match_options(*kind, tokens, i) {
                        let mut next_path = path.clone();
                        next_path.captures.insert(name.clone(), capture.clone());
                        next_path.steps.push(FuzzyStep {
                            kind: FuzzyStepKind::Slot {
                                origin: *origin,
                                start: i,
                                end,
                                capture,
                            },
                        });
                        relax(&mut grid, target + end, next_path);
                    }
                }
            }
        }
    }

    grid[n].clone()
}

fn relax(grid: &mut [Option<FuzzyPath>], index: usize, candidate: FuzzyPath) {
    let replace = match &grid[index] {
        None => true,
        Some(current) => {
            candidate.penalty() + 1e-9 < current.penalty()
                || ((candidate.penalty() - current.penalty()).abs() <= 1e-9
                    && candidate.matched > current.matched + 1e-9)
        }
    };
    if replace {
        grid[index] = Some(candidate);
    }
}

pub(crate) fn extra_penalty_for(token: &str) -> f64 {
    if FILLER_WORDS.contains(&token) {
        FILLER_TOKEN_PENALTY
    } else {
        EXTRA_TOKEN_PENALTY
    }
}

pub(crate) fn literal_similarity(literal: &str, token: &str) -> Option<f64> {
    if literal == token {
        return Some(1.0);
    }
    if canonical_homophone(literal) == canonical_homophone(token) {
        return Some(0.96);
    }
    let literal_chars = literal.chars().count();
    let token_chars = token.chars().count();
    if literal_chars >= 4 && token_chars >= 4 && stem(literal) == stem(token) {
        return Some(0.92);
    }
    let max_len = literal_chars.max(token_chars);
    if max_len < 3 {
        return None;
    }
    let distance = damerau_levenshtein(literal, token);
    if distance > 2 {
        return None;
    }
    let similarity = 1.0 - distance as f64 / max_len as f64;
    if similarity >= FUZZY_MIN_LITERAL_SIMILARITY {
        Some(similarity)
    } else {
        None
    }
}

fn canonical_homophone(word: &str) -> &str {
    match word {
        "too" | "two" | "do" => "to",
        "fore" | "four" => "for",
        "rite" | "right" => "write",
        "red" => "read",
        "knew" => "new",
        "no" => "know",
        "hear" => "here",
        "won" => "one",
        "bye" | "buy" => "by",
        "sea" => "see",
        "weak" => "week",
        "weight" => "wait",
        "ate" => "eight",
        other => other,
    }
}

fn stem(word: &str) -> String {
    let mut stem = word.to_string();
    if stem.len() > 5 && stem.ends_with("ing") {
        stem.truncate(stem.len() - 3);
    } else if stem.len() > 4 && (stem.ends_with("ed") || stem.ends_with("es")) {
        stem.truncate(stem.len() - 2);
    } else if stem.len() > 3 && stem.ends_with('s') && !stem.ends_with("ss") {
        stem.truncate(stem.len() - 1);
    }
    if stem.len() > 3 && stem.ends_with('e') {
        stem.truncate(stem.len() - 1);
    }
    let bytes = stem.as_bytes();
    if stem.len() > 3
        && bytes[stem.len() - 1] == bytes[stem.len() - 2]
        && bytes[stem.len() - 1].is_ascii_alphabetic()
    {
        stem.truncate(stem.len() - 1);
    }
    stem
}

fn damerau_levenshtein(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let (rows, cols) = (a.len(), b.len());
    let mut dp = vec![vec![0usize; cols + 1]; rows + 1];
    for (i, row) in dp.iter_mut().enumerate() {
        row[0] = i;
    }
    for (j, cell) in dp[0].iter_mut().enumerate() {
        *cell = j;
    }
    for i in 1..=rows {
        for j in 1..=cols {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            let mut value = (dp[i - 1][j] + 1)
                .min(dp[i][j - 1] + 1)
                .min(dp[i - 1][j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                value = value.min(dp[i - 2][j - 2] + 1);
            }
            dp[i][j] = value;
        }
    }
    dp[rows][cols]
}

/// Normalize free-form input the same way rule slots do: tokenized words joined
/// by single spaces (strips punctuation, keeps original token casing).
pub fn normalize_phrase(input: &str) -> String {
    tokenize(input)
        .iter()
        .map(|token| token.raw.clone())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Parse a standalone duration answer (e.g. "5 minutes", "half an hour").
pub fn parse_duration_text(input: &str) -> Option<u64> {
    let tokens = tokenize(input);
    let texts: Vec<&str> = tokens.iter().map(|token| token.text.as_str()).collect();
    parse_duration_tokens(&texts)
}

pub(crate) fn tokenize(input: &str) -> Vec<Token> {
    let mut tokens = Vec::new();
    let chars: Vec<(usize, char)> = input.char_indices().collect();
    let mut index = 0;
    while index < chars.len() {
        while index < chars.len() && !chars[index].1.is_alphanumeric() {
            index += 1;
        }
        if index >= chars.len() {
            break;
        }
        let start = chars[index].0;
        let mut end = start;
        while index < chars.len() && chars[index].1.is_alphanumeric() {
            end = chars[index].0 + chars[index].1.len_utf8();
            index += 1;
        }
        let raw = input[start..end].to_string();
        let text = raw.to_lowercase();
        let _ = (start, end);
        tokens.push(Token { text, raw });
    }
    tokens
}

fn total_literal_count(parts: &[Part]) -> usize {
    parts
        .iter()
        .map(|part| match part {
            Part::Literal(_) => 1,
            Part::Alt { branches, .. } => branches
                .iter()
                .map(|branch| total_literal_count(branch))
                .max()
                .unwrap_or(0),
            Part::Optional(inner) => total_literal_count(inner),
            Part::Slot { .. } => 0,
        })
        .sum()
}

fn required_literal_count(parts: &[Part]) -> usize {
    parts
        .iter()
        .map(|part| match part {
            Part::Literal(_) => 1,
            Part::Alt { branches, .. } => branches
                .iter()
                .map(|branch| required_literal_count(branch))
                .min()
                .unwrap_or(0),
            Part::Optional(_) => 0,
            Part::Slot { .. } => 0,
        })
        .sum()
}

fn required_literal_chars(parts: &[Part]) -> usize {
    parts
        .iter()
        .map(|part| match part {
            Part::Literal(word) => word.len(),
            Part::Alt { branches, .. } => branches
                .iter()
                .map(|branch| required_literal_chars(branch))
                .max()
                .unwrap_or(0),
            Part::Optional(_) => 0,
            Part::Slot { .. } => 0,
        })
        .sum()
}

fn count_slots(parts: &[Part]) -> usize {
    parts
        .iter()
        .map(|part| match part {
            Part::Literal(_) => 0,
            Part::Alt { branches, .. } => {
                branches.iter().map(|b| count_slots(b)).max().unwrap_or(0)
            }
            Part::Optional(seq) => count_slots(seq),
            Part::Slot { kind, .. } => slot_weight(*kind),
        })
        .sum()
}

fn slot_weight(kind: SlotKind) -> usize {
    match kind {
        SlotKind::Word | SlotKind::Rest => 1,
        SlotKind::Number | SlotKind::Duration => 3,
        SlotKind::Digits | SlotKind::Date | SlotKind::Clock | SlotKind::TimeOffset => 5,
    }
}

struct TemplateParser<'a> {
    chars: Vec<char>,
    pos: usize,
    context: &'a TemplateContext<'a>,
    stack: Vec<String>,
}

impl TemplateParser<'_> {
    fn skip_space(&mut self) {
        while self.pos < self.chars.len() && self.chars[self.pos].is_whitespace() {
            self.pos += 1;
        }
    }

    fn parse_sequence(&mut self, stops: &[char]) -> Result<Vec<Part>, String> {
        let mut parts = Vec::new();
        loop {
            self.skip_space();
            let Some(&ch) = self.chars.get(self.pos) else {
                break;
            };
            if stops.contains(&ch) {
                break;
            }
            match ch {
                '(' => {
                    self.pos += 1;
                    let mut branches = Vec::new();
                    loop {
                        branches.push(self.parse_sequence(&['|', ')'])?);
                        self.skip_space();
                        match self.chars.get(self.pos).copied() {
                            Some('|') => self.pos += 1,
                            Some(')') => {
                                self.pos += 1;
                                break;
                            }
                            _ => return Err("unterminated alternative `(`".to_string()),
                        }
                    }
                    parts.push(Part::Alt {
                        branches,
                        group: None,
                    });
                }
                '[' => {
                    self.pos += 1;
                    let mut branches = Vec::new();
                    loop {
                        branches.push(self.parse_sequence(&['|', ']'])?);
                        self.skip_space();
                        match self.chars.get(self.pos).copied() {
                            Some('|') => self.pos += 1,
                            Some(']') => {
                                self.pos += 1;
                                break;
                            }
                            _ => return Err("unterminated optional `[`".to_string()),
                        }
                    }
                    let inner = if branches.len() == 1 {
                        branches.remove(0)
                    } else {
                        vec![Part::Alt {
                            branches,
                            group: None,
                        }]
                    };
                    parts.push(Part::Optional(inner));
                }
                '{' => {
                    self.pos += 1;
                    let start = self.pos;
                    while self.pos < self.chars.len() && self.chars[self.pos] != '}' {
                        self.pos += 1;
                    }
                    if self.chars.get(self.pos) != Some(&'}') {
                        return Err("unterminated slot `{`".to_string());
                    }
                    let content: String = self.chars[start..self.pos].iter().collect();
                    self.pos += 1;
                    let (name, kind) = match content.split_once(':') {
                        Some((name, "rest")) => (name.trim(), SlotKind::Rest),
                        Some((name, "duration")) => (name.trim(), SlotKind::Duration),
                        Some((name, "number")) => (name.trim(), SlotKind::Number),
                        Some((name, "date")) => (name.trim(), SlotKind::Date),
                        Some((name, "clock")) => (name.trim(), SlotKind::Clock),
                        Some((name, "time_offset")) => (name.trim(), SlotKind::TimeOffset),
                        Some((name, "digits")) => (name.trim(), SlotKind::Digits),
                        Some((_name, other)) => {
                            return Err(format!(
                                "unknown slot type `{other}` (expected word, rest, number, duration, date, clock, time_offset, digits)"
                            ))
                        }
                        None => (content.trim(), SlotKind::Word),
                    };
                    if name.is_empty() {
                        return Err("empty slot name".to_string());
                    }
                    parts.push(Part::Slot {
                        name: name.to_string(),
                        kind,
                    });
                }
                '@' => {
                    self.pos += 1;
                    let start = self.pos;
                    while self.pos < self.chars.len()
                        && (self.chars[self.pos].is_alphanumeric()
                            || matches!(self.chars[self.pos], '_' | '-'))
                    {
                        self.pos += 1;
                    }
                    if start == self.pos {
                        return Err("expected a name after `@`".to_string());
                    }
                    let name: String = self.chars[start..self.pos].iter().collect();
                    if self.stack.iter().any(|item| item == &name) {
                        let mut chain = self.stack.clone();
                        chain.push(name.clone());
                        return Err(format!(
                            "recursive macro/lexicon reference: {}",
                            chain
                                .iter()
                                .map(|item| format!("@{item}"))
                                .collect::<Vec<_>>()
                                .join(" -> ")
                        ));
                    }
                    let mut stack = self.stack.clone();
                    stack.push(name.clone());
                    if let Some(options) = self.context.lexicons.get(&name) {
                        if options.is_empty() {
                            return Err(format!("lexicon `@{name}` is empty"));
                        }
                        let mut branches = Vec::new();
                        for option in options {
                            let (branch, _) = parse_template(option, self.context, &stack)
                                .map_err(|error| {
                                    format!("lexicon `@{name}` option `{option}`: {error}")
                                })?;
                            if branch.is_empty() {
                                return Err(format!("lexicon `@{name}` has an empty option"));
                            }
                            branches.push(branch);
                        }
                        if branches.len() == 1 {
                            parts.extend(branches.pop().unwrap());
                        } else {
                            parts.push(Part::Alt {
                                branches,
                                group: Some(name),
                            });
                        }
                    } else if let Some(fragment) = self.context.macros.get(&name) {
                        let (expanded, _) = parse_template(fragment, self.context, &stack)
                            .map_err(|error| format!("macro `@{name}`: {error}"))?;
                        if expanded.is_empty() {
                            return Err(format!("macro `@{name}` expands to nothing"));
                        }
                        parts.extend(expanded);
                    } else {
                        return Err(format!("unknown macro or lexicon `@{name}`"));
                    }
                }
                ')' | ']' | '|' => return Err(format!("unexpected `{ch}`")),
                _ if ch.is_alphanumeric() => {
                    let mut word = String::new();
                    while self.pos < self.chars.len() {
                        let current = self.chars[self.pos];
                        if !current.is_alphanumeric() {
                            break;
                        }
                        word.push(current.to_lowercase().next().unwrap_or(current));
                        self.pos += 1;
                    }
                    if !word.is_empty() {
                        parts.push(Part::Literal(word));
                    }
                }
                _ => {
                    self.pos += 1;
                }
            }
        }
        Ok(parts)
    }
}

fn match_seq(
    parts: &[Part],
    tokens: &[Token],
    pos: usize,
    captures: &BTreeMap<String, Value>,
) -> Vec<(usize, BTreeMap<String, Value>)> {
    let mut out = Vec::new();
    match_seq_into(parts, tokens, pos, captures, &mut out);
    out
}

fn match_seq_into(
    parts: &[Part],
    tokens: &[Token],
    pos: usize,
    captures: &BTreeMap<String, Value>,
    out: &mut Vec<(usize, BTreeMap<String, Value>)>,
) {
    let Some((first, rest)) = parts.split_first() else {
        out.push((pos, captures.clone()));
        return;
    };
    match first {
        Part::Literal(literal) => {
            if tokens.get(pos).map(|token| token.text.as_str()) == Some(literal.as_str()) {
                match_seq_into(rest, tokens, pos + 1, captures, out);
            }
        }
        Part::Alt { branches, .. } => {
            for branch in branches {
                for (branch_pos, branch_captures) in match_seq(branch, tokens, pos, captures) {
                    match_seq_into(rest, tokens, branch_pos, &branch_captures, out);
                }
            }
        }
        Part::Optional(inner) => {
            for (inner_pos, inner_captures) in match_seq(inner, tokens, pos, captures) {
                match_seq_into(rest, tokens, inner_pos, &inner_captures, out);
            }
            match_seq_into(rest, tokens, pos, captures, out);
        }
        Part::Slot { name, kind } => match_slot(name, *kind, rest, tokens, pos, captures, out),
    }
}

pub(crate) fn slot_match_options(
    kind: SlotKind,
    tokens: &[Token],
    pos: usize,
) -> Vec<(usize, Value)> {
    let mut out = Vec::new();
    match kind {
        SlotKind::Word => {
            if let Some(token) = tokens.get(pos) {
                out.push((pos + 1, Value::String(token.raw.clone())));
            }
        }
        SlotKind::Number => {
            if let Some(token) = tokens.get(pos) {
                if let Some(number) = parse_number(&token.text) {
                    out.push((pos + 1, json!(number)));
                }
            }
        }
        SlotKind::Duration => {
            let max_end = tokens.len().min(pos + 8);
            for end in (pos + 1..=max_end).rev() {
                let texts: Vec<&str> = tokens[pos..end].iter().map(|t| t.text.as_str()).collect();
                if let Some(seconds) = parse_duration_tokens(&texts) {
                    out.push((end, json!({ "seconds": seconds })));
                }
            }
        }
        SlotKind::Rest => {
            for end in (pos + 1..=tokens.len()).rev() {
                let text = tokens[pos..end]
                    .iter()
                    .map(|token| token.raw.clone())
                    .collect::<Vec<_>>()
                    .join(" ");
                if !text.is_empty() {
                    out.push((end, Value::String(strip_wrapping_quotes(&text))));
                }
            }
        }
        SlotKind::Digits => {
            if let Some(token) = tokens.get(pos) {
                if !token.text.is_empty() && token.text.chars().all(|ch| ch.is_ascii_digit()) {
                    out.push((pos + 1, Value::String(token.raw.clone())));
                }
            }
        }
        SlotKind::Date | SlotKind::Clock | SlotKind::TimeOffset => {
            let max_end = tokens.len().min(pos + 10);
            for end in (pos + 1..=max_end).rev() {
                let texts: Vec<&str> = tokens[pos..end].iter().map(|t| t.text.as_str()).collect();
                if let Some(capture) = typed_slot_capture(kind, &texts) {
                    out.push((end, capture));
                }
            }
        }
    }
    out
}

fn match_slot(
    name: &str,
    kind: SlotKind,
    rest: &[Part],
    tokens: &[Token],
    pos: usize,
    captures: &BTreeMap<String, Value>,
    out: &mut Vec<(usize, BTreeMap<String, Value>)>,
) {
    for (end, capture) in slot_match_options(kind, tokens, pos) {
        let mut next = captures.clone();
        next.insert(name.to_string(), capture);
        match_seq_into(rest, tokens, end, &next, out);
    }
}

fn typed_slot_capture(kind: SlotKind, texts: &[&str]) -> Option<Value> {
    match kind {
        SlotKind::Date => {
            let (days, months, years) = datetime::parse_date_delta_tokens(texts)?;
            Some(json!({
                "days": days,
                "months": months,
                "years": years
            }))
        }
        SlotKind::Clock => {
            let (hour, minute, period) = datetime::parse_clock_tokens(texts)?;
            Some(json!({
                "hour": hour,
                "minute": minute,
                "second": 0,
                "period": period.unwrap_or("")
            }))
        }
        SlotKind::TimeOffset => {
            let seconds = datetime::parse_time_offset_tokens(texts)?;
            Some(json!({ "seconds": seconds }))
        }
        _ => None,
    }
}

fn strip_wrapping_quotes(text: &str) -> String {
    let trimmed = text.trim();
    let pairs = [('"', '"'), ('«', '»'), ('“', '”'), ('\'', '\'')];
    for (open, close) in pairs {
        if let Some(rest) = trimmed
            .strip_prefix(open)
            .and_then(|r| r.strip_suffix(close))
        {
            return rest.trim().to_string();
        }
    }
    trimmed.to_string()
}

pub fn parse_number(token: &str) -> Option<u64> {
    if token.is_empty() {
        return None;
    }
    if token.chars().all(|c| c.is_ascii_digit()) {
        return token.parse::<u64>().ok();
    }
    let value = match token {
        "zero" => 0,
        "one" | "a" | "an" => 1,
        "two" => 2,
        "three" => 3,
        "four" => 4,
        "five" => 5,
        "six" => 6,
        "seven" => 7,
        "eight" => 8,
        "nine" => 9,
        "ten" => 10,
        "eleven" => 11,
        "twelve" => 12,
        "thirteen" => 13,
        "fourteen" => 14,
        "fifteen" => 15,
        "sixteen" => 16,
        "seventeen" => 17,
        "eighteen" => 18,
        "nineteen" => 19,
        "twenty" => 20,
        "thirty" => 30,
        "forty" => 40,
        "fifty" => 50,
        "sixty" => 60,
        "to" | "too" => 2,
        "for" | "fore" => 4,
        "ate" => 8,
        "won" => 1,
        _ => return None,
    };
    Some(value)
}

fn parse_duration_tokens(tokens: &[&str]) -> Option<u64> {
    if tokens.is_empty() {
        return None;
    }
    let mut index = 0;
    let mut total = 0u64;
    let mut components = 0;
    while index < tokens.len() {
        if tokens[index] == "and" {
            if components == 0 {
                return None;
            }
            index += 1;
            if index >= tokens.len() {
                return None;
            }
            continue;
        }
        let (seconds, consumed) = parse_duration_component(&tokens[index..])?;
        total = total.saturating_add(seconds);
        components += 1;
        index += consumed;
    }
    if components == 0 || total == 0 {
        None
    } else {
        Some(total)
    }
}

fn parse_duration_component(tokens: &[&str]) -> Option<(u64, usize)> {
    let first = *tokens.first()?;
    if let Some(seconds) = parse_compact_unit(first) {
        return Some((seconds, 1));
    }
    if first == "half" || first == "quarter" {
        let divisor = if first == "half" { 2 } else { 4 };
        if tokens.len() >= 3 && matches!(tokens[1], "a" | "an") {
            if let Some(mult) = unit_multiplier(tokens[2]) {
                return Some((mult / divisor, 3));
            }
        }
        if tokens.len() >= 2 {
            if let Some(mult) = unit_multiplier(tokens[1]) {
                return Some((mult / divisor, 2));
            }
        }
        return None;
    }
    if let Some(number) = parse_number(first) {
        if let Some(unit) = tokens.get(1) {
            if let Some(mult) = unit_multiplier(unit) {
                return Some((number.saturating_mul(mult), 2));
            }
        }
        return None;
    }
    // A bare unit means one unit: "wake me up after hour".
    if let Some(mult) = unit_multiplier(first) {
        return Some((mult, 1));
    }
    None
}

fn parse_compact_unit(token: &str) -> Option<u64> {
    let digits_end = token
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(token.len());
    if digits_end == 0 || digits_end == token.len() {
        return None;
    }
    let number = token[..digits_end].parse::<u64>().ok()?;
    let mult = unit_multiplier(&token[digits_end..])?;
    Some(number.saturating_mul(mult))
}

fn unit_multiplier(unit: &str) -> Option<u64> {
    match unit {
        "s" | "sec" | "secs" | "second" | "seconds" => Some(1),
        "m" | "min" | "mins" | "minute" | "minutes" => Some(60),
        "h" | "hr" | "hrs" | "hour" | "hours" => Some(3600),
        "day" | "days" => Some(86_400),
        _ => None,
    }
}

pub fn render_arguments(
    mapping: &BTreeMap<String, String>,
    captures: &BTreeMap<String, Value>,
) -> Result<BTreeMap<String, Value>, String> {
    let mut out = BTreeMap::new();
    for (key, template) in mapping {
        out.insert(key.clone(), render_value_template(template, captures)?);
    }
    Ok(out)
}

fn render_value_template(template: &str, root: &BTreeMap<String, Value>) -> Result<Value, String> {
    let trimmed = template.trim();
    if trimmed.starts_with('{')
        && trimmed.ends_with('}')
        && !trimmed[1..trimmed.len() - 1].contains('{')
    {
        let expr = &trimmed[1..trimmed.len() - 1];
        let (path, default) = expr.split_once('|').unwrap_or((expr, ""));
        if let Some(value) = lookup_path(root, path) {
            return Ok(value.clone());
        }
        if expr.contains('|') {
            return Ok(Value::String(default.to_string()));
        }
        return Err(format!("missing capture in `{template}`"));
    }
    Ok(Value::String(render_string_with(template, |expr| {
        lookup_path(root, expr).map(stringify_value)
    })))
}

pub fn render_reply(template: &str, data: &Value) -> String {
    let mut root = BTreeMap::new();
    root.insert("result".to_string(), data.clone());
    render_string_with(template, |expr| {
        lookup_path(&root, expr).map(stringify_value)
    })
}

fn lookup_path<'a>(root: &'a BTreeMap<String, Value>, path: &str) -> Option<&'a Value> {
    let mut segments = path.trim().split('.');
    let first = segments.next()?;
    let mut current = root.get(first)?;
    for segment in segments {
        current = current.get(segment)?;
    }
    Some(current)
}

fn render_string_with<F>(template: &str, mut resolve: F) -> String
where
    F: FnMut(&str) -> Option<String>,
{
    let mut out = String::new();
    let chars: Vec<char> = template.chars().collect();
    let mut index = 0;
    while index < chars.len() {
        if chars[index] == '{' {
            if let Some(close) = chars[index + 1..].iter().position(|c| *c == '}') {
                let end = index + 1 + close;
                let expr: String = chars[index + 1..end].iter().collect();
                let (path, default) = expr.split_once('|').unwrap_or((&expr, ""));
                let value = resolve(path).unwrap_or_else(|| default.to_string());
                out.push_str(&value);
                index = end + 1;
                continue;
            }
        }
        out.push(chars[index]);
        index += 1;
    }
    out
}

fn stringify_value(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Null => String::new(),
        Value::Number(number) => number.to_string(),
        Value::Bool(flag) => flag.to_string(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command(name: &str, action: &str, patterns: &[&str]) -> CommandRule {
        CommandRule {
            name: name.to_string(),
            action: action.to_string(),
            patterns: patterns.iter().map(|p| p.to_string()).collect(),
            arguments: BTreeMap::new(),
            reply: None,
            condition: None,
            else_branch: None,
        }
    }

    fn compile(patterns: &[&str]) -> Vec<CompiledRule> {
        compile_pack(
            "test",
            &RulePack {
                commands: vec![command("cmd", "act", patterns)],
                ..RulePack::default()
            },
        )
        .unwrap()
    }

    #[test]
    fn matches_optional_alternatives_and_captures() {
        let rules = compile(&["(write|create) [a|the] note [to|about] {body:rest}"]);
        let matched = find_match(&rules, "write a note to buy the bread in the shop.").unwrap();
        assert_eq!(matched.action, "act");
        assert_eq!(
            matched.captures.get("body"),
            Some(&Value::String("buy the bread in the shop".into()))
        );
    }

    #[test]
    fn duration_and_number_slots() {
        let rules = compile(&["set [a] timer for {duration:duration} [to {title:rest}]"]);
        let matched = find_match(&rules, "set a timer for half an hour to boil water").unwrap();
        assert_eq!(matched.captures["duration"]["seconds"], 1800);
        assert_eq!(matched.captures["title"], "boil water");
        let matched = find_match(&rules, "set a timer for 5 seconds").unwrap();
        assert_eq!(matched.captures["duration"]["seconds"], 5);
        let compact = compile(&["timer {seconds:number} {title:rest}"]);
        let matched = find_match(&compact, "timer 300 Tea break").unwrap();
        assert_eq!(matched.captures["seconds"], 300);
    }

    #[test]
    fn prefers_more_specific_pattern() {
        let rules = compile_pack(
            "test",
            &RulePack {
                commands: vec![
                    command("generic", "generic_action", &["note {body:rest}"]),
                    command("get", "get_action", &["note get {id:rest}"]),
                ],
                ..RulePack::default()
            },
        )
        .unwrap();
        let matched = find_match(&rules, "note get 42").unwrap();
        assert_eq!(matched.action, "get_action");
    }

    #[test]
    fn rest_slot_can_capture_before_following_anchors() {
        let rules = compile(&[
            "(add|append) {body:rest} (to|into) [a|an|the] note {id:rest}",
            "(extend|append) [a|an|the] (last|latest) note with {body:rest}",
        ]);
        let matched = find_match(&rules, "add buy milk to note 42").unwrap();
        assert!(!matched.approximate);
        assert_eq!(matched.captures["body"], Value::String("buy milk".into()));
        assert_eq!(matched.captures["id"], Value::String("42".into()));

        let extended = find_match(&rules, "extend an last node with more milk").unwrap();
        assert!(extended.approximate);
        assert_eq!(extended.captures["body"], Value::String("more milk".into()));
    }

    #[test]
    fn fuzzy_matches_fillers_typos_and_plural_forms() {
        let rules = compile(&[
            "read [me] [the|my] (last|latest) note",
            "(write|create) [a] note [to] {body:rest}",
        ]);
        for input in [
            "please read the last note",
            "read my last note please",
            "read the latest notes",
        ] {
            let matched = find_match(&rules, input)
                .unwrap_or_else(|| panic!("expected approximate match for `{input}`"));
            assert!(matched.approximate, "`{input}` should be approximate");
            assert!(matched.confidence >= FUZZY_MIN_CONFIDENCE);
        }
        let typo = find_match(&rules, "create a note to buy bred").unwrap();
        assert_eq!(typo.captures["body"], Value::String("buy bred".into()));
        assert!(literal_similarity("to", "do").is_some());
    }

    #[test]
    fn fuzzy_rejects_unrelated_sentences() {
        let rules = compile(&[
            "notes",
            "read [me] [the] note",
            "note {body:rest}",
            "set [a] timer for {duration:duration} [to {title:rest}]",
        ]);
        for input in [
            "send this to Alice",
            "my calendar is broken",
            "the weather looks nice today",
        ] {
            assert!(
                find_match(&rules, input).is_none(),
                "`{input}` should not match any rule"
            );
        }
        assert!(find_match(&rules, "not something").is_none());
    }

    #[test]
    fn lexicons_and_macros_expand_and_validate() {
        let pack = RulePack {
            lexicons: BTreeMap::from([
                (
                    "verb".to_string(),
                    vec!["add".to_string(), "append".to_string()],
                ),
                (
                    "article".to_string(),
                    vec!["the".to_string(), "a".to_string()],
                ),
            ]),
            macros: BTreeMap::from([("target".to_string(), "[@article] last note".to_string())]),
            commands: vec![command("cmd", "act", &["@verb milk to @target"])],
            ..RulePack::default()
        };
        let rules = compile_pack("test", &pack).unwrap();
        let matched = find_match(&rules, "append milk to the last note").unwrap();
        assert_eq!(matched.action, "act");

        let undefined = RulePack {
            commands: vec![command("bad", "act", &["@missing thing"])],
            ..RulePack::default()
        };
        let error = compile_pack("test", &undefined).unwrap_err();
        assert!(
            error.contains("unknown macro or lexicon `@missing`"),
            "{error}"
        );

        let cyclic = RulePack {
            macros: BTreeMap::from([
                ("a".to_string(), "@b".to_string()),
                ("b".to_string(), "@a".to_string()),
            ]),
            commands: vec![command("bad", "act", &["@a"])],
            ..RulePack::default()
        };
        let error = compile_pack("test", &cyclic).unwrap_err();
        assert!(
            error.contains("recursive macro/lexicon reference"),
            "{error}"
        );

        let empty = RulePack {
            lexicons: BTreeMap::from([("empty".to_string(), Vec::new())]),
            commands: vec![command("bad", "act", &["@empty"])],
            ..RulePack::default()
        };
        let error = compile_pack("test", &empty).unwrap_err();
        assert!(error.contains("lexicon `@empty` is empty"), "{error}");
    }

    #[test]
    fn typed_date_clock_and_time_offset_slots() {
        let rules = compile_pack(
            "test",
            &RulePack {
                commands: vec![
                    command("date_typed", "date_typed", &["what date {when:date}"]),
                    command("date_raw", "date_raw", &["what date {when:rest}"]),
                    command("alarm", "alarm", &["wake me up {when:clock}"]),
                    command("time", "time", &["what time {when:time_offset}"]),
                ],
                ..RulePack::default()
            },
        )
        .unwrap();
        let matched = find_match(&rules, "what date in two weeks").unwrap();
        assert_eq!(matched.action, "date_typed");
        assert_eq!(matched.captures["when"]["days"], 14);
        let raw = find_match(&rules, "what date banana banana").unwrap();
        assert_eq!(raw.action, "date_raw");
        let alarm = find_match(&rules, "wake me up 6 in evening").unwrap();
        assert_eq!(alarm.action, "alarm");
        assert_eq!(alarm.captures["when"]["hour"], 6);
        assert_eq!(alarm.captures["when"]["minute"], 0);
        assert_eq!(alarm.captures["when"]["period"], "pm");
        let time = find_match(&rules, "what time 30 minutes ago").unwrap();
        assert_eq!(time.action, "time");
        assert_eq!(time.captures["when"]["seconds"], -1800);
    }
}
