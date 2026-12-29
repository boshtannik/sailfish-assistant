use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RulePack {
    #[serde(default)]
    pub locale: String,
    #[serde(default)]
    pub commands: Vec<CommandRule>,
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
}

#[derive(Debug, Clone)]
pub struct CompiledRule {
    pub command: String,
    pub action: String,
    pub arguments: BTreeMap<String, String>,
    pub reply: Option<String>,
    pub patterns: Vec<CompiledPattern>,
}

#[derive(Debug, Clone)]
pub struct CompiledPattern {
    pub source: String,
    pub parts: Vec<Part>,
    pub score: usize,
}

#[derive(Debug, Clone)]
pub enum Part {
    Literal(String),
    Alt(Vec<Vec<Part>>),
    Optional(Vec<Part>),
    Slot { name: String, kind: SlotKind },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlotKind {
    Word,
    Rest,
    Duration,
    Number,
}

#[derive(Debug, Clone)]
pub struct RuleMatch {
    pub action: String,
    pub arguments: BTreeMap<String, String>,
    pub reply: Option<String>,
    pub captures: BTreeMap<String, Value>,
    pub score: usize,
}

#[derive(Debug, Clone)]
struct Token {
    text: String,
    raw: String,
}

pub fn compile_commands(
    _extension_id: &str,
    commands: &[CommandRule],
) -> Result<Vec<CompiledRule>, String> {
    let mut out = Vec::new();
    for command in commands {
        if command.patterns.is_empty() {
            return Err(format!("command `{}` has no patterns", command.name));
        }
        let mut patterns = Vec::new();
        for source in &command.patterns {
            let (parts, score) = parse_template(source).map_err(|error| {
                format!("command `{}` pattern `{source}`: {error}", command.name)
            })?;
            patterns.push(CompiledPattern {
                source: source.clone(),
                parts,
                score,
            });
        }
        out.push(CompiledRule {
            command: command.name.clone(),
            action: command.action.clone(),
            arguments: command.arguments.clone(),
            reply: command.reply.clone(),
            patterns,
        });
    }
    Ok(out)
}

pub fn find_match(rules: &[CompiledRule], input: &str) -> Option<RuleMatch> {
    let tokens = tokenize(input);
    if tokens.is_empty() {
        return None;
    }
    let mut best: Option<RuleMatch> = None;
    for rule in rules {
        for pattern in &rule.patterns {
            let results = match_seq(&pattern.parts, &tokens, 0, &BTreeMap::new());
            for (end, captures) in results {
                if end != tokens.len() {
                    continue;
                }
                let candidate = RuleMatch {
                    action: rule.action.clone(),
                    arguments: rule.arguments.clone(),
                    reply: rule.reply.clone(),
                    captures,
                    score: pattern.score,
                };
                let replace = match &best {
                    None => true,
                    Some(current) => candidate.score > current.score,
                };
                if replace {
                    best = Some(candidate);
                }
            }
        }
    }
    best
}

fn tokenize(input: &str) -> Vec<Token> {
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

fn parse_template(source: &str) -> Result<(Vec<Part>, usize), String> {
    let mut parser = TemplateParser {
        chars: source.chars().collect(),
        pos: 0,
    };
    let parts = parser.parse_sequence(&[])?;
    parser.skip_space();
    if parser.pos != parser.chars.len() {
        return Err(format!(
            "unexpected character `{}`",
            parser.chars[parser.pos]
        ));
    }
    let score = count_literals(&parts) * 10 + count_slots(&parts) + source.len();
    Ok((parts, score))
}

fn count_literals(parts: &[Part]) -> usize {
    parts
        .iter()
        .map(|part| match part {
            Part::Literal(_) => 1,
            Part::Alt(branches) => branches
                .iter()
                .map(|b| count_literals(b))
                .max()
                .unwrap_or(0),
            Part::Optional(seq) => count_literals(seq),
            Part::Slot { .. } => 0,
        })
        .sum()
}

fn count_slots(parts: &[Part]) -> usize {
    parts
        .iter()
        .map(|part| match part {
            Part::Literal(_) => 0,
            Part::Alt(branches) => branches.iter().map(|b| count_slots(b)).max().unwrap_or(0),
            Part::Optional(seq) => count_slots(seq),
            Part::Slot { .. } => 1,
        })
        .sum()
}

struct TemplateParser {
    chars: Vec<char>,
    pos: usize,
}

impl TemplateParser {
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
                    parts.push(Part::Alt(branches));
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
                        vec![Part::Alt(branches)]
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
                        Some((_name, other)) => return Err(format!("unknown slot type `{other}`")),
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
        Part::Alt(branches) => {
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

fn match_slot(
    name: &str,
    kind: SlotKind,
    rest: &[Part],
    tokens: &[Token],
    pos: usize,
    captures: &BTreeMap<String, Value>,
    out: &mut Vec<(usize, BTreeMap<String, Value>)>,
) {
    match kind {
        SlotKind::Word => {
            if let Some(token) = tokens.get(pos) {
                let mut next = captures.clone();
                next.insert(name.to_string(), Value::String(token.raw.clone()));
                match_seq_into(rest, tokens, pos + 1, &next, out);
            }
        }
        SlotKind::Number => {
            if let Some(token) = tokens.get(pos) {
                if let Some(number) = parse_number(&token.text) {
                    let mut next = captures.clone();
                    next.insert(name.to_string(), json!(number));
                    match_seq_into(rest, tokens, pos + 1, &next, out);
                }
            }
        }
        SlotKind::Duration => {
            let max_end = tokens.len().min(pos + 8);
            for end in (pos + 1..=max_end).rev() {
                let texts: Vec<&str> = tokens[pos..end].iter().map(|t| t.text.as_str()).collect();
                if let Some(seconds) = parse_duration_tokens(&texts) {
                    let mut next = captures.clone();
                    next.insert(name.to_string(), json!({ "seconds": seconds }));
                    match_seq_into(rest, tokens, end, &next, out);
                }
            }
        }
        SlotKind::Rest => {
            if pos < tokens.len() {
                let text = tokens[pos..]
                    .iter()
                    .map(|token| token.raw.clone())
                    .collect::<Vec<_>>()
                    .join(" ");
                if !text.is_empty() {
                    let mut next = captures.clone();
                    next.insert(
                        name.to_string(),
                        Value::String(strip_wrapping_quotes(&text)),
                    );
                    match_seq_into(rest, tokens, tokens.len(), &next, out);
                }
            }
        }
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
    if first == "half" {
        if tokens.len() >= 3 && matches!(tokens[1], "a" | "an") {
            if let Some(mult) = unit_multiplier(tokens[2]) {
                return Some((mult / 2, 3));
            }
        }
        if tokens.len() >= 2 {
            if let Some(mult) = unit_multiplier(tokens[1]) {
                return Some((mult / 2, 2));
            }
        }
        return None;
    }
    let number = parse_number(first)?;
    let unit = *tokens.get(1)?;
    let mult = unit_multiplier(unit)?;
    Some((number.saturating_mul(mult), 2))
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

    fn compile(patterns: &[&str]) -> Vec<CompiledRule> {
        compile_commands(
            "test",
            &[CommandRule {
                name: "cmd".to_string(),
                action: "act".to_string(),
                patterns: patterns.iter().map(|p| p.to_string()).collect(),
                arguments: BTreeMap::new(),
                reply: None,
            }],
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
        let rules = compile_commands(
            "test",
            &[
                CommandRule {
                    name: "generic".into(),
                    action: "generic_action".into(),
                    patterns: vec!["note {body:rest}".into()],
                    arguments: BTreeMap::new(),
                    reply: None,
                },
                CommandRule {
                    name: "get".into(),
                    action: "get_action".into(),
                    patterns: vec!["note get {id:rest}".into()],
                    arguments: BTreeMap::new(),
                    reply: None,
                },
            ],
        )
        .unwrap();
        let matched = find_match(&rules, "note get 42").unwrap();
        assert_eq!(matched.action, "get_action");
    }
}
