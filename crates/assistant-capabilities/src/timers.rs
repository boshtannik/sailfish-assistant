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

#[derive(Debug, Default)]
pub struct TimerStore {
    timers: BTreeMap<String, Timer>,
    next_id: u64,
}

impl TimerStore {
    pub fn new() -> Self {
        Self {
            timers: BTreeMap::new(),
            next_id: 1,
        }
    }

    pub fn create(&mut self, args: TimerCreateArgs) -> Result<Value, ToolError> {
        let title = args.title.trim();
        if title.is_empty() || title.chars().count() > 120 {
            return Err(ToolError::new(
                ErrorCode::InvalidArgument,
                "title must be 1..=120 characters",
            )
            .with_field("title")
            .retryable(true));
        }
        if args.duration_seconds == 0 {
            return Err(ToolError::new(
                ErrorCode::InvalidArgument,
                "duration_seconds must be a positive integer",
            )
            .with_field("duration_seconds")
            .retryable(true));
        }

        let id = format!("t{}", self.next_id);
        self.next_id += 1;
        let timer = Timer {
            id: id.clone(),
            title: title.to_string(),
            duration_seconds: args.duration_seconds,
            state: "active".to_string(),
        };
        self.timers.insert(id, timer.clone());
        Ok(json!({ "timer": timer }))
    }

    pub fn list(&self) -> Value {
        let timers: Vec<&Timer> = self.timers.values().collect();
        json!({ "timers": timers })
    }

    pub fn get(&self, args: TimerIdArgs) -> Result<Value, ToolError> {
        match self.timers.get(&args.id) {
            Some(timer) => Ok(json!({ "timer": timer })),
            None => Err(ToolError::new(
                ErrorCode::NotFound,
                format!("timer `{}` was not found", args.id),
            )
            .with_field("id")),
        }
    }

    pub fn cancel(&mut self, args: TimerIdArgs) -> Result<Value, ToolError> {
        match self.timers.remove(&args.id) {
            Some(_) => Ok(json!({ "id": args.id, "cancelled": true })),
            None => Err(ToolError::new(
                ErrorCode::NotFound,
                format!("timer `{}` was not found", args.id),
            )
            .with_field("id")),
        }
    }
}
