//! English-only deterministic command/intent model and offline fallback (D-044/D-045).

use std::process::Command;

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
            Some(TranscriptItem::User(text)) => Ok(assistant_intents::parse(text)
                .unwrap_or_else(|| {
                    reply(
                        "I don't understand that command yet. Try \"set a timer for 5 minutes\", \"write note buy milk\", or download a model in Models & voice for free-form requests.",
                    )
                })),
            _ => Ok(ModelAction::Reply(
                "I'm ready. Ask for a timer, a note, or the time.".to_string(),
            )),
        }
    }
}

/// Explicit deterministic fast path wrapper around the selected model.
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
                if let Some(quick) = assistant_intents::quick_reply(text) {
                    return Ok(reply(&format_quick_reply(quick)));
                }
                if assistant_intents::is_delete_notes_request(text) {
                    return Ok(reply(
                        "Deleting notes is not supported yet. I can create, append, search or read the latest note.",
                    ));
                }
                if let Some(action) = assistant_intents::parse(text) {
                    return Ok(action);
                }
                if assistant_intents::is_read_last_note(text) {
                    return Ok(call(BuiltinTool::NotesList.as_str(), json!({})));
                }
            }
            Some(TranscriptItem::ToolResult { name, result }) => {
                let user_text = last_user_text(context.transcript).unwrap_or("");
                if assistant_intents::is_read_last_note(user_text) {
                    if name == BuiltinTool::NotesList.as_str() {
                        if let Some(id) = first_note_id(result) {
                            return Ok(call(
                                BuiltinTool::NotesGet.as_str(),
                                json!({ (FIELD_ID): id }),
                            ));
                        }
                        return Ok(reply("There are no notes in Jolla Notes."));
                    }
                    return Ok(ModelAction::Reply(format_tool_result(name, result)));
                }
                if assistant_intents::parse(user_text).is_some() {
                    return Ok(ModelAction::Reply(format_tool_result(name, result)));
                }
            }
            _ => {}
        }
        self.inner.next_action(context)
    }
}

fn first_note_id(result: &assistant_contract::ToolResult) -> Option<String> {
    let notes = result.data.as_ref()?.get(FIELD_NOTES)?.as_array()?;
    let id = notes.first()?.get(FIELD_ID)?;
    id.as_str()
        .map(str::to_string)
        .or_else(|| id.as_u64().map(|value| value.to_string()))
}

fn last_user_text(transcript: &[TranscriptItem]) -> Option<&str> {
    transcript.iter().rev().find_map(|item| match item {
        TranscriptItem::User(text) => Some(text.as_str()),
        _ => None,
    })
}

fn format_quick_reply(intent: assistant_intents::QuickReply) -> String {
    match intent {
        assistant_intents::QuickReply::Time => match local_date("+%H:%M") {
            Some(value) => format!("It is {value}."),
            None => "I couldn't read the current time.".to_string(),
        },
        assistant_intents::QuickReply::Date => match local_date("+%Y-%m-%d") {
            Some(value) => format!("Today is {value}."),
            None => "I couldn't read the current date.".to_string(),
        },
    }
}

fn local_date(format: &str) -> Option<String> {
    let output = Command::new("date").arg(format).output().ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8(output.stdout).ok()?.trim().to_string();
    if text.is_empty() {
        None
    } else {
        Some(text)
    }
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

fn format_tool_result(name: &str, result: &assistant_contract::ToolResult) -> String {
    let Some(tool) = BuiltinTool::parse(name) else {
        return format_generic(name, result);
    };
    if !result.ok {
        return match &result.error {
            Some(error) => format!("{name} failed: {}", error.message),
            None => format!("{name} failed."),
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
                let title = str_field(timer, FIELD_TITLE);
                let seconds = timer
                    .get(FIELD_DURATION_SECONDS)
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                let id = str_field(timer, FIELD_ID);
                format!("Timer set: {title} ({seconds} s, id {id})")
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
                        let title = str_field(timer, FIELD_TITLE);
                        let seconds = timer
                            .get(FIELD_DURATION_SECONDS)
                            .and_then(Value::as_u64)
                            .unwrap_or(0);
                        let id = str_field(timer, FIELD_ID);
                        format!("- {title} — {seconds} s (id {id})")
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            }
        }
        BuiltinTool::TimersGet => data
            .get(FIELD_TIMER)
            .map(|timer| {
                let title = str_field(timer, FIELD_TITLE);
                let seconds = timer
                    .get(FIELD_DURATION_SECONDS)
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                let id = str_field(timer, FIELD_ID);
                format!("{title} — {seconds} s (id {id})")
            })
            .unwrap_or_else(|| "Timer not found.".to_string()),
        BuiltinTool::TimersCancel => {
            let id = str_field(&data, FIELD_ID);
            format!("Timer {id} cancelled.")
        }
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
            let id = note.map(|note| str_field(note, FIELD_ID)).unwrap_or("?");
            format!("Note created (id {id}).")
        }
        BuiltinTool::NotesAppend => {
            let note = data.get(FIELD_NOTE);
            let id = note.map(|note| str_field(note, FIELD_ID)).unwrap_or("?");
            format!("Note {id} updated.")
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

fn str_field<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or("")
}
