//! Deterministic text-command model used when no local LLM is configured.

use assistant_core::{Model, ModelAction, ModelContext, ModelError, TranscriptItem};
use assistant_plugins::BuiltinTool;
use serde_json::{json, Value};

const FIELD_ID: &str = "id";
const FIELD_TITLE: &str = "title";
const FIELD_DURATION_SECONDS: &str = "duration_seconds";
const FIELD_TIMER: &str = "timer";
const FIELD_TIMERS: &str = "timers";
const FIELD_NOTE: &str = "note";
const FIELD_NOTES: &str = "notes";
const FIELD_MATCHES: &str = "matches";
const FIELD_SNIPPET: &str = "snippet";
const FIELD_BODY: &str = "body";
const FIELD_MARKDOWN: &str = "markdown";

pub struct DevModel;

impl Model for DevModel {
    fn next_action(&mut self, context: &ModelContext<'_>) -> Result<ModelAction, ModelError> {
        match context.transcript.last() {
            Some(TranscriptItem::ToolResult { name, result }) => {
                Ok(ModelAction::Reply(format_tool_result(name, result)))
            }
            Some(TranscriptItem::User(text)) => {
                Ok(assistant_intents::parse(text).unwrap_or_else(|| parse_user_intent(text)))
            }
            _ => Ok(ModelAction::Reply(
                "I'm ready. Set a timer or write a note.".to_string(),
            )),
        }
    }
}

/// Routes unambiguous commands directly to tools, then delegates free-form
/// conversation to the selected on-device model (or the dev model).
pub struct IntentModel {
    inner: Box<dyn Model + Send>,
}

impl IntentModel {
    pub fn wrap(inner: Box<dyn Model + Send>) -> Box<dyn Model + Send> {
        Box::new(Self { inner })
    }
}

impl Model for IntentModel {
    fn next_action(&mut self, context: &ModelContext<'_>) -> Result<ModelAction, ModelError> {
        match context.transcript.last() {
            Some(TranscriptItem::User(text)) => {
                if let Some(action) = assistant_intents::parse(text) {
                    return Ok(action);
                }
            }
            Some(TranscriptItem::ToolResult { name, result }) => {
                // Deterministic commands are answered locally too: don't make a
                // simple timer wait for an LLM to summarise the tool result.
                let intent_command = context
                    .transcript
                    .iter()
                    .rev()
                    .find_map(|item| match item {
                        TranscriptItem::User(text) => {
                            Some(assistant_intents::parse(text).is_some())
                        }
                        _ => None,
                    })
                    .unwrap_or(false);
                if intent_command {
                    return Ok(ModelAction::Reply(format_tool_result(name, result)));
                }
            }
            _ => {}
        }
        self.inner.next_action(context)
    }
}

fn parse_user_intent(text: &str) -> ModelAction {
    let trimmed = text.trim();
    let lower = trimmed.to_lowercase();

    if lower == "help timers" {
        return call(BuiltinTool::TimersHelp.as_str(), json!({}));
    }
    if lower == "help notes" {
        return call(BuiltinTool::NotesHelp.as_str(), json!({}));
    }
    if lower == "timers" || lower == "list timers" {
        return call(BuiltinTool::TimersList.as_str(), json!({}));
    }
    if let Some(rest) = trimmed.strip_prefix("timer cancel ") {
        return call(
            BuiltinTool::TimersCancel.as_str(),
            json!({ (FIELD_ID): rest.trim() }),
        );
    }
    if let Some(rest) = trimmed.strip_prefix("cancel timer ") {
        return call(
            BuiltinTool::TimersCancel.as_str(),
            json!({ (FIELD_ID): rest.trim() }),
        );
    }
    if let Some(rest) = trimmed.strip_prefix("timer get ") {
        return call(
            BuiltinTool::TimersGet.as_str(),
            json!({ (FIELD_ID): rest.trim() }),
        );
    }
    if let Some(rest) = trimmed.strip_prefix("timer ") {
        let mut parts = rest.splitn(2, char::is_whitespace);
        let seconds = parts.next().and_then(|s| s.parse::<u64>().ok());
        let title = parts.next().unwrap_or("").trim();
        if let Some(seconds) = seconds {
            if !title.is_empty() {
                return call(
                    BuiltinTool::TimersCreate.as_str(),
                    json!({ (FIELD_TITLE): title, (FIELD_DURATION_SECONDS): seconds }),
                );
            }
        }
        return reply("Usage: timer <seconds> <title>");
    }
    if lower == "notes" || lower == "list notes" {
        return call(BuiltinTool::NotesList.as_str(), json!({}));
    }
    if let Some(rest) = trimmed.strip_prefix("notes search ") {
        return call(
            BuiltinTool::NotesSearch.as_str(),
            json!({ "query": rest.trim() }),
        );
    }
    if let Some(rest) = trimmed.strip_prefix("note new ") {
        let body = rest.trim();
        if body.is_empty() {
            return reply("Usage: note new <text>");
        }
        return call(
            BuiltinTool::NotesCreate.as_str(),
            json!({ (FIELD_BODY): body }),
        );
    }
    if let Some(rest) = trimmed.strip_prefix("note append ") {
        return split_id_and_text(rest)
            .map(|(id, body)| {
                call(
                    BuiltinTool::NotesAppend.as_str(),
                    json!({ (FIELD_ID): id, (FIELD_BODY): body }),
                )
            })
            .unwrap_or_else(|| reply("Usage: note append <id> | <text>"));
    }
    if let Some(rest) = trimmed.strip_prefix("note get ") {
        return call(
            BuiltinTool::NotesGet.as_str(),
            json!({ (FIELD_ID): rest.trim() }),
        );
    }
    reply(
        "I don't understand that yet. Try «поставь таймер на 5 минут», «создай заметку Купить молоко» or download an assistant model in Models for free-form conversation.",
    )
}

fn split_id_and_text(rest: &str) -> Option<(&str, &str)> {
    let (first, second) = rest.split_once('|')?;
    let id = first.trim();
    if id.is_empty() {
        return None;
    }
    Some((id, second.trim()))
}

fn call(name: &str, arguments: Value) -> ModelAction {
    ModelAction::CallTool {
        name: name.to_string(),
        arguments,
    }
}

fn reply(text: &str) -> ModelAction {
    ModelAction::Reply(text.to_string())
}

pub fn format_tool_result(name: &str, result: &assistant_contract::ToolResult) -> String {
    let Some(tool) = BuiltinTool::parse(name) else {
        return format_generic(name, result);
    };
    if !result.ok {
        return match &result.error {
            Some(error) => format!("{} failed: {}", tool_label(tool), error.message),
            None => format!("{} failed.", tool_label(tool)),
        };
    }
    let data = result.data.as_ref().cloned().unwrap_or(Value::Null);
    match tool {
        BuiltinTool::TimersHelp | BuiltinTool::NotesHelp => data
            .get(FIELD_MARKDOWN)
            .and_then(Value::as_str)
            .unwrap_or("No help available.")
            .to_string(),
        BuiltinTool::TimersCreate => data
            .get(FIELD_TIMER)
            .map(|timer| {
                format!(
                    "Timer set: {} ({} s, id {})",
                    str_field(timer, FIELD_TITLE),
                    timer
                        .get(FIELD_DURATION_SECONDS)
                        .and_then(Value::as_u64)
                        .unwrap_or(0),
                    str_field(timer, FIELD_ID)
                )
            })
            .unwrap_or_else(|| "Timer created.".to_string()),
        BuiltinTool::TimersList => {
            let timers = data
                .get(FIELD_TIMERS)
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            if timers.is_empty() {
                "No active timers.".to_string()
            } else {
                timers
                    .iter()
                    .map(|timer| {
                        format!(
                            "- {} — {} s (id {})",
                            str_field(timer, FIELD_TITLE),
                            timer
                                .get(FIELD_DURATION_SECONDS)
                                .and_then(Value::as_u64)
                                .unwrap_or(0),
                            str_field(timer, FIELD_ID)
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            }
        }
        BuiltinTool::TimersGet => data
            .get(FIELD_TIMER)
            .map(|timer| {
                format!(
                    "{} — {} s (id {})",
                    str_field(timer, FIELD_TITLE),
                    timer
                        .get(FIELD_DURATION_SECONDS)
                        .and_then(Value::as_u64)
                        .unwrap_or(0),
                    str_field(timer, FIELD_ID)
                )
            })
            .unwrap_or_else(|| "Timer not found.".to_string()),
        BuiltinTool::TimersCancel => format!("Timer {} cancelled.", str_field(&data, FIELD_ID)),
        BuiltinTool::NotesList => {
            let notes = data
                .get(FIELD_NOTES)
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            if notes.is_empty() {
                "No notes in Jolla Notes.".to_string()
            } else {
                notes
                    .iter()
                    .map(|note| {
                        format!(
                            "- [{}] {}",
                            str_field(note, FIELD_ID),
                            str_field(note, FIELD_TITLE)
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            }
        }
        BuiltinTool::NotesSearch => {
            let matches = data
                .get(FIELD_MATCHES)
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            if matches.is_empty() {
                "No matching notes.".to_string()
            } else {
                matches
                    .iter()
                    .map(|note| {
                        format!(
                            "- [{}] {}: {}",
                            str_field(note, FIELD_ID),
                            str_field(note, FIELD_TITLE),
                            str_field(note, FIELD_SNIPPET)
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            }
        }
        BuiltinTool::NotesGet => data
            .get(FIELD_NOTE)
            .map(|note| str_field(note, FIELD_BODY).to_string())
            .unwrap_or_else(|| "Note not found.".to_string()),
        BuiltinTool::NotesCreate => {
            let note = data.get(FIELD_NOTE);
            format!(
                "Note created (id {}).",
                note.map(|note| str_field(note, FIELD_ID)).unwrap_or("?")
            )
        }
        BuiltinTool::NotesAppend => {
            let note = data.get(FIELD_NOTE);
            format!(
                "Note {} updated.",
                note.map(|note| str_field(note, FIELD_ID)).unwrap_or("?")
            )
        }
    }
}

fn format_generic(name: &str, result: &assistant_contract::ToolResult) -> String {
    if result.ok {
        serde_json::to_string(result.data.as_ref().unwrap_or(&Value::Null))
            .unwrap_or_else(|_| format!("{name} succeeded."))
    } else {
        match &result.error {
            Some(error) => format!("{name} failed: {}", error.message),
            None => format!("{name} failed."),
        }
    }
}

fn tool_label(tool: BuiltinTool) -> &'static str {
    match tool {
        BuiltinTool::TimersHelp
        | BuiltinTool::TimersCreate
        | BuiltinTool::TimersList
        | BuiltinTool::TimersGet
        | BuiltinTool::TimersCancel => "Timer",
        BuiltinTool::NotesHelp
        | BuiltinTool::NotesList
        | BuiltinTool::NotesSearch
        | BuiltinTool::NotesGet
        | BuiltinTool::NotesCreate
        | BuiltinTool::NotesAppend => "Note",
    }
}

fn str_field<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or("")
}
