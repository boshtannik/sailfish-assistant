//! Deterministic command/intent model and fallback used before the on-device LLM.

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
                let russian = last_user_text(context.transcript)
                    .map(has_cyrillic)
                    .unwrap_or(false);
                Ok(ModelAction::Reply(format_tool_result(
                    name, result, russian,
                )))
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
                if let Some(quick) = assistant_intents::quick_reply(text) {
                    return Ok(reply(&format_quick_reply(quick, text)));
                }
                if let Some(action) = assistant_intents::parse(text) {
                    return Ok(action);
                }
                if assistant_intents::is_delete_notes_request(text) {
                    return Ok(reply(if has_cyrillic(text) {
                        "Удаление заметок пока не поддерживается. Я могу создать заметку, дополнить её, найти или прочитать последнюю заметку."
                    } else {
                        "Deleting notes is not supported yet. I can create, append, search or read the latest note."
                    }));
                }
                if assistant_intents::is_read_last_note(text) {
                    return Ok(call(BuiltinTool::NotesList.as_str(), json!({})));
                }
            }
            Some(TranscriptItem::ToolResult { name, result }) => {
                let user_text = last_user_text(context.transcript).unwrap_or("");
                let russian = has_cyrillic(user_text);
                // Deterministic commands are answered locally too: don't make a
                // simple timer wait for an LLM to summarise the tool result.
                if assistant_intents::parse(user_text).is_some() {
                    return Ok(ModelAction::Reply(format_tool_result(
                        name, result, russian,
                    )));
                }
                if assistant_intents::is_read_last_note(user_text) {
                    if name == BuiltinTool::NotesList.as_str() {
                        if let Some(id) = first_note_id(result) {
                            return Ok(call(
                                BuiltinTool::NotesGet.as_str(),
                                json!({ (FIELD_ID): id }),
                            ));
                        }
                        return Ok(reply(if russian {
                            "В Jolla Notes нет заметок."
                        } else {
                            "There are no notes in Jolla Notes."
                        }));
                    }
                    return Ok(ModelAction::Reply(format_tool_result(
                        name, result, russian,
                    )));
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
    if has_cyrillic(text) {
        reply(
            "Пока не понимаю эту команду. Попробуйте: «поставь таймер на 5 минут», «запиши заметку купить молоко» или скачайте модель ассистента в разделе «Модели и голос».",
        )
    } else {
        reply(
            "I don't understand that yet. Try \"set a timer for 5 minutes\", \"note buy milk\", or download an assistant model in Models for free-form conversation.",
        )
    }
}

fn format_quick_reply(intent: assistant_intents::QuickReply, text: &str) -> String {
    let russian = has_cyrillic(text);
    match intent {
        assistant_intents::QuickReply::Time => match local_date("+%H:%M") {
            Some(value) if russian => format!("Сейчас {value}."),
            Some(value) => format!("It is {value}."),
            None if russian => "Не удалось определить время.".to_string(),
            None => "I couldn't read the current time.".to_string(),
        },
        assistant_intents::QuickReply::Date => match local_date("+%d.%m.%Y") {
            Some(value) if russian => format!("Сегодня {value}."),
            Some(value) => format!("Today is {value}."),
            None if russian => "Не удалось определить дату.".to_string(),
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

fn has_cyrillic(text: &str) -> bool {
    text.chars().any(|c| ('\u{0400}'..='\u{04FF}').contains(&c))
}

fn last_user_text(transcript: &[TranscriptItem]) -> Option<&str> {
    transcript.iter().rev().find_map(|item| match item {
        TranscriptItem::User(text) => Some(text.as_str()),
        _ => None,
    })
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

pub fn format_tool_result(
    name: &str,
    result: &assistant_contract::ToolResult,
    russian: bool,
) -> String {
    let Some(tool) = BuiltinTool::parse(name) else {
        return format_generic(name, result);
    };
    if !result.ok {
        let label = tool_label(tool, russian);
        return match &result.error {
            Some(error) if russian => format!("Ошибка ({}): {}", label, error.message),
            Some(error) => format!("{} failed: {}", label, error.message),
            None if russian => format!("Ошибка: {}.", label),
            None => format!("{} failed.", label),
        };
    }
    let data = result.data.as_ref().cloned().unwrap_or(Value::Null);
    match tool {
        BuiltinTool::TimersHelp | BuiltinTool::NotesHelp => data
            .get(FIELD_MARKDOWN)
            .and_then(Value::as_str)
            .unwrap_or(if russian {
                "Справка недоступна."
            } else {
                "No help available."
            })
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
                if russian {
                    format!("Таймер установлен: {} ({} с, id {})", title, seconds, id)
                } else {
                    format!("Timer set: {} ({} s, id {})", title, seconds, id)
                }
            })
            .unwrap_or_else(|| {
                if russian {
                    "Таймер создан.".to_string()
                } else {
                    "Timer created.".to_string()
                }
            }),
        BuiltinTool::TimersList => {
            let timers = data
                .get(FIELD_TIMERS)
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            if timers.is_empty() {
                if russian {
                    "Активных таймеров нет.".to_string()
                } else {
                    "No active timers.".to_string()
                }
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
                        if russian {
                            format!("- {} — {} с (id {})", title, seconds, id)
                        } else {
                            format!("- {} — {} s (id {})", title, seconds, id)
                        }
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
                if russian {
                    format!("{} — {} с (id {})", title, seconds, id)
                } else {
                    format!("{} — {} s (id {})", title, seconds, id)
                }
            })
            .unwrap_or_else(|| {
                if russian {
                    "Таймер не найден.".to_string()
                } else {
                    "Timer not found.".to_string()
                }
            }),
        BuiltinTool::TimersCancel => {
            let id = str_field(&data, FIELD_ID);
            if russian {
                format!("Таймер {} отменён.", id)
            } else {
                format!("Timer {} cancelled.", id)
            }
        }
        BuiltinTool::NotesList => {
            let notes = data
                .get(FIELD_NOTES)
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            if notes.is_empty() {
                if russian {
                    "В Jolla Notes нет заметок.".to_string()
                } else {
                    "No notes in Jolla Notes.".to_string()
                }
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
                if russian {
                    "Ничего не найдено.".to_string()
                } else {
                    "No matching notes.".to_string()
                }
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
            .unwrap_or_else(|| {
                if russian {
                    "Заметка не найдена.".to_string()
                } else {
                    "Note not found.".to_string()
                }
            }),
        BuiltinTool::NotesCreate => {
            let note = data.get(FIELD_NOTE);
            let id = note.map(|note| str_field(note, FIELD_ID)).unwrap_or("?");
            if russian {
                format!("Заметка создана (id {}).", id)
            } else {
                format!("Note created (id {}).", id)
            }
        }
        BuiltinTool::NotesAppend => {
            let note = data.get(FIELD_NOTE);
            let id = note.map(|note| str_field(note, FIELD_ID)).unwrap_or("?");
            if russian {
                format!("Заметка {} обновлена.", id)
            } else {
                format!("Note {} updated.", id)
            }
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

fn tool_label(tool: BuiltinTool, russian: bool) -> &'static str {
    match tool {
        BuiltinTool::TimersHelp
        | BuiltinTool::TimersCreate
        | BuiltinTool::TimersList
        | BuiltinTool::TimersGet
        | BuiltinTool::TimersCancel => {
            if russian {
                "Таймер"
            } else {
                "Timer"
            }
        }
        BuiltinTool::NotesHelp
        | BuiltinTool::NotesList
        | BuiltinTool::NotesSearch
        | BuiltinTool::NotesGet
        | BuiltinTool::NotesCreate
        | BuiltinTool::NotesAppend => {
            if russian {
                "Заметка"
            } else {
                "Note"
            }
        }
    }
}

fn str_field<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or("")
}
