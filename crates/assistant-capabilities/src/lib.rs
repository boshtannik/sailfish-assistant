pub mod notes;
pub mod timed;
pub mod timers;

pub use notes::{
    NotesAppendArgs, NotesCreateArgs, NotesGetArgs, NotesListArgs, NotesSearchArgs, NotesStore,
};
pub use timed::{CommandRunner, SystemCommandRunner, TimedBackend};
pub use timers::{
    EmptyArgs, MemoryTimerBackend, Timer, TimerBackend, TimerCreateArgs, TimerIdArgs, TimerStore,
};

use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use assistant_contract::{parse_args, ErrorCode, ToolError, ToolResult};
use serde_json::Value;

/// Shared capability implementations used by built-in plugins and the WASM host bridge.
#[derive(Clone)]
pub struct HostCapabilities {
    pub timers: Arc<Mutex<TimerStore>>,
    pub notes: Arc<Mutex<NotesStore>>,
}

impl HostCapabilities {
    pub fn new(notes_root: impl Into<PathBuf>) -> io::Result<Self> {
        Ok(Self::from_parts(
            Arc::new(Mutex::new(TimerStore::new())),
            Arc::new(Mutex::new(NotesStore::open(notes_root)?)),
        ))
    }

    pub fn from_parts(timers: Arc<Mutex<TimerStore>>, notes: Arc<Mutex<NotesStore>>) -> Self {
        Self { timers, notes }
    }

    /// Required permission for a capability name, or `None` if the capability is unknown.
    pub fn required_permission(capability: &str) -> Option<&'static str> {
        match capability {
            "timers.create" | "timers.cancel" => Some("timers.write"),
            "timers.list" | "timers.get" => Some("timers.read"),
            "notes.create" | "notes.append" => Some("notes.write"),
            "notes.list" | "notes.search" | "notes.get" => Some("notes.read"),
            _ => None,
        }
    }

    pub fn is_write_capability(capability: &str) -> bool {
        matches!(
            Self::required_permission(capability),
            Some(permission) if permission.ends_with(".write")
        )
    }

    pub fn dispatch(&mut self, capability: &str, arguments: Value) -> ToolResult {
        let result: Result<Value, ToolError> = match capability {
            "timers.create" => {
                parse_args(arguments).and_then(|args| lock(&self.timers).create(args))
            }
            "timers.list" => {
                parse_args(arguments).and_then(|_args: EmptyArgs| lock(&self.timers).list())
            }
            "timers.get" => parse_args(arguments).and_then(|args| lock(&self.timers).get(args)),
            "timers.cancel" => {
                parse_args(arguments).and_then(|args| lock(&self.timers).cancel(args))
            }
            "notes.list" => parse_args(arguments).and_then(|args| lock(&self.notes).list(args)),
            "notes.search" => parse_args(arguments).and_then(|args| lock(&self.notes).search(args)),
            "notes.get" => parse_args(arguments).and_then(|args| lock(&self.notes).get(args)),
            "notes.create" => parse_args(arguments).and_then(|args| lock(&self.notes).create(args)),
            "notes.append" => parse_args(arguments).and_then(|args| lock(&self.notes).append(args)),
            _ => {
                return ToolResult::failure(
                    ToolError::new(
                        ErrorCode::NotFound,
                        format!("unknown capability `{capability}`"),
                    )
                    .retryable(false),
                );
            }
        };
        match result {
            Ok(data) => ToolResult::success(data),
            Err(error) => ToolResult::failure(error),
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}
