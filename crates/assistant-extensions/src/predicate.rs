//! Conditional guard predicates and definitions for natural-language rules.
//!
//! Condition syntax:
//! - `all(cond1, cond2, ...)`, `any(cond1, cond2, ...)`, `not(cond)`
//! - predicate calls: `name(arg1, arg2, ...)`
//! - values: strings, numbers, booleans, capture/definition refs `$name` or
//!   `$name.field`; `$name` resolves from captures first, then `[is]` definitions.
//!
//! Conditions are evaluated after a template match captures its slots.

use std::collections::BTreeMap;

use serde::Serialize;
use serde_json::Value;

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ValueExpr {
    Literal {
        value: Value,
    },
    Ref {
        path: Vec<String>,
    },
    Call {
        name: String,
        arguments: Vec<ValueExpr>,
    },
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PredicateExpr {
    All {
        conditions: Vec<PredicateExpr>,
    },
    Any {
        conditions: Vec<PredicateExpr>,
    },
    Not {
        condition: Box<PredicateExpr>,
    },
    Call {
        name: String,
        arguments: Vec<ValueExpr>,
    },
    Value {
        value: ValueExpr,
    },
}

pub trait PredicateProvider {
    fn call(&self, name: &str, arguments: &[Value]) -> Result<Value, String>;
}

/// Default host predicate set useful for tests/tooling: `fact`, comparisons,
/// containment and null/empty checks. Hosts can implement `PredicateProvider`
/// for domain predicates such as `file_exists`, `note_exists`, `timer_active`.
#[derive(Debug, Clone, Default)]
pub struct BuiltinProvider {
    pub facts: BTreeMap<String, Value>,
}

impl BuiltinProvider {
    pub fn with_fact(mut self, name: impl Into<String>, value: Value) -> Self {
        self.facts.insert(name.into(), value);
        self
    }
}

impl PredicateProvider for BuiltinProvider {
    fn call(&self, name: &str, arguments: &[Value]) -> Result<Value, String> {
        let arg = |index: usize| -> Result<&Value, String> {
            arguments
                .get(index)
                .ok_or_else(|| format!("predicate `{name}` needs argument {}", index + 1))
        };
        let boolean = |value: bool| Ok(Value::Bool(value));
        match name {
            "fact" => {
                ensure_arity(name, arguments, 1)?;
                let key = arg(0)?
                    .as_str()
                    .ok_or_else(|| "predicate `fact` argument 1 must be a string".to_string())?;
                Ok(self.facts.get(key).cloned().unwrap_or(Value::Null))
            }
            "equals" | "equal" => {
                ensure_arity(name, arguments, 2)?;
                boolean(arg(0)? == arg(1)?)
            }
            "not_equals" => {
                ensure_arity(name, arguments, 2)?;
                boolean(arg(0)? != arg(1)?)
            }
            "greater" | "gt" => compare_numbers(name, arguments, |a, b| a > b),
            "greater_or_equal" | "gte" => compare_numbers(name, arguments, |a, b| a >= b),
            "less" | "lt" => compare_numbers(name, arguments, |a, b| a < b),
            "less_or_equal" | "lte" => compare_numbers(name, arguments, |a, b| a <= b),
            "contains" => {
                ensure_arity(name, arguments, 2)?;
                let haystack = arg(0)?;
                let needle = arg(1)?;
                let result = match (haystack, needle) {
                    (Value::String(text), Value::String(part)) => text.contains(part),
                    (Value::Array(items), value) => items.contains(value),
                    (Value::Object(map), Value::String(key)) => map.contains_key(key),
                    _ => false,
                };
                boolean(result)
            }
            "exists" | "is_present" => {
                ensure_arity(name, arguments, 1)?;
                boolean(!arg(0)?.is_null())
            }
            "is_null" => {
                ensure_arity(name, arguments, 1)?;
                boolean(arg(0)?.is_null())
            }
            "is_empty" => {
                ensure_arity(name, arguments, 1)?;
                let empty = match arg(0)? {
                    Value::Null => true,
                    Value::String(text) => text.is_empty(),
                    Value::Array(items) => items.is_empty(),
                    Value::Object(map) => map.is_empty(),
                    _ => false,
                };
                boolean(empty)
            }
            _ => Err(format!("unknown predicate `{name}`")),
        }
    }
}

/// Host provider for the Sailfish Assistant template checker/CLI: built-ins
/// plus the read-only `file_exists(path)` filesystem predicate.
#[derive(Debug, Clone, Default)]
pub struct HostPredicateProvider {
    pub builtin: BuiltinProvider,
}

impl HostPredicateProvider {
    pub fn with_fact(mut self, name: impl Into<String>, value: Value) -> Self {
        self.builtin.facts.insert(name.into(), value);
        self
    }
}

impl PredicateProvider for HostPredicateProvider {
    fn call(&self, name: &str, arguments: &[Value]) -> Result<Value, String> {
        match name {
            "file_exists" => {
                ensure_arity(name, arguments, 1)?;
                let path = arguments[0].as_str().ok_or_else(|| {
                    "predicate `file_exists` argument 1 must be a string".to_string()
                })?;
                Ok(Value::Bool(std::path::Path::new(path).exists()))
            }
            other => self.builtin.call(other, arguments),
        }
    }
}

fn ensure_arity(name: &str, arguments: &[Value], expected: usize) -> Result<(), String> {
    if arguments.len() != expected {
        Err(format!(
            "predicate `{name}` expects {expected} argument(s), got {}",
            arguments.len()
        ))
    } else {
        Ok(())
    }
}

fn compare_numbers(
    name: &str,
    arguments: &[Value],
    compare: impl Fn(f64, f64) -> bool,
) -> Result<Value, String> {
    ensure_arity(name, arguments, 2)?;
    let left = arguments[0]
        .as_f64()
        .ok_or_else(|| format!("predicate `{name}` argument 1 must be numeric"))?;
    let right = arguments[1]
        .as_f64()
        .ok_or_else(|| format!("predicate `{name}` argument 2 must be numeric"))?;
    Ok(Value::Bool(compare(left, right)))
}

pub fn parse_condition(source: &str) -> Result<PredicateExpr, String> {
    let mut parser = ConditionParser {
        chars: source.chars().collect(),
        pos: 0,
    };
    let condition = parser.parse_condition()?;
    parser.skip_space();
    if parser.pos != parser.chars.len() {
        return Err(format!(
            "unexpected character `{}` in condition `{source}`",
            parser.chars[parser.pos]
        ));
    }
    Ok(condition)
}

pub fn evaluate_condition(
    condition: &PredicateExpr,
    captures: &BTreeMap<String, Value>,
    definitions: &BTreeMap<String, Value>,
    provider: &dyn PredicateProvider,
) -> Result<bool, String> {
    match condition {
        PredicateExpr::All { conditions } => {
            for child in conditions {
                if !evaluate_condition(child, captures, definitions, provider)? {
                    return Ok(false);
                }
            }
            Ok(true)
        }
        PredicateExpr::Any { conditions } => {
            for child in conditions {
                if evaluate_condition(child, captures, definitions, provider)? {
                    return Ok(true);
                }
            }
            Ok(false)
        }
        PredicateExpr::Not { condition } => Ok(!evaluate_condition(
            condition,
            captures,
            definitions,
            provider,
        )?),
        PredicateExpr::Call { name, arguments } => {
            let values = arguments
                .iter()
                .map(|arg| evaluate_value(arg, captures, definitions, provider))
                .collect::<Result<Vec<_>, _>>()?;
            let result = provider.call(name, &values)?;
            result
                .as_bool()
                .ok_or_else(|| format!("predicate `{name}` returned non-boolean value `{result}`"))
        }
        PredicateExpr::Value { value } => {
            let result = evaluate_value(value, captures, definitions, provider)?;
            result
                .as_bool()
                .ok_or_else(|| format!("condition value `{result}` is not a boolean"))
        }
    }
}

pub fn evaluate_value(
    value: &ValueExpr,
    captures: &BTreeMap<String, Value>,
    definitions: &BTreeMap<String, Value>,
    provider: &dyn PredicateProvider,
) -> Result<Value, String> {
    match value {
        ValueExpr::Literal { value } => Ok(value.clone()),
        ValueExpr::Ref { path } => {
            let Some((first, rest)) = path.split_first() else {
                return Ok(Value::Null);
            };
            let mut current = captures
                .get(first)
                .or_else(|| definitions.get(first))
                .cloned()
                .unwrap_or(Value::Null);
            for field in rest {
                current = current.get(field).cloned().unwrap_or(Value::Null);
            }
            Ok(current)
        }
        ValueExpr::Call { name, arguments } => {
            let values = arguments
                .iter()
                .map(|argument| evaluate_value(argument, captures, definitions, provider))
                .collect::<Result<Vec<_>, _>>()?;
            provider.call(name, &values)
        }
    }
}

/// Collect all `$ref` uses as `(root, fields)` pairs.
pub fn collect_refs(condition: &PredicateExpr, out: &mut Vec<(String, Vec<String>)>) {
    match condition {
        PredicateExpr::All { conditions } | PredicateExpr::Any { conditions } => {
            for child in conditions {
                collect_refs(child, out);
            }
        }
        PredicateExpr::Not { condition } => collect_refs(condition, out),
        PredicateExpr::Call { arguments, .. } => {
            for arg in arguments {
                collect_value_refs(arg, out);
            }
        }
        PredicateExpr::Value { value } => collect_value_refs(value, out),
    }
}

fn collect_value_refs(value: &ValueExpr, out: &mut Vec<(String, Vec<String>)>) {
    match value {
        ValueExpr::Literal { .. } => {}
        ValueExpr::Ref { path } => {
            if let Some((first, fields)) = path.split_first() {
                out.push((first.clone(), fields.to_vec()));
            }
        }
        ValueExpr::Call { arguments, .. } => {
            for argument in arguments {
                collect_value_refs(argument, out);
            }
        }
    }
}

struct ConditionParser {
    chars: Vec<char>,
    pos: usize,
}

impl ConditionParser {
    fn skip_space(&mut self) {
        while self.pos < self.chars.len() && self.chars[self.pos].is_whitespace() {
            self.pos += 1;
        }
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn consume(&mut self, expected: char) -> Result<(), String> {
        self.skip_space();
        if self.peek() == Some(expected) {
            self.pos += 1;
            Ok(())
        } else {
            Err(format!(
                "expected `{expected}` at condition position {}",
                self.pos
            ))
        }
    }

    fn try_char(&mut self, expected: char) -> bool {
        self.skip_space();
        if self.peek() == Some(expected) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn parse_condition(&mut self) -> Result<PredicateExpr, String> {
        self.skip_space();
        let start = self.pos;
        if self.peek() == Some('$') {
            let value = self.parse_value()?;
            return Ok(PredicateExpr::Value { value });
        }
        if matches!(
            self.peek(),
            Some('"') | Some('\'') | Some('-') | Some('0'..='9')
        ) {
            let value = self.parse_value()?;
            return Ok(PredicateExpr::Value { value });
        }
        let name = self.parse_ident()?;
        if matches!(name.as_str(), "true" | "false" | "null") {
            return Ok(PredicateExpr::Value {
                value: ValueExpr::Literal {
                    value: match name.as_str() {
                        "true" => Value::Bool(true),
                        "false" => Value::Bool(false),
                        _ => Value::Null,
                    },
                },
            });
        }
        self.skip_space();
        if self.peek() != Some('(') {
            return Err(format!(
                "expected `(` after condition identifier `{name}` at position {start}"
            ));
        }
        self.consume('(')?;
        match name.as_str() {
            "all" => {
                let mut conditions = Vec::new();
                if !self.try_char(')') {
                    loop {
                        conditions.push(self.parse_condition()?);
                        if self.try_char(')') {
                            break;
                        }
                        self.consume(',')?;
                    }
                }
                if conditions.is_empty() {
                    return Err("`all()` needs at least one condition".to_string());
                }
                Ok(PredicateExpr::All { conditions })
            }
            "any" => {
                let mut conditions = Vec::new();
                if !self.try_char(')') {
                    loop {
                        conditions.push(self.parse_condition()?);
                        if self.try_char(')') {
                            break;
                        }
                        self.consume(',')?;
                    }
                }
                if conditions.is_empty() {
                    return Err("`any()` needs at least one condition".to_string());
                }
                Ok(PredicateExpr::Any { conditions })
            }
            "not" => {
                let condition = self.parse_condition()?;
                self.consume(')')?;
                Ok(PredicateExpr::Not {
                    condition: Box::new(condition),
                })
            }
            _ => {
                let mut arguments = Vec::new();
                if !self.try_char(')') {
                    loop {
                        arguments.push(self.parse_value()?);
                        if self.try_char(')') {
                            break;
                        }
                        self.consume(',')?;
                    }
                }
                Ok(PredicateExpr::Call { name, arguments })
            }
        }
    }

    fn parse_value(&mut self) -> Result<ValueExpr, String> {
        self.skip_space();
        match self.peek() {
            Some('$') => {
                self.pos += 1;
                let root = self.parse_ident()?;
                let mut path = vec![root];
                loop {
                    let saved = self.pos;
                    self.skip_space();
                    if self.peek() == Some('.') {
                        self.pos += 1;
                        path.push(self.parse_ident()?);
                    } else {
                        self.pos = saved;
                        break;
                    }
                }
                Ok(ValueExpr::Ref { path })
            }
            Some('"') | Some('\'') => {
                let quote = self.peek().unwrap();
                self.pos += 1;
                let mut text = String::new();
                while let Some(ch) = self.peek() {
                    self.pos += 1;
                    if ch == quote {
                        return Ok(ValueExpr::Literal {
                            value: Value::String(text),
                        });
                    }
                    if ch == '\\' {
                        let Some(escaped) = self.peek() else {
                            return Err("unterminated string escape".to_string());
                        };
                        self.pos += 1;
                        match escaped {
                            'n' => text.push('\n'),
                            't' => text.push('\t'),
                            'r' => text.push('\r'),
                            '\\' => text.push('\\'),
                            '"' => text.push('"'),
                            '\'' => text.push('\''),
                            other => {
                                text.push('\\');
                                text.push(other);
                            }
                        }
                    } else {
                        text.push(ch);
                    }
                }
                Err("unterminated string literal".to_string())
            }
            Some('0'..='9') | Some('-') => {
                let start = self.pos;
                if self.peek() == Some('-') {
                    self.pos += 1;
                }
                let mut float = false;
                while let Some(ch) = self.peek() {
                    if ch.is_ascii_digit() {
                        self.pos += 1;
                    } else if ch == '.' || ch == 'e' || ch == 'E' || ch == '+' || ch == '-' {
                        float = true;
                        self.pos += 1;
                    } else {
                        break;
                    }
                }
                let token: String = self.chars[start..self.pos].iter().collect();
                if float {
                    let value = token
                        .parse::<f64>()
                        .map_err(|_| format!("invalid number `{token}`"))?;
                    let number = serde_json::Number::from_f64(value)
                        .ok_or_else(|| format!("invalid number `{token}`"))?;
                    Ok(ValueExpr::Literal {
                        value: Value::Number(number),
                    })
                } else {
                    let value = token
                        .parse::<i64>()
                        .map_err(|_| format!("invalid number `{token}`"))?;
                    Ok(ValueExpr::Literal {
                        value: Value::Number(value.into()),
                    })
                }
            }
            _ => {
                let ident = self.parse_ident()?;
                match ident.as_str() {
                    "true" => Ok(ValueExpr::Literal {
                        value: Value::Bool(true),
                    }),
                    "false" => Ok(ValueExpr::Literal {
                        value: Value::Bool(false),
                    }),
                    "null" => Ok(ValueExpr::Literal { value: Value::Null }),
                    _ => {
                        self.skip_space();
                        if self.peek() == Some('(') {
                            self.consume('(')?;
                            let mut arguments = Vec::new();
                            if !self.try_char(')') {
                                loop {
                                    arguments.push(self.parse_value()?);
                                    if self.try_char(')') {
                                        break;
                                    }
                                    self.consume(',')?;
                                }
                            }
                            Ok(ValueExpr::Call {
                                name: ident,
                                arguments,
                            })
                        } else {
                            Err(format!(
                                "bare identifier `{ident}` in condition value; use `$` for captures/definitions, quote strings, or call a value function"
                            ))
                        }
                    }
                }
            }
        }
    }

    fn parse_ident(&mut self) -> Result<String, String> {
        self.skip_space();
        let start = self.pos;
        while let Some(ch) = self.peek() {
            if ch.is_alphanumeric() || ch == '_' || ch == '-' {
                self.pos += 1;
            } else {
                break;
            }
        }
        if start == self.pos {
            Err(format!(
                "expected identifier at condition position {}",
                self.pos
            ))
        } else {
            Ok(self.chars[start..self.pos].iter().collect())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    struct FileProvider;

    impl PredicateProvider for FileProvider {
        fn call(&self, name: &str, arguments: &[Value]) -> Result<Value, String> {
            match name {
                "file_exists" => {
                    let path = arguments
                        .first()
                        .and_then(Value::as_str)
                        .ok_or_else(|| "file_exists needs path".to_string())?;
                    Ok(Value::Bool(path == "/etc/hosts"))
                }
                other => BuiltinProvider::default().call(other, arguments),
            }
        }
    }

    #[test]
    fn parses_and_evaluates_predicates() {
        let condition = parse_condition("all(file_exists($path), not(is_empty($body)))").unwrap();
        let mut captures = BTreeMap::new();
        captures.insert("path".to_string(), json!("/etc/hosts"));
        captures.insert("body".to_string(), json!("hello"));
        let defs = BTreeMap::new();
        assert!(evaluate_condition(&condition, &captures, &defs, &FileProvider).unwrap());
        captures.insert("path".to_string(), json!("/missing"));
        assert!(!evaluate_condition(&condition, &captures, &defs, &FileProvider).unwrap());
    }

    #[test]
    fn definitions_and_builtin_provider() {
        let condition = parse_condition(r#"all($ready, equals($name, "demo"))"#).unwrap();
        let captures = BTreeMap::new();
        let definitions = BTreeMap::from([
            ("ready".to_string(), json!(true)),
            ("name".to_string(), json!("demo")),
        ]);
        assert!(evaluate_condition(
            &condition,
            &captures,
            &definitions,
            &BuiltinProvider::default()
        )
        .unwrap());
    }

    #[test]
    fn fact_predicate_and_comparisons() {
        let condition = parse_condition(r#"all(fact("count") > 0, 5 > 3)"#);
        assert!(condition.is_err()); // comparisons use predicate functions, not infix
        let condition =
            parse_condition(r#"all(greater(fact("count"), 0), fact("enabled"))"#).unwrap();
        let provider = BuiltinProvider::default()
            .with_fact("count", json!(2))
            .with_fact("enabled", json!(true));
        assert!(
            evaluate_condition(&condition, &BTreeMap::new(), &BTreeMap::new(), &provider).unwrap()
        );
    }
}
