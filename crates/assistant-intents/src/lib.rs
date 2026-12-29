//! English-only deterministic command fast path for the initial PoC (D-044/D-045).
//!
//! Recognized timer/note/time/date commands call the real MCP tools through Core
//! and never invoke the LLM. Free-form requests fall through to the selected model.
//! Other languages are intentionally deferred for this PoC.

use assistant_core::ModelAction;
use assistant_plugins::BuiltinTool;
use serde_json::{json, Value};

const FIELD_TITLE: &str = "title";
const FIELD_DURATION_SECONDS: &str = "duration_seconds";
const FIELD_ID: &str = "id";
const FIELD_BODY: &str = "body";
const FIELD_QUERY: &str = "query";

/// Exact local time/date questions answered without a model or tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuickReply {
    Time,
    Date,
}

pub fn quick_reply(text: &str) -> Option<QuickReply> {
    let lower = text.trim().to_lowercase().replace(['-', '–', '—'], " ");
    let normalized = lower.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed = normalized.trim_matches(|c: char| c.is_ascii_punctuation() || c == '…');
    match trimmed {
        "what time is it"
        | "what time is it now"
        | "what's the time"
        | "what is the time"
        | "current time"
        | "time now"
        | "tell me the time"
        | "time" => Some(QuickReply::Time),
        "what date is it"
        | "what's the date"
        | "what is the date"
        | "what's today's date"
        | "today's date"
        | "today date"
        | "current date"
        | "what day is it"
        | "what day is today" => Some(QuickReply::Date),
        _ => None,
    }
}

/// True when the user wants the most recently created note read aloud (no id).
pub fn is_read_last_note(text: &str) -> bool {
    let lower = text.to_lowercase();
    let words: Vec<&str> = lower.split(|c: char| !c.is_alphabetic()).collect();
    let has_word = |word: &str| words.contains(&word);
    let has_note = has_word("note") || has_word("notes");
    if !has_note || is_delete_notes_request(text) {
        return false;
    }
    let has_read = has_word("read")
        || has_word("speak")
        || has_word("say")
        || has_word("play")
        || has_word("show")
        || has_word("open")
        || lower.contains("tell me")
        || lower.contains("what's")
        || lower.contains("what is")
        || lower.contains("give me");
    let has_last = has_word("last") || has_word("latest") || has_word("newest");
    let has_any_digit = text.chars().any(|c| c.is_ascii_digit())
        || [
            "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten",
        ]
        .iter()
        .any(|word| has_word(word));
    has_read && (has_last || !has_any_digit)
}

/// True when the user asks to delete/remove one or more notes.
pub fn is_delete_notes_request(text: &str) -> bool {
    let lower = text.to_lowercase();
    if !lower.contains("note") {
        return false;
    }
    ["delete", "remove", "erase", "clear"]
        .iter()
        .any(|word| lower.contains(word))
}

/// Parse an unambiguous English command into a tool call.
pub fn parse(text: &str) -> Option<ModelAction> {
    let raw = text.trim();
    if raw.is_empty() {
        return None;
    }
    let lower = raw.to_lowercase();
    let trimmed = lower.trim();

    if let Some(action) = parse_compact_notes(raw, trimmed) {
        return Some(action);
    }
    if let Some(action) = parse_compact_timer(raw, trimmed) {
        return Some(action);
    }

    if matches!(
        trimmed,
        "timers" | "list timers" | "show timers" | "my timers"
    ) {
        return Some(call(BuiltinTool::TimersList, json!({})));
    }
    if matches!(trimmed, "help timers" | "timer help") {
        return Some(call(BuiltinTool::TimersHelp, json!({})));
    }
    if let Some(rest) = rest_after_phrase(raw, trimmed, &["timer cancel", "cancel timer"]) {
        let id = trim_id(rest);
        if !id.is_empty() {
            return Some(call(BuiltinTool::TimersCancel, json!({ FIELD_ID: id })));
        }
    }
    if let Some(rest) =
        rest_after_phrase(raw, trimmed, &["timer get", "show timer", "timer status"])
    {
        let id = trim_id(rest);
        if !id.is_empty() {
            return Some(call(BuiltinTool::TimersGet, json!({ FIELD_ID: id })));
        }
    }

    if matches!(trimmed, "notes" | "list notes" | "show notes" | "my notes") {
        return Some(call(BuiltinTool::NotesList, json!({})));
    }
    if matches!(trimmed, "help notes" | "notes help") {
        return Some(call(BuiltinTool::NotesHelp, json!({})));
    }
    if let Some(rest) = rest_after_phrase(raw, trimmed, &["notes search", "search notes"]) {
        let query = rest.trim();
        if !query.is_empty() {
            return Some(call(
                BuiltinTool::NotesSearch,
                json!({ FIELD_QUERY: query }),
            ));
        }
    }
    if let Some(rest) = rest_after_phrase(raw, trimmed, &["note get", "show note"]) {
        let id = trim_id(rest);
        if !id.is_empty() {
            return Some(call(BuiltinTool::NotesGet, json!({ FIELD_ID: id })));
        }
    }
    if let Some(rest) = rest_after_phrase(
        raw,
        trimmed,
        &[
            "note new",
            "create a note",
            "create the note",
            "create note",
            "new note",
            "write a note",
            "write the note",
            "write note",
            "make a note",
            "make note",
            "save a note",
            "save note",
            "add a note",
            "add note",
            "take a note",
            "take note",
            "remember",
            "note",
        ],
    ) {
        let body = rest
            .trim()
            .trim_matches(|c: char| c == ':' || c == '—' || c == '-' || c == ',')
            .trim();
        let body = body
            .strip_prefix("to ")
            .or_else(|| body.strip_prefix("about "))
            .or_else(|| body.strip_prefix("that "))
            .unwrap_or(body)
            .trim();
        let body = clean_note_body(body);
        if !body.is_empty() {
            return Some(call(BuiltinTool::NotesCreate, json!({ FIELD_BODY: body })));
        }
    }
    if let Some(rest) = rest_after_phrase(raw, trimmed, &["note append", "append to note"]) {
        if let Some((id, body)) = split_append(rest) {
            return Some(call(
                BuiltinTool::NotesAppend,
                json!({ FIELD_ID: id, FIELD_BODY: body }),
            ));
        }
    }

    if let Some((duration_seconds, title_end)) = parse_duration(&lower) {
        if is_timer_request(trimmed) {
            let title = extract_title(raw, title_end);
            return Some(call(
                BuiltinTool::TimersCreate,
                json!({
                    FIELD_TITLE: title,
                    FIELD_DURATION_SECONDS: duration_seconds
                }),
            ));
        }
    }

    None
}

fn parse_compact_timer(raw: &str, lower: &str) -> Option<ModelAction> {
    if !lower.starts_with("timer ") {
        return None;
    }
    let rest_raw = raw[6..].trim();
    let mut parts = rest_raw.splitn(2, char::is_whitespace);
    let seconds = parts.next()?.parse::<u64>().ok()?;
    let title = parts.next().unwrap_or("").trim();
    if title.is_empty() {
        return None;
    }
    Some(call(
        BuiltinTool::TimersCreate,
        json!({ FIELD_TITLE: title, FIELD_DURATION_SECONDS: seconds }),
    ))
}

fn parse_compact_notes(raw: &str, lower: &str) -> Option<ModelAction> {
    if let Some(rest) = raw.get(12..) {
        if lower.starts_with("notes search ") {
            let query = rest.trim();
            if !query.is_empty() {
                return Some(call(
                    BuiltinTool::NotesSearch,
                    json!({ FIELD_QUERY: query }),
                ));
            }
        }
    }
    if let Some(rest) = raw.get(9..) {
        if lower.starts_with("note new ") {
            let body = clean_note_body(rest.trim());
            if !body.is_empty() {
                return Some(call(BuiltinTool::NotesCreate, json!({ FIELD_BODY: body })));
            }
        }
    }
    if lower.starts_with("note append ") {
        if let Some((id, body)) = split_append(&raw[12..]) {
            return Some(call(
                BuiltinTool::NotesAppend,
                json!({ FIELD_ID: id, FIELD_BODY: body }),
            ));
        }
    }
    if let Some(rest) = raw.get(9..) {
        if lower.starts_with("note get ") {
            let id = rest.trim();
            if !id.is_empty() {
                return Some(call(BuiltinTool::NotesGet, json!({ FIELD_ID: id })));
            }
        }
    }
    None
}

fn split_append(rest: &str) -> Option<(String, String)> {
    let (id, body) = rest.split_once('|')?;
    let id = id.trim();
    let body = body.trim();
    if id.is_empty() || body.is_empty() {
        return None;
    }
    Some((id.to_string(), body.to_string()))
}

fn trim_id(rest: &str) -> String {
    rest.trim()
        .trim_matches(|c: char| matches!(c, '.' | ',' | '!' | '?' | ';'))
        .trim_start_matches('#')
        .trim()
        .to_string()
}

/// Return the original-text remainder after a leading command phrase.
fn rest_after_phrase<'a>(raw: &'a str, lower: &str, phrases: &[&str]) -> Option<&'a str> {
    for phrase in phrases {
        if !lower.starts_with(phrase) {
            continue;
        }
        let tail = &lower[phrase.len()..];
        if let Some(first) = tail.chars().next() {
            if !(first.is_whitespace() || matches!(first, ':' | '—' | '-' | ',' | '.')) {
                continue;
            }
        }
        let rest = &raw[phrase.len()..];
        return Some(rest.trim_start_matches(|c: char| {
            c.is_whitespace() || matches!(c, ':' | '—' | '-' | ',')
        }));
    }
    None
}

fn is_timer_request(trimmed: &str) -> bool {
    trimmed.contains("timer")
        || trimmed.starts_with("remind")
        || trimmed.starts_with("set a timer")
        || trimmed.starts_with("set timer")
}

/// Parse a duration expression, returning seconds and the byte position in the
/// normalized text just after the last consumed duration token.
fn parse_duration(lower: &str) -> Option<(u64, usize)> {
    let mut total: u64 = 0;
    let mut last_end: usize = 0;
    let mut found = false;

    let mut spans = Vec::new();
    let bytes = lower.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let start = i;
        while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if start < i {
            spans.push((&lower[start..i], start, i));
        }
    }

    let mut idx = 0;
    while idx < spans.len() {
        let (raw_token, _start, end) = spans[idx];
        let token =
            raw_token.trim_matches(|c: char| c.is_ascii_punctuation() && c != ':' && c != '-');
        if let Some(seconds) = parse_compact_unit(token) {
            total = total.saturating_add(seconds);
            last_end = end;
            found = true;
            idx += 1;
            continue;
        }
        let number = parse_number(token).or(matches!(token, "a" | "an" | "half").then_some(1));
        let Some(number) = number else {
            idx += 1;
            continue;
        };
        if idx + 1 < spans.len() {
            let (next_raw, _next_start, next_end) = spans[idx + 1];
            let next = next_raw.trim_matches(|c: char| c.is_ascii_punctuation());
            if token == "half" && matches!(next, "an" | "a") && idx + 2 < spans.len() {
                let (unit_raw, _, unit_end) = spans[idx + 2];
                if let Some(mult) =
                    unit_multiplier(unit_raw.trim_matches(|c: char| c.is_ascii_punctuation()))
                {
                    total = total.saturating_add(mult / 2);
                    last_end = unit_end;
                    found = true;
                    idx += 3;
                    continue;
                }
            }
            if let Some(mult) = unit_multiplier(next) {
                let amount = if token == "half" {
                    mult / 2
                } else {
                    number.saturating_mul(mult)
                };
                total = total.saturating_add(amount);
                last_end = next_end;
                found = true;
                idx += 2;
                continue;
            }
        }
        idx += 1;
    }

    if found && total > 0 {
        Some((total, last_end))
    } else {
        None
    }
}

fn parse_compact_unit(token: &str) -> Option<u64> {
    let digits_end = token
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(token.len());
    if digits_end == 0 {
        return None;
    }
    let number = token[..digits_end].parse::<u64>().ok()?;
    let unit = &token[digits_end..];
    let mult = unit_multiplier(unit)?;
    Some(number.saturating_mul(mult))
}

fn unit_multiplier(unit: &str) -> Option<u64> {
    let u = unit.to_lowercase();
    if matches!(u.as_str(), "s" | "sec" | "secs" | "second" | "seconds") {
        return Some(1);
    }
    if matches!(u.as_str(), "m" | "min" | "mins" | "minute" | "minutes") {
        return Some(60);
    }
    if matches!(u.as_str(), "h" | "hr" | "hrs" | "hour" | "hours") {
        return Some(3600);
    }
    if matches!(u.as_str(), "day" | "days") {
        return Some(86_400);
    }
    None
}

fn parse_number(token: &str) -> Option<u64> {
    if token.is_empty() {
        return None;
    }
    if token.chars().all(|c| c.is_ascii_digit()) {
        return token.parse::<u64>().ok().filter(|n| *n > 0);
    }
    let word = token.trim_matches(|c: char| c.is_ascii_punctuation());
    let value = match word {
        "zero" => 0,
        "one" => 1,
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

fn extract_title(raw: &str, consumed_bytes: usize) -> String {
    let rest = raw
        .get(consumed_bytes..)
        .unwrap_or("")
        .trim()
        .trim_matches(|c: char| matches!(c, '.' | ',' | '!' | '?' | ';'));
    let mut title = rest.trim_start_matches([':', '—', '-']).trim();
    for filler in ["to ", "called ", "named "] {
        if let Some(stripped) = title.strip_prefix(filler) {
            title = stripped.trim();
            break;
        }
    }
    if title.is_empty() {
        "Timer".to_string()
    } else {
        title.to_string()
    }
}

fn clean_note_body(text: &str) -> &str {
    let trimmed = text
        .trim()
        .trim_matches(|c: char| c == ':' || c == '—' || c == '–' || c == '-')
        .trim();
    strip_quoted(trimmed).unwrap_or(trimmed)
}

fn strip_quoted(text: &str) -> Option<&str> {
    let trimmed = text.trim();
    for (open, close) in [('"', '"'), ('«', '»'), ('“', '”'), ('„', '“'), ('\'', '\'')] {
        if let Some(rest) = trimmed.strip_prefix(open) {
            if let Some(inner) = rest.strip_suffix(close) {
                return Some(inner.trim());
            }
            for punct in ['.', '!', '?'] {
                if let Some(before_punct) = trimmed.strip_suffix(punct) {
                    if let Some(rest) = before_punct.strip_prefix(open) {
                        if let Some(inner) = rest.strip_suffix(close) {
                            return Some(inner.trim());
                        }
                    }
                }
            }
        }
    }
    None
}

fn call(tool: BuiltinTool, arguments: Value) -> ModelAction {
    ModelAction::CallTool {
        name: tool.as_str().to_string(),
        arguments,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tool_call(text: &str) -> (String, Value) {
        match parse(text).expect("should parse") {
            ModelAction::CallTool { name, arguments } => (name, arguments),
            other => panic!("expected tool call, got {other:?}"),
        }
    }

    #[test]
    fn parses_timer_commands() {
        let (name, args) = tool_call("set a timer for 5 seconds.");
        assert_eq!(name, "timers_create");
        assert_eq!(args["duration_seconds"], 5);
        assert_eq!(args["title"], "Timer");
        let (_, args) = tool_call("set a timer for two minutes to boil water");
        assert_eq!(args["duration_seconds"], 120);
        assert_eq!(args["title"], "boil water");
        let (_, args) = tool_call("remind me in half an hour to call mom");
        assert_eq!(args["duration_seconds"], 1800);
        assert_eq!(args["title"], "call mom");
        let (_, args) = tool_call("timer 300 Tea break");
        assert_eq!(args["duration_seconds"], 300);
        assert_eq!(args["title"], "Tea break");
        let (_, args) = tool_call("timer 5m tea");
        assert_eq!(args["duration_seconds"], 300);
        let (name, args) = tool_call("cancel timer 42");
        assert_eq!(name, "timers_cancel");
        assert_eq!(args["id"], "42");
        assert_eq!(tool_call("timers").0, "timers_list");
        assert_eq!(tool_call("help timers").0, "timers_help");
    }

    #[test]
    fn parses_note_commands_and_quotes() {
        let (name, _) = tool_call("notes");
        assert_eq!(name, "notes_list");
        let (name, args) = tool_call("create note: buy milk");
        assert_eq!(name, "notes_create");
        assert_eq!(args["body"], "buy milk");
        let (name, args) = tool_call("Note to buy bread");
        assert_eq!(name, "notes_create");
        assert_eq!(args["body"], "buy bread");
        let (name, args) = tool_call("Write note \"Buy tires\".");
        assert_eq!(name, "notes_create");
        assert_eq!(args["body"], "Buy tires");
        let (name, args) = tool_call("write a note to buy the bread in the shop.");
        assert_eq!(name, "notes_create");
        assert_eq!(args["body"], "buy the bread in the shop.");
        let (name, args) = tool_call("write a note to buy the bread and chips");
        assert_eq!(name, "notes_create");
        assert_eq!(args["body"], "buy the bread and chips");
        let (name, args) = tool_call("remember buy milk");
        assert_eq!(name, "notes_create");
        assert_eq!(args["body"], "buy milk");
        let (name, args) = tool_call("search notes milk");
        assert_eq!(name, "notes_search");
        assert_eq!(args["query"], "milk");
        let (name, args) = tool_call("note get 12");
        assert_eq!(name, "notes_get");
        assert_eq!(args["id"], "12");
        let (name, args) = tool_call("note append 12 | eggs");
        assert_eq!(name, "notes_append");
        assert_eq!(args["id"], "12");
        assert_eq!(args["body"], "eggs");
        assert_eq!(tool_call("help notes").0, "notes_help");
    }

    #[test]
    fn detects_read_last_and_delete_requests() {
        assert!(is_read_last_note("read my last note"));
        assert!(is_read_last_note("Read me the latest note."));
        assert!(is_read_last_note("show last note"));
        assert!(is_read_last_note("read the note"));
        assert!(!is_read_last_note("read the note 45"));
        assert!(!is_read_last_note("read a book"));
        assert!(!is_read_last_note(
            "write a note to buy the bread in the shop."
        ));
        assert!(!is_read_last_note(
            "write a note to buy the bread and chips"
        ));
        assert!(is_delete_notes_request("delete note buy bread"));
        assert!(is_delete_notes_request("remove the last note"));
        assert!(!is_delete_notes_request("delete timer 42"));
        assert!(!is_read_last_note("delete the last note"));
    }

    #[test]
    fn recognizes_english_time_and_date_questions() {
        assert_eq!(quick_reply("What time is it?"), Some(QuickReply::Time));
        assert_eq!(quick_reply("what's the time"), Some(QuickReply::Time));
        assert_eq!(quick_reply("What's the date?"), Some(QuickReply::Date));
        assert_eq!(quick_reply("what day is it"), Some(QuickReply::Date));
        assert_eq!(quick_reply("set a timer for 5 minutes"), None);
        assert_eq!(quick_reply("write a note"), None);
    }

    #[test]
    fn ignores_free_form_questions() {
        assert!(parse("tell me a joke").is_none());
        assert!(parse("what is the weather").is_none());
        assert!(parse("timer 5").is_none());
    }
}
