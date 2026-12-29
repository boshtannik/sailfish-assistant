pub mod notes;
pub mod timers;

pub use notes::{
    NotesAppendArgs, NotesCreateArgs, NotesGetArgs, NotesListArgs, NotesSearchArgs, NotesStore,
};
pub use timers::{EmptyArgs, Timer, TimerCreateArgs, TimerIdArgs, TimerStore};

use std::io;
use std::path::PathBuf;

use assistant_contract::{parse_args, ErrorCode, ToolError, ToolResult};
use serde_json::Value;

/// Shared capability implementations used by built-in plugins and the WASM host bridge.
pub struct HostCapabilities {
    pub timers: TimerStore,
    pub notes: NotesStore,
}

impl HostCapabilities {
    pub fn new(notes_root: impl Into<PathBuf>) -> io::Result<Self> {
        Ok(Self {
            timers: TimerStore::new(),
            notes: NotesStore::open(notes_root)?,
        })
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
            "timers.create" => parse_args(arguments).and_then(|args| self.timers.create(args)),
            "timers.list" => parse_args(arguments).map(|_args: EmptyArgs| self.timers.list()),
            "timers.get" => parse_args(arguments).and_then(|args| self.timers.get(args)),
            "timers.cancel" => parse_args(arguments).and_then(|args| self.timers.cancel(args)),
            "notes.list" => parse_args(arguments).and_then(|args| self.notes.list(args)),
            "notes.search" => parse_args(arguments).and_then(|args| self.notes.search(args)),
            "notes.get" => parse_args(arguments).and_then(|args| self.notes.get(args)),
            "notes.create" => parse_args(arguments).and_then(|args| self.notes.create(args)),
            "notes.append" => parse_args(arguments).and_then(|args| self.notes.append(args)),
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
