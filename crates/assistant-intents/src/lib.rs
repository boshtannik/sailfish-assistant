//! Deterministic command fast path for common assistant actions in Russian and English.
//!
//! This is an explicit, documented first-class layer (D-044), not a hidden model
//! fallback: recognized timer/note commands, read-latest-note, unsupported note
//! deletion replies and time/date questions are handled directly and still call
//! the real MCP tools through Core. Everything else falls through to the selected
//! on-device LLM for free-form conversation.

use assistant_core::ModelAction;
use assistant_plugins::BuiltinTool;
use serde_json::{json, Value};

const FIELD_TITLE: &str = "title";
const FIELD_DURATION_SECONDS: &str = "duration_seconds";
const FIELD_ID: &str = "id";
const FIELD_BODY: &str = "body";
const FIELD_QUERY: &str = "query";

/// True when the user wants the most recently created note read aloud.
/// Matches Russian and English phrasings without a numeric note id.
pub fn is_read_last_note(text: &str) -> bool {
    let lower = text.to_lowercase().replace('ё', "е");
    let has_note = lower.contains("заметк") || lower.contains("записк") || lower.contains("note");
    if !has_note || is_delete_notes_request(text) {
        return false;
    }
    let has_read = [
        "прочита",
        "почита",
        "прочти",
        "зачита",
        "читай",
        "перескажи",
        "озвуч",
        "скажи",
        "покажи",
        "открой",
        "tell me",
        "read",
        "speak",
        "say",
        "play",
        "what's",
        "what is",
        "show",
    ]
    .iter()
    .any(|word| lower.contains(word));
    let has_last = ["последн", "last", "latest", "newest", "свеж"]
        .iter()
        .any(|word| lower.contains(word));
    let has_any_digit = text.chars().any(|c| c.is_ascii_digit())
        || [
            "один",
            "два",
            "три",
            "четыре",
            "пять",
            "шесть",
            "семь",
            "восемь",
            "девять",
            "десять",
        ]
        .iter()
        .any(|word| {
            lower
                .split(|c: char| !c.is_alphabetic())
                .any(|w| w == *word)
        });
    has_read && (has_last || !has_any_digit)
}

/// True when the user asks to delete/remove one or more notes.
pub fn is_delete_notes_request(text: &str) -> bool {
    let lower = text.to_lowercase().replace('ё', "е");
    let has_note = lower.contains("заметк") || lower.contains("записк") || lower.contains("note");
    if !has_note {
        return false;
    }
    [
        "удали",
        "удалить",
        "сотри",
        "стереть",
        "убери",
        "убрать",
        "delete",
        "remove",
        "erase",
    ]
    .iter()
    .any(|word| lower.contains(word))
}

/// Small deterministic informational queries that do not need a model or a tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuickReply {
    Time,
    Date,
}

/// Recognize exact local time/date questions without fuzzy phrase matching.
pub fn quick_reply(text: &str) -> Option<QuickReply> {
    let lower = text
        .trim()
        .to_lowercase()
        .replace('ё', "е")
        .replace(['-', '–', '—'], " ");
    let normalized = lower.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed = normalized.trim_matches(|c: char| c.is_ascii_punctuation() || c == '…');
    match trimmed {
        "который час"
        | "сколько времени"
        | "который сейчас час"
        | "текущее время"
        | "время"
        | "what time is it"
        | "what's the time"
        | "what is the time"
        | "current time"
        | "time now"
        | "tell me the time"
        | "time" => Some(QuickReply::Time),
        "какое сегодня число"
        | "какое число"
        | "какая сегодня дата"
        | "какая дата"
        | "какой сегодня день"
        | "какой день"
        | "сегодняшняя дата"
        | "what date is it"
        | "what's the date"
        | "what is the date"
        | "today's date"
        | "current date"
        | "what day is it" => Some(QuickReply::Date),
        _ => None,
    }
}

/// Parse a natural-language command into a tool call, if it is unambiguous.
pub fn parse(text: &str) -> Option<ModelAction> {
    let raw = text.trim();
    if raw.is_empty() {
        return None;
    }
    let lower = raw.to_lowercase().replace('ё', "е");
    let trimmed = lower.trim();

    // Existing compact English commands remain supported.
    if let Some(action) = parse_compact_notes(raw, trimmed) {
        return Some(action);
    }
    if let Some(action) = parse_compact_timer(raw, trimmed) {
        return Some(action);
    }

    if matches!(
        trimmed,
        "timers"
            | "list timers"
            | "show timers"
            | "my timers"
            | "таймеры"
            | "список таймеров"
            | "мои таймеры"
            | "покажи таймеры"
            | "показать таймеры"
    ) {
        return Some(call(BuiltinTool::TimersList, json!({})));
    }
    if matches!(
        trimmed,
        "help timers" | "timer help" | "помощь таймеры" | "помощь по таймерам"
    ) {
        return Some(call(BuiltinTool::TimersHelp, json!({})));
    }
    if let Some(rest) = rest_after_phrase(
        raw,
        trimmed,
        &[
            "timer cancel",
            "cancel timer",
            "отмени таймер",
            "отменить таймер",
            "удали таймер",
            "удалить таймер",
            "убери таймер",
        ],
    ) {
        let id = trim_id(rest);
        if !id.is_empty() {
            return Some(call(BuiltinTool::TimersCancel, json!({ FIELD_ID: id })));
        }
    }
    if let Some(rest) = rest_after_phrase(
        raw,
        trimmed,
        &["timer get", "покажи таймер", "статус таймера"],
    ) {
        let id = trim_id(rest);
        if !id.is_empty() {
            return Some(call(BuiltinTool::TimersGet, json!({ FIELD_ID: id })));
        }
    }

    if matches!(
        trimmed,
        "notes"
            | "list notes"
            | "show notes"
            | "заметки"
            | "список заметок"
            | "мои заметки"
            | "покажи заметки"
            | "показать заметки"
    ) {
        return Some(call(BuiltinTool::NotesList, json!({})));
    }
    if matches!(
        trimmed,
        "help notes" | "notes help" | "помощь заметки" | "помощь по заметкам"
    ) {
        return Some(call(BuiltinTool::NotesHelp, json!({})));
    }
    if let Some(rest) = rest_after_phrase(
        raw,
        trimmed,
        &[
            "notes search",
            "search notes",
            "найди заметку",
            "найти заметку",
            "найди в заметках",
            "поиск заметок",
        ],
    ) {
        let query = rest.trim();
        if !query.is_empty() {
            return Some(call(
                BuiltinTool::NotesSearch,
                json!({ FIELD_QUERY: query }),
            ));
        }
    }
    if let Some(rest) = rest_after_phrase(
        raw,
        trimmed,
        &[
            "note get",
            "покажи заметку",
            "открой заметку",
            "прочитай заметку",
        ],
    ) {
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
            "create note",
            "создай заметку",
            "создать заметку",
            "новая заметка",
            "новую заметку",
            "запиши заметку",
            "записать заметку",
            "добавь заметку",
            "добавить заметку",
            "сделай заметку",
            "напиши заметку",
            "сохрани заметку",
            "заметка",
            "заметку",
            "запомни",
            "запиши",
            "note",
        ],
    ) {
        let body = rest
            .trim()
            .trim_matches(|c: char| c == ':' || c == '—' || c == '-')
            .trim();
        let body = body
            .strip_prefix("to ")
            .or_else(|| body.strip_prefix("о "))
            .or_else(|| body.strip_prefix("про "))
            .or_else(|| body.strip_prefix("в заметке "))
            .or_else(|| body.strip_prefix("в заметку "))
            .or_else(|| body.strip_prefix("в заметки "))
            .or_else(|| body.strip_prefix("заметке "))
            .or_else(|| body.strip_prefix("заметку "))
            .unwrap_or(body)
            .trim();
        let body = clean_note_body(body);
        if !body.is_empty() {
            return Some(call(BuiltinTool::NotesCreate, json!({ FIELD_BODY: body })));
        }
    }
    if let Some(rest) = rest_after_phrase(
        raw,
        trimmed,
        &[
            "note append",
            "допиши к заметке",
            "добавь к заметке",
            "дописать к заметке",
        ],
    ) {
        if let Some((id, body)) = split_append(rest) {
            return Some(call(
                BuiltinTool::NotesAppend,
                json!({ FIELD_ID: id, FIELD_BODY: body }),
            ));
        }
    }

    if let Some((duration_seconds, title_end)) = parse_duration(&lower) {
        if is_timer_request(trimmed) {
            let title = extract_title(raw, title_end, has_cyrillic(raw));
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
            let body = rest.trim();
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
        .trim_matches(|c: char| c == '.' || c == ',' || c == '!' || c == '?')
        .trim_start_matches('#')
        .trim()
        .to_string()
}

/// Return the original-text remainder after a leading command phrase.
/// The phrase must end at whitespace, punctuation or end of text.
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
    trimmed.contains("таймер")
        || trimmed.contains("timer")
        || trimmed.starts_with("напомни")
        || trimmed.starts_with("напомнить")
        || trimmed.starts_with("remind me")
        || trimmed.starts_with("set a timer")
        || trimmed.starts_with("set timer")
}

fn has_cyrillic(text: &str) -> bool {
    text.chars().any(|c| ('\u{0400}'..='\u{04FF}').contains(&c))
}

/// Parse a duration expression, returning seconds and the byte position in the
/// normalized text just after the last consumed duration token.
fn parse_duration(lower: &str) -> Option<(u64, usize)> {
    let mut total: u64 = 0;
    let mut last_end: usize = 0;
    let mut found = false;

    // Split while preserving byte offsets in `lower`.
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
            let token = &lower[start..i];
            spans.push((token, start, i));
        }
    }

    let mut idx = 0;
    while idx < spans.len() {
        let (raw_token, _start, end) = spans[idx];
        let token =
            raw_token.trim_matches(|c: char| c.is_ascii_punctuation() && c != ':' && c != '-');
        if let Some(seconds) = parse_half_word(token) {
            total = total.saturating_add(seconds);
            last_end = end;
            found = true;
            idx += 1;
            continue;
        }
        // Compact forms like 5s / 5m / 5h / 5min / 5sec.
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
                total = total.saturating_add(number.saturating_mul(mult));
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

fn parse_half_word(token: &str) -> Option<u64> {
    match token {
        "полчаса" | "полчасика" => Some(1800),
        "полминуты" | "полминутка" => Some(30),
        _ => None,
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
    if matches!(
        u.as_str(),
        "с" | "сек"
            | "секунда"
            | "секунду"
            | "секунды"
            | "секунд"
            | "s"
            | "sec"
            | "secs"
            | "second"
            | "seconds"
    ) {
        return Some(1);
    }
    if matches!(
        u.as_str(),
        "м" | "мин"
            | "минута"
            | "минуту"
            | "минуты"
            | "минут"
            | "m"
            | "min"
            | "mins"
            | "minute"
            | "minutes"
    ) {
        return Some(60);
    }
    if matches!(
        u.as_str(),
        "ч" | "час" | "часа" | "часов" | "h" | "hr" | "hrs" | "hour" | "hours"
    ) {
        return Some(3600);
    }
    if matches!(
        u.as_str(),
        "день" | "дня" | "дней" | "сутки" | "суток" | "day" | "days"
    ) {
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
        "ноль" | "zero" => 0,
        "один" | "одна" | "одну" | "одно" | "one" => 1,
        "два" | "две" | "two" => 2,
        "три" | "three" => 3,
        "четыре" | "four" => 4,
        "пять" | "five" => 5,
        "шесть" | "six" => 6,
        "семь" | "seven" => 7,
        "восемь" | "eight" => 8,
        "девять" | "nine" => 9,
        "десять" | "ten" => 10,
        "одиннадцать" | "eleven" => 11,
        "двенадцать" | "twelve" => 12,
        "тринадцать" | "thirteen" => 13,
        "четырнадцать" | "fourteen" => 14,
        "пятнадцать" | "fifteen" => 15,
        "шестнадцать" | "sixteen" => 16,
        "семнадцать" | "seventeen" => 17,
        "восемнадцать" | "eighteen" => 18,
        "девятнадцать" | "nineteen" => 19,
        "двадцать" | "twenty" => 20,
        "тридцать" | "thirty" => 30,
        "сорок" | "forty" => 40,
        "пятьдесят" | "fifty" => 50,
        "шестьдесят" | "sixty" => 60,
        _ => return None,
    };
    Some(value)
}

fn extract_title(raw: &str, consumed_bytes: usize, cyrillic: bool) -> String {
    // Map the byte offset in the lowercase copy back to the original string.
    // Both strings have the same UTF-8 length for the languages we handle.
    let rest = raw
        .get(consumed_bytes..)
        .unwrap_or("")
        .trim()
        .trim_matches(|c: char| c == '.' || c == ',' || c == '!' || c == '?' || c == ';');
    let mut title = rest.trim_start_matches([':', '—', '-']).trim();
    for filler in ["to ", "под названием ", "с названием ", "called ", "named "]
    {
        if let Some(stripped) = title.strip_prefix(filler) {
            title = stripped.trim();
            break;
        }
    }
    if title.is_empty() {
        if cyrillic { "Таймер" } else { "Timer" }.to_string()
    } else {
        title.to_string()
    }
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
    fn parses_russian_timer_request() {
        let (name, args) = tool_call("поставь таймер на 5 секунд.");
        assert_eq!(name, "timers_create");
        assert_eq!(args["duration_seconds"], 5);
        assert_eq!(args["title"], "Таймер");
    }

    #[test]
    fn parses_polite_typo_variant_with_duration() {
        let (name, args) = tool_call("Поставьте таймер на 5 секунд.");
        assert_eq!(name, "timers_create");
        assert_eq!(args["duration_seconds"], 5);
    }

    #[test]
    fn parses_word_numbers_and_compound_duration() {
        let (name, args) = tool_call("поставь таймер на одну минуту и 30 секунд");
        assert_eq!(name, "timers_create");
        assert_eq!(args["duration_seconds"], 90);
        let (_, args) = tool_call("напомни через десять минут позвонить маме");
        assert_eq!(args["duration_seconds"], 600);
        assert_eq!(args["title"], "позвонить маме");
    }

    #[test]
    fn parses_english_timer_and_compact_form() {
        let (_, args) = tool_call("set a timer for two minutes to boil water");
        assert_eq!(args["duration_seconds"], 120);
        assert_eq!(args["title"], "boil water");
        let (_, args) = tool_call("timer 300 Tea break");
        assert_eq!(args["duration_seconds"], 300);
        assert_eq!(args["title"], "Tea break");
        let (_, args) = tool_call("timer 5m чай");
        assert_eq!(args["duration_seconds"], 300);
        assert_eq!(args["title"], "чай");
    }

    #[test]
    fn parses_russian_notes_and_lists() {
        let (name, _) = tool_call("таймеры");
        assert_eq!(name, "timers_list");
        let (name, args) = tool_call("создай заметку: купить молоко");
        assert_eq!(name, "notes_create");
        assert_eq!(args["body"], "купить молоко");
        let (name, args) = tool_call("найди заметку молоко");
        assert_eq!(name, "notes_search");
        assert_eq!(args["query"], "молоко");
        let (name, args) = tool_call("отмени таймер 42");
        assert_eq!(name, "timers_cancel");
        assert_eq!(args["id"], "42");
        let (name, args) = tool_call("Note buy chips");
        assert_eq!(name, "notes_create");
        assert_eq!(args["body"], "buy chips");
        let (name, args) = tool_call("Note to buy bread");
        assert_eq!(name, "notes_create");
        assert_eq!(args["body"], "buy bread");
        let (name, args) = tool_call("заметка купить хлеб");
        assert_eq!(name, "notes_create");
        assert_eq!(args["body"], "купить хлеб");
        let (name, args) = tool_call("запомни купить хлеб");
        assert_eq!(name, "notes_create");
        assert_eq!(args["body"], "купить хлеб");
        let (name, args) = tool_call("Запиши в заметке купить хлеб.");
        assert_eq!(name, "notes_create");
        assert_eq!(args["body"], "купить хлеб.");
        let (name, args) = tool_call("Запиши \"Купить покрышки\".");
        assert_eq!(name, "notes_create");
        assert_eq!(args["body"], "Купить покрышки");
        let (name, args) = tool_call("Запиши «Купить покрышки»");
        assert_eq!(name, "notes_create");
        assert_eq!(args["body"], "Купить покрышки");
    }

    #[test]
    fn recognizes_time_and_date_questions_only() {
        assert_eq!(quick_reply("Который час?"), Some(QuickReply::Time));
        assert_eq!(quick_reply("Который сейчас-час."), Some(QuickReply::Time));
        assert_eq!(quick_reply("what time is it?"), Some(QuickReply::Time));
        assert_eq!(quick_reply("Какое сегодня число?"), Some(QuickReply::Date));
        assert_eq!(quick_reply("what's the date?"), Some(QuickReply::Date));
        assert_eq!(quick_reply("поставь таймер на 5 минут"), None);
        assert_eq!(quick_reply("расскажи что-нибудь"), None);
    }

    #[test]
    fn detects_read_last_note_requests() {
        assert!(is_read_last_note("Прочитай последнюю заметку."));
        assert!(is_read_last_note("Прочитаем мне последнюю заметку."));
        assert!(is_read_last_note(
            "прочитай мне последнюю заметку пожалуйста"
        ));
        assert!(is_read_last_note("озвучь последнюю заметку"));
        assert!(is_read_last_note("read me the last note"));
        assert!(is_read_last_note("read my last note"));
        assert!(is_read_last_note("прочитай заметку"));
        assert!(!is_read_last_note("прочитай заметку 45"));
        assert!(!is_read_last_note("запиши заметку купить хлеб"));
        assert!(!is_read_last_note("read a book"));
        assert!(!is_read_last_note("удали последнюю заметку"));
        assert!(is_delete_notes_request(
            "Удали заметку про хлеб, яйца и молоко, и вторую заметку купить хлеб."
        ));
        assert!(is_delete_notes_request("delete note buy bread"));
        assert!(!is_delete_notes_request("удали таймер 42"));
        assert!(!is_delete_notes_request("прочитай последнюю заметку"));
    }

    #[test]
    fn ignores_free_form_questions() {
        assert!(parse("какая сегодня погода?").is_none());
        assert!(parse("расскажи анекдот").is_none());
        assert!(parse("timer 5").is_none());
    }
}
