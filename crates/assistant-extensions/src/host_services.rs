//! Host platform capabilities exposed to WASM extensions through the
//! `sailfish.capability` import.

use std::sync::{Arc, Mutex};

use assistant_capabilities::{
    EmptyArgs, NotesAppendArgs, NotesCreateArgs, NotesGetArgs, NotesListArgs, NotesRemoveTextArgs,
    NotesSearchArgs, NotesStore, TimerCreateArgs, TimerIdArgs, TimerStore,
};
use assistant_contract::{parse_tool_args, ErrorCode, ToolError, ToolResult};
use serde_json::{json, Value};

use crate::datetime;
use crate::local_date;
use crate::lock;
use crate::rules::parse_duration_text;

pub const CAP_NOTES_LIST: &str = "notes.list";
pub const CAP_NOTES_SEARCH: &str = "notes.search";
pub const CAP_NOTES_GET: &str = "notes.get";
pub const CAP_NOTES_CREATE: &str = "notes.create";
pub const CAP_NOTES_APPEND: &str = "notes.append";
pub const CAP_NOTES_APPEND_LATEST: &str = "notes.append_latest";
pub const CAP_NOTES_READ_LATEST: &str = "notes.read_latest";
pub const CAP_NOTES_DELETE: &str = "notes.delete";
pub const CAP_NOTES_REMOVE_TEXT: &str = "notes.remove_text";

pub const CAP_TIMERS_CREATE: &str = "timers.create";
pub const CAP_TIMERS_LIST: &str = "timers.list";
pub const CAP_TIMERS_GET: &str = "timers.get";
pub const CAP_TIMERS_CANCEL: &str = "timers.cancel";

pub const CAP_ALARMS_WAKE: &str = "alarms.wake";
pub const CAP_ALARMS_LIST: &str = "alarms.list";
pub const CAP_ALARMS_GET: &str = "alarms.get";
pub const CAP_ALARMS_CANCEL: &str = "alarms.cancel";

pub const CAP_SYSTEM_TIME: &str = "system.time";
pub const CAP_SYSTEM_DATE: &str = "system.date";

pub const PERM_NOTES_READ: &str = "notes.read";
pub const PERM_NOTES_WRITE: &str = "notes.write";
pub const PERM_TIMERS_READ: &str = "timers.read";
pub const PERM_TIMERS_WRITE: &str = "timers.write";
pub const PERM_ALARMS_READ: &str = "alarms.read";
pub const PERM_ALARMS_WRITE: &str = "alarms.write";
pub const PERM_SYSTEM_READ: &str = "system.read";

pub fn required_permission(capability: &str) -> Option<&'static str> {
    match capability {
        CAP_NOTES_LIST | CAP_NOTES_SEARCH | CAP_NOTES_GET | CAP_NOTES_READ_LATEST => {
            Some(PERM_NOTES_READ)
        }
        CAP_NOTES_CREATE
        | CAP_NOTES_APPEND
        | CAP_NOTES_APPEND_LATEST
        | CAP_NOTES_DELETE
        | CAP_NOTES_REMOVE_TEXT => Some(PERM_NOTES_WRITE),
        CAP_TIMERS_LIST | CAP_TIMERS_GET => Some(PERM_TIMERS_READ),
        CAP_TIMERS_CREATE | CAP_TIMERS_CANCEL => Some(PERM_TIMERS_WRITE),
        CAP_ALARMS_LIST | CAP_ALARMS_GET => Some(PERM_ALARMS_READ),
        CAP_ALARMS_WAKE | CAP_ALARMS_CANCEL => Some(PERM_ALARMS_WRITE),
        CAP_SYSTEM_TIME | CAP_SYSTEM_DATE => Some(PERM_SYSTEM_READ),
        _ => None,
    }
}

#[derive(Clone)]
pub struct HostServices {
    pub timers: Arc<Mutex<TimerStore>>,
    pub notes: Arc<Mutex<NotesStore>>,
}

impl HostServices {
    pub fn new(timers: Arc<Mutex<TimerStore>>, notes: Arc<Mutex<NotesStore>>) -> Self {
        Self { timers, notes }
    }

    pub fn dispatch(&self, capability: &str, arguments: Value) -> ToolResult {
        if required_permission(capability).is_none() {
            return ToolResult::failure(
                ToolError::new(
                    ErrorCode::NotFound,
                    format!("unknown capability `{capability}`!"),
                )
                .retryable(false),
            );
        }
        let result: Result<Value, ToolError> = match capability {
            CAP_NOTES_LIST => parse_tool_args::<NotesListArgs>("notes_list", arguments)
                .and_then(|args| lock(&self.notes).list(args)),
            CAP_NOTES_SEARCH => parse_tool_args::<NotesSearchArgs>("notes_search", arguments)
                .and_then(|args| lock(&self.notes).search(args)),
            CAP_NOTES_GET => parse_tool_args::<NotesGetArgs>("notes_get", arguments)
                .and_then(|args| lock(&self.notes).get(args)),
            CAP_NOTES_CREATE => parse_tool_args::<NotesCreateArgs>("notes_create", arguments)
                .and_then(|args| lock(&self.notes).create(args)),
            CAP_NOTES_APPEND => parse_tool_args::<NotesAppendArgs>("notes_append", arguments)
                .and_then(|args| lock(&self.notes).append(args)),
            CAP_NOTES_DELETE => match arguments.get("id").and_then(Value::as_str) {
                Some(id) => lock(&self.notes).delete(id),
                None => Err(ToolError::new(
                    ErrorCode::InvalidArgument,
                    "missing `id` for notes_delete",
                )
                .with_field("id")),
            },
            CAP_NOTES_REMOVE_TEXT => {
                parse_tool_args::<NotesRemoveTextArgs>("notes_remove_text", arguments)
                    .and_then(|args| lock(&self.notes).remove_text(args))
            }
            CAP_NOTES_APPEND_LATEST => self.notes_append_latest(&arguments),
            CAP_NOTES_READ_LATEST => self.notes_read_latest(),
            CAP_TIMERS_CREATE => parse_tool_args::<TimerCreateArgs>("timers_create", arguments)
                .and_then(|args| lock(&self.timers).create(args)),
            CAP_TIMERS_LIST => parse_tool_args::<EmptyArgs>("timers_list", arguments)
                .and_then(|_| lock(&self.timers).list_timers()),
            CAP_TIMERS_GET => parse_tool_args::<TimerIdArgs>("timers_get", arguments)
                .and_then(|args| lock(&self.timers).get_timer(args)),
            CAP_TIMERS_CANCEL => parse_tool_args::<TimerIdArgs>("timers_cancel", arguments)
                .and_then(|args| lock(&self.timers).cancel_timer(args)),
            CAP_ALARMS_WAKE => self.alarms_wake(&arguments),
            CAP_ALARMS_LIST => parse_tool_args::<EmptyArgs>("alarms_list", arguments)
                .and_then(|_| lock(&self.timers).list_alarms()),
            CAP_ALARMS_GET => parse_tool_args::<TimerIdArgs>("alarms_get", arguments)
                .and_then(|args| lock(&self.timers).get_alarm(args)),
            CAP_ALARMS_CANCEL => parse_tool_args::<TimerIdArgs>("alarms_cancel", arguments)
                .and_then(|args| lock(&self.timers).cancel_alarm(args)),
            CAP_SYSTEM_TIME => self.system_time(&arguments),
            CAP_SYSTEM_DATE => self.system_date(&arguments),
            _ => Err(ToolError::new(
                ErrorCode::NotFound,
                format!("unknown capability `{capability}`!"),
            )),
        };
        match result {
            Ok(data) => ToolResult::success(data),
            Err(error) => ToolResult::failure(error),
        }
    }

    fn notes_append_latest(&self, arguments: &Value) -> Result<Value, ToolError> {
        let Some(body) = arguments
            .get("body")
            .and_then(Value::as_str)
            .filter(|text| !text.trim().is_empty())
            .map(str::to_string)
        else {
            return Err(ToolError::new(
                ErrorCode::InvalidArgument,
                "missing `body` for notes_append_latest",
            )
            .with_field("body"));
        };
        let data = lock(&self.notes).list(NotesListArgs { limit: Some(1) })?;
        let Some(id) = data
            .get("notes")
            .and_then(Value::as_array)
            .and_then(|notes| notes.first())
            .and_then(|note| note.get("id"))
            .and_then(Value::as_str)
            .map(str::to_string)
        else {
            return Err(
                ToolError::new(ErrorCode::NotFound, "there are no notes in Jolla Notes.")
                    .with_hint("tell the user there are no notes yet."),
            );
        };
        lock(&self.notes).append(NotesAppendArgs { id, body })
    }

    fn notes_read_latest(&self) -> Result<Value, ToolError> {
        let data = lock(&self.notes).list(NotesListArgs { limit: None })?;
        let Some(id) = data
            .get("notes")
            .and_then(Value::as_array)
            .and_then(|notes| notes.first())
            .and_then(|note| note.get("id"))
            .and_then(Value::as_str)
            .map(str::to_string)
        else {
            return Err(
                ToolError::new(ErrorCode::NotFound, "there are no notes in Jolla Notes.")
                    .with_hint("tell the user there are no notes yet."),
            );
        };
        lock(&self.notes).get(NotesGetArgs { id })
    }

    fn system_time(&self, arguments: &Value) -> Result<Value, ToolError> {
        let now = local_date("+%H:%M:%S").ok_or_else(|| {
            ToolError::new(ErrorCode::Unavailable, "could not read current time.")
        })?;
        let time = match arguments.get("when") {
            None | Some(Value::Null) => now.chars().take(5).collect(),
            Some(value) => {
                let offset = match value {
                    Value::Object(map) => map.get("seconds").and_then(Value::as_i64),
                    Value::Number(number) => number.as_i64(),
                    Value::String(phrase) if !phrase.trim().is_empty() => {
                        datetime::parse_time_offset_phrase(phrase.trim())
                    }
                    _ => None,
                }
                .ok_or_else(|| {
                    ToolError::new(
                        ErrorCode::InvalidArgument,
                        "could not understand the relative time.",
                    )
                    .with_field("when")
                })?;
                datetime::local_time_plus(&now, offset).ok_or_else(|| {
                    ToolError::new(
                        ErrorCode::InvalidArgument,
                        "could not calculate the relative time.",
                    )
                    .with_field("when")
                })?
            }
        };
        Ok(json!({ "time": time }))
    }

    fn system_date(&self, arguments: &Value) -> Result<Value, ToolError> {
        let today = local_date("+%Y-%m-%d").ok_or_else(|| {
            ToolError::new(ErrorCode::Unavailable, "could not read current date.")
        })?;
        let resolved = match arguments.get("when") {
            None | Some(Value::Null) => datetime::resolve_date_offset(&today, 0, 0, 0),
            Some(Value::Object(map)) => {
                let days = map.get("days").and_then(Value::as_i64).unwrap_or(0);
                let months = map.get("months").and_then(Value::as_i64).unwrap_or(0);
                let years = map.get("years").and_then(Value::as_i64).unwrap_or(0);
                datetime::resolve_date_offset(&today, days, months, years)
            }
            Some(Value::String(phrase)) if !phrase.trim().is_empty() => {
                datetime::resolve_date_phrase(&today, phrase.trim())
            }
            _ => None,
        }
        .ok_or_else(|| {
            ToolError::new(
                ErrorCode::InvalidArgument,
                "could not understand the relative date.",
            )
            .with_field("when")
        })?;
        let (date, label, verb) = resolved;
        Ok(json!({ "date": date, "label": label, "verb": verb }))
    }

    fn alarms_wake(&self, arguments: &Value) -> Result<Value, ToolError> {
        let when_value = arguments.get("when").ok_or_else(|| {
            ToolError::new(ErrorCode::InvalidArgument, "missing `when` for alarm.")
                .with_field("when")
        })?;
        let title = arguments
            .get("title")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .unwrap_or("Wake up");
        let (created, seconds) = match when_value {
            Value::Object(map) if map.contains_key("seconds") => {
                let seconds = map
                    .get("seconds")
                    .and_then(Value::as_u64)
                    .filter(|value| *value > 0)
                    .ok_or_else(|| {
                        ToolError::new(
                            ErrorCode::InvalidArgument,
                            "wake-up duration must be positive.",
                        )
                        .with_field("when")
                    })?;
                let now = local_date("+%H:%M:%S").ok_or_else(|| {
                    ToolError::new(ErrorCode::Unavailable, "could not read current time.")
                })?;
                let (hour, minute, second) =
                    datetime::local_hms_plus(&now, seconds).ok_or_else(|| {
                        ToolError::new(
                            ErrorCode::InvalidArgument,
                            "could not calculate the wake-up time.",
                        )
                        .with_field("when")
                    })?;
                let created =
                    lock(&self.timers).create_alarm(title, hour, minute, second, seconds)?;
                (created, seconds)
            }
            Value::Object(map) if map.contains_key("hour") => {
                let hour = map
                    .get("hour")
                    .and_then(Value::as_u64)
                    .and_then(|value| u32::try_from(value).ok())
                    .ok_or_else(|| {
                        ToolError::new(ErrorCode::InvalidArgument, "invalid alarm hour.")
                            .with_field("when")
                    })?;
                let minute = map.get("minute").and_then(Value::as_u64).unwrap_or(0) as u32;
                let period = map
                    .get("period")
                    .and_then(Value::as_str)
                    .filter(|text| !text.is_empty());
                let now = local_date("+%H:%M:%S").ok_or_else(|| {
                    ToolError::new(ErrorCode::Unavailable, "could not read current time.")
                })?;
                let (resolved_hour, resolved_minute, resolved_second, seconds) =
                    datetime::clock_alarm_from_parts(&now, hour, minute, period).ok_or_else(
                        || {
                            ToolError::new(
                                ErrorCode::InvalidArgument,
                                "could not understand the wake-up time.",
                            )
                            .with_field("when")
                        },
                    )?;
                let created = lock(&self.timers).create_alarm(
                    title,
                    resolved_hour,
                    resolved_minute,
                    resolved_second,
                    seconds,
                )?;
                (created, seconds)
            }
            Value::String(phrase) if !phrase.trim().is_empty() => {
                let when = phrase.trim();
                if let Some(seconds) = parse_duration_text(when) {
                    let now = local_date("+%H:%M:%S").ok_or_else(|| {
                        ToolError::new(ErrorCode::Unavailable, "could not read current time.")
                    })?;
                    let (hour, minute, second) = datetime::local_hms_plus(&now, seconds)
                        .ok_or_else(|| {
                            ToolError::new(
                                ErrorCode::InvalidArgument,
                                "could not calculate the wake-up time.",
                            )
                            .with_field("when")
                        })?;
                    let created =
                        lock(&self.timers).create_alarm(title, hour, minute, second, seconds)?;
                    (created, seconds)
                } else {
                    let now = local_date("+%H:%M:%S").ok_or_else(|| {
                        ToolError::new(ErrorCode::Unavailable, "could not read current time.")
                    })?;
                    let (hour, minute, second, seconds) =
                        datetime::clock_alarm_from_now(&now, when).ok_or_else(|| {
                            ToolError::new(
                                ErrorCode::InvalidArgument,
                                "could not understand the wake-up time.",
                            )
                            .with_field("when")
                        })?;
                    let created =
                        lock(&self.timers).create_alarm(title, hour, minute, second, seconds)?;
                    (created, seconds)
                }
            }
            _ => {
                return Err(ToolError::new(
                    ErrorCode::InvalidArgument,
                    "could not understand the wake-up time.",
                )
                .with_field("when"))
            }
        };
        let timer = created.get("timer").cloned().unwrap_or(Value::Null);
        Ok(json!({
            "timer": timer,
            "wake_in": datetime::format_duration_human(seconds)
        }))
    }
}
