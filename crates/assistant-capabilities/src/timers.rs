use std::collections::BTreeMap;

use assistant_contract::{ErrorCode, ToolError};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TimerCreateArgs {
    /// Short title describing the timer.
    pub title: String,
    /// Positive duration in seconds.
    pub duration_seconds: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TimerIdArgs {
    /// Timer id returned by `timers_create` or `timers_list`.
    pub id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EmptyArgs {}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Timer {
    pub id: String,
    pub title: String,
    pub duration_seconds: u64,
    pub state: String,
}

/// Backend for timer operations. Implementations can be in-memory (PC) or timed-backed (Sailfish).
pub trait TimerBackend: Send {
    fn create(&mut self, title: &str, duration_seconds: u64) -> Result<Timer, ToolError>;
    /// Create a clock alarm (hour/minute/second in local time). Implementations
    /// without native alarm support fall back to a countdown timer.
    fn create_alarm(
        &mut self,
        title: &str,
        hour: u32,
        minute: u32,
        second: u32,
        duration_seconds: u64,
    ) -> Result<Timer, ToolError> {
        let _ = (hour, minute, second);
        self.create(title, duration_seconds)
    }
    fn list(&self) -> Result<Vec<Timer>, ToolError>;
    fn get(&self, id: &str) -> Result<Timer, ToolError>;
    fn cancel(&mut self, id: &str) -> Result<(), ToolError>;
}

#[derive(Debug, Default)]
pub struct MemoryTimerBackend {
    timers: BTreeMap<String, Timer>,
    next_id: u64,
}

impl MemoryTimerBackend {
    pub fn new() -> Self {
        Self {
            timers: BTreeMap::new(),
            next_id: 1,
        }
    }
}

impl TimerBackend for MemoryTimerBackend {
    fn create(&mut self, title: &str, duration_seconds: u64) -> Result<Timer, ToolError> {
        let id = format!("t{}", self.next_id);
        self.next_id += 1;
        let timer = Timer {
            id: id.clone(),
            title: title.to_string(),
            duration_seconds,
            state: "active".to_string(),
        };
        self.timers.insert(id, timer.clone());
        Ok(timer)
    }

    fn list(&self) -> Result<Vec<Timer>, ToolError> {
        Ok(self.timers.values().cloned().collect())
    }

    fn get(&self, id: &str) -> Result<Timer, ToolError> {
        self.timers.get(id).cloned().ok_or_else(|| {
            ToolError::new(ErrorCode::NotFound, format!("timer `{id}` was not found."))
                .with_field("id")
                .with_hint(
                    "call `timers_list` to get currently active timer ids; do not guess ids.",
                )
        })
    }

    fn cancel(&mut self, id: &str) -> Result<(), ToolError> {
        if self.timers.remove(id).is_some() {
            Ok(())
        } else {
            Err(
                ToolError::new(ErrorCode::NotFound, format!("timer `{id}` was not found."))
                    .with_field("id")
                    .with_hint(
                        "call `timers_list` to get currently active timer ids; do not guess ids.",
                    ),
            )
        }
    }
}

fn validate_title(title: &str) -> Result<&str, ToolError> {
    let title = title.trim();
    if title.is_empty() || title.chars().count() > 120 {
        return Err(ToolError::new(
            ErrorCode::InvalidArgument,
            "`timers_create` argument `title` must be 1..=120 characters.",
        )
        .with_field("title")
        .with_hint("provide a short non-empty title (at most 120 characters) and retry.")
        .retryable(true));
    }
    Ok(title)
}

pub struct TimerStore {
    backend: Box<dyn TimerBackend>,
}

impl Default for TimerStore {
    fn default() -> Self {
        Self::new()
    }
}

impl TimerStore {
    pub fn new() -> Self {
        Self::with_backend(Box::new(MemoryTimerBackend::new()))
    }

    pub fn with_backend(backend: Box<dyn TimerBackend>) -> Self {
        Self { backend }
    }

    pub fn create(&mut self, args: TimerCreateArgs) -> Result<Value, ToolError> {
        let title = validate_title(&args.title)?;
        if args.duration_seconds == 0 {
            return Err(
                ToolError::new(
                    ErrorCode::InvalidArgument,
                    format!(
                        "`timers_create` argument `duration_seconds` must be a positive integer (got {}).",
                        args.duration_seconds
                    ),
                )
                .with_field("duration_seconds")
                .with_hint("provide duration_seconds > 0 (for example 60 for one minute) and retry.")
                .retryable(true),
            );
        }
        let timer = self.backend.create(title, args.duration_seconds)?;
        Ok(json!({ "timer": timer }))
    }

    pub fn create_alarm(
        &mut self,
        title: &str,
        hour: u32,
        minute: u32,
        second: u32,
        duration_seconds: u64,
    ) -> Result<Value, ToolError> {
        let title = validate_title(title)?;
        if hour > 23 || minute > 59 || second > 59 {
            return Err(
                ToolError::new(ErrorCode::InvalidArgument, "alarm time is out of range.")
                    .with_field("when"),
            );
        }
        if duration_seconds == 0 {
            return Err(
                ToolError::new(ErrorCode::InvalidArgument, "alarm must be in the future.")
                    .with_field("when"),
            );
        }
        let timer = self
            .backend
            .create_alarm(title, hour, minute, second, duration_seconds)?;
        Ok(json!({ "timer": timer }))
    }

    pub fn list(&self) -> Result<Value, ToolError> {
        let timers = self.backend.list()?;
        Ok(json!({ "timers": timers }))
    }

    pub fn get(&self, args: TimerIdArgs) -> Result<Value, ToolError> {
        let timer = self.backend.get(&args.id)?;
        Ok(json!({ "timer": timer }))
    }

    pub fn cancel(&mut self, args: TimerIdArgs) -> Result<Value, ToolError> {
        self.backend.cancel(&args.id)?;
        Ok(json!({ "id": args.id, "cancelled": true }))
    }
}
