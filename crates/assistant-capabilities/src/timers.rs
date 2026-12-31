use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

use assistant_contract::{ErrorCode, ToolError};
use assistant_extension_sdk::humanize::{
    is_wakeup_title, timer_labels, TIMER_KIND_ALARM, TIMER_KIND_COUNTDOWN,
};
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
    /// Internal timer id returned by `timers_create` or `timers_list`.
    pub id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EmptyArgs {}

fn default_timer_kind() -> String {
    TIMER_KIND_COUNTDOWN.to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Timer {
    pub id: String,
    pub title: String,
    pub duration_seconds: u64,
    pub state: String,
    #[serde(default = "default_timer_kind")]
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub initial_duration_seconds: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alarm_time_seconds: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_ms: Option<u64>,
}

impl Timer {
    fn is_wake_alarm(&self) -> bool {
        self.kind == TIMER_KIND_ALARM
            || self.alarm_time_seconds.is_some()
            || is_wakeup_title(&self.title)
    }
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
    last_created_ms: u64,
}

impl MemoryTimerBackend {
    pub fn new() -> Self {
        Self {
            timers: BTreeMap::new(),
            next_id: 1,
            last_created_ms: 0,
        }
    }

    fn next_timer_id(&mut self) -> String {
        let id = format!("t{}", self.next_id);
        self.next_id += 1;
        id
    }

    fn next_created_ms(&mut self) -> u64 {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_millis() as u64)
            .unwrap_or(0);
        let stamp = now.max(self.last_created_ms.saturating_add(1));
        self.last_created_ms = stamp;
        stamp
    }
}

impl TimerBackend for MemoryTimerBackend {
    fn create(&mut self, title: &str, duration_seconds: u64) -> Result<Timer, ToolError> {
        let id = self.next_timer_id();
        let created_ms = self.next_created_ms();
        let timer = Timer {
            id: id.clone(),
            title: title.to_string(),
            duration_seconds,
            state: "active".to_string(),
            kind: TIMER_KIND_COUNTDOWN.to_string(),
            initial_duration_seconds: Some(duration_seconds),
            alarm_time_seconds: None,
            created_ms: Some(created_ms),
        };
        self.timers.insert(id, timer.clone());
        Ok(timer)
    }

    fn create_alarm(
        &mut self,
        title: &str,
        hour: u32,
        minute: u32,
        second: u32,
        duration_seconds: u64,
    ) -> Result<Timer, ToolError> {
        if hour > 23 || minute > 59 || second > 59 {
            return Err(
                ToolError::new(ErrorCode::InvalidArgument, "alarm time is out of range.")
                    .with_field("when"),
            );
        }
        let id = self.next_timer_id();
        let created_ms = self.next_created_ms();
        let timer = Timer {
            id: id.clone(),
            title: title.to_string(),
            duration_seconds,
            state: "active".to_string(),
            kind: TIMER_KIND_ALARM.to_string(),
            initial_duration_seconds: None,
            alarm_time_seconds: Some(
                u64::from(hour) * 3600 + u64::from(minute) * 60 + u64::from(second),
            ),
            created_ms: Some(created_ms),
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
                    "call `timers_list` to get currently active timers; do not guess timer ids.",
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
                        "call `timers_list` to get currently active timers; do not guess timer ids.",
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
        let enriched = self.enrich_timer(&timer);
        Ok(json!({ "timer": enriched }))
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
        let enriched = self.enrich_timer(&timer);
        Ok(json!({ "timer": enriched }))
    }

    pub fn list(&self) -> Result<Value, ToolError> {
        let timers: Vec<Timer> = self
            .all_timers()?
            .into_iter()
            .filter(|timer| {
                if timer.is_wake_alarm() {
                    is_live_alarm(timer)
                } else {
                    is_live_countdown(timer)
                }
            })
            .collect();
        Ok(json!({ "timers": enrich_timers(&timers) }))
    }

    pub fn list_timers(&self) -> Result<Value, ToolError> {
        let timers: Vec<Timer> = self
            .all_timers()?
            .into_iter()
            .filter(|timer| !timer.is_wake_alarm() && is_live_countdown(timer))
            .collect();
        Ok(json!({ "timers": enrich_timers(&timers) }))
    }

    pub fn list_alarms(&self) -> Result<Value, ToolError> {
        let alarms: Vec<Timer> = self
            .all_timers()?
            .into_iter()
            .filter(|timer| timer.is_wake_alarm() && is_live_alarm(timer))
            .collect();
        Ok(json!({ "alarms": enrich_timers(&alarms) }))
    }

    pub fn get(&self, args: TimerIdArgs) -> Result<Value, ToolError> {
        let timer = self.backend.get(&args.id)?;
        let enriched = self.enrich_timer(&timer);
        Ok(json!({ "timer": enriched }))
    }

    pub fn get_timer(&self, args: TimerIdArgs) -> Result<Value, ToolError> {
        let timer = self.backend.get(&args.id)?;
        if timer.is_wake_alarm() {
            return Err(not_found_for("timer", &args.id));
        }
        let context: Vec<Timer> = self
            .all_timers()?
            .into_iter()
            .filter(|item| !item.is_wake_alarm())
            .collect();
        let enriched = enrich_timer_in_context(&timer, &context);
        Ok(json!({ "timer": enriched }))
    }

    pub fn get_alarm(&self, args: TimerIdArgs) -> Result<Value, ToolError> {
        let timer = self.backend.get(&args.id)?;
        if !timer.is_wake_alarm() {
            return Err(not_found_for("alarm", &args.id));
        }
        let context: Vec<Timer> = self
            .all_timers()?
            .into_iter()
            .filter(Timer::is_wake_alarm)
            .collect();
        let enriched = enrich_timer_in_context(&timer, &context);
        Ok(json!({ "alarm": enriched }))
    }

    pub fn cancel(&mut self, args: TimerIdArgs) -> Result<Value, ToolError> {
        let timer = self.backend.get(&args.id)?;
        let enriched = self.enrich_timer(&timer);
        let label = enriched.get("label").cloned();
        self.backend.cancel(&args.id)?;
        Ok(json!({
            "id": args.id,
            "cancelled": true,
            "timer": enriched,
            "label": label
        }))
    }

    pub fn cancel_timer(&mut self, args: TimerIdArgs) -> Result<Value, ToolError> {
        let timer = self.backend.get(&args.id)?;
        if timer.is_wake_alarm() {
            return Err(not_found_for("timer", &args.id));
        }
        let context: Vec<Timer> = self
            .all_timers()?
            .into_iter()
            .filter(|item| !item.is_wake_alarm())
            .collect();
        let enriched = enrich_timer_in_context(&timer, &context);
        let label = enriched.get("label").cloned();
        self.backend.cancel(&args.id)?;
        Ok(json!({
            "id": args.id,
            "cancelled": true,
            "timer": enriched,
            "label": label
        }))
    }

    pub fn cancel_alarm(&mut self, args: TimerIdArgs) -> Result<Value, ToolError> {
        let timer = self.backend.get(&args.id)?;
        if !timer.is_wake_alarm() {
            return Err(not_found_for("alarm", &args.id));
        }
        let context: Vec<Timer> = self
            .all_timers()?
            .into_iter()
            .filter(Timer::is_wake_alarm)
            .collect();
        let enriched = enrich_timer_in_context(&timer, &context);
        let label = enriched.get("label").cloned();
        self.backend.cancel(&args.id)?;
        Ok(json!({
            "id": args.id,
            "cancelled": true,
            "alarm": enriched,
            "label": label
        }))
    }

    fn all_timers(&self) -> Result<Vec<Timer>, ToolError> {
        let mut timers = self.backend.list()?;
        sort_timers(&mut timers);
        Ok(timers)
    }

    fn enrich_timer(&self, timer: &Timer) -> Value {
        let context = self.backend.list().unwrap_or_default();
        enrich_timer_in_context(timer, &context)
    }
}

fn not_found_for(noun: &str, id: &str) -> ToolError {
    ToolError::new(ErrorCode::NotFound, format!("{noun} `{id}` was not found."))
        .with_field("id")
        .with_hint(format!(
            "call `<resource>_list` to get active {noun}s; do not guess ids."
        ))
}

fn enrich_timer_in_context(timer: &Timer, context: &[Timer]) -> Value {
    let mut timers = context.to_vec();
    if !timers.iter().any(|item| item.id == timer.id) {
        timers.push(timer.clone());
    }
    sort_timers(&mut timers);
    let label = enrich_timers(&timers)
        .into_iter()
        .find(|value| value.get("id").and_then(Value::as_str) == Some(timer.id.as_str()))
        .and_then(|value| {
            value
                .get("label")
                .and_then(Value::as_str)
                .map(str::to_string)
        });
    let mut value = timer_to_json(timer);
    if let (Some(label), Some(object)) = (label, value.as_object_mut()) {
        object.insert("label".to_string(), Value::String(label));
    }
    value
}

fn is_live_countdown(timer: &Timer) -> bool {
    timer.duration_seconds > 0
}

fn is_live_alarm(timer: &Timer) -> bool {
    timer.kind == TIMER_KIND_ALARM || timer.duration_seconds > 0
}

fn sort_timers(timers: &mut [Timer]) {
    timers.sort_by(|left, right| {
        left.created_ms
            .unwrap_or(0)
            .cmp(&right.created_ms.unwrap_or(0))
            .then_with(|| left.id.cmp(&right.id))
    });
}

fn timer_to_json(timer: &Timer) -> Value {
    serde_json::to_value(timer).unwrap_or_else(|_| json!({}))
}

fn enrich_timers(timers: &[Timer]) -> Vec<Value> {
    let mut values: Vec<Value> = timers.iter().map(timer_to_json).collect();
    let labels = timer_labels(&values);
    for (value, label) in values.iter_mut().zip(labels) {
        if let Some(object) = value.as_object_mut() {
            object.insert("label".to_string(), Value::String(label));
        }
    }
    values
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expired_countdowns_are_not_listed_as_active() {
        let expired = Timer {
            id: "timed:1".into(),
            title: "Timer".into(),
            duration_seconds: 0,
            state: "active".into(),
            kind: TIMER_KIND_COUNTDOWN.into(),
            initial_duration_seconds: Some(80),
            alarm_time_seconds: None,
            created_ms: Some(1),
        };
        let live = Timer {
            id: "timed:2".into(),
            title: "Timer".into(),
            duration_seconds: 30,
            state: "active".into(),
            kind: TIMER_KIND_COUNTDOWN.into(),
            initial_duration_seconds: Some(80),
            alarm_time_seconds: None,
            created_ms: Some(2),
        };
        assert!(!is_live_countdown(&expired));
        assert!(is_live_countdown(&live));
    }
}
