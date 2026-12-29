pub mod notes;
pub mod timed;
pub mod timers;

pub use notes::{
    jolla_notes_db_path, NotesAppendArgs, NotesCreateArgs, NotesGetArgs, NotesListArgs,
    NotesRemoveTextArgs, NotesSearchArgs, NotesStore,
};
pub use timed::{CommandRunner, SystemCommandRunner, TimedBackend};
pub use timers::{
    EmptyArgs, MemoryTimerBackend, Timer, TimerBackend, TimerCreateArgs, TimerIdArgs, TimerStore,
};

use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use assistant_contract::{parse_tool_args, Capability, ErrorCode, ToolError, ToolResult};
use serde_json::Value;

/// Shared capability implementations used by built-in plugins and the WASM host bridge.
#[derive(Clone)]
pub struct HostCapabilities {
    pub timers: Arc<Mutex<TimerStore>>,
    pub notes: Arc<Mutex<NotesStore>>,
}

impl HostCapabilities {
    pub fn new(notes_db: impl Into<PathBuf>) -> io::Result<Self> {
        Ok(Self::from_parts(
            Arc::new(Mutex::new(TimerStore::new())),
            Arc::new(Mutex::new(NotesStore::open(notes_db)?)),
        ))
    }

    pub fn from_parts(timers: Arc<Mutex<TimerStore>>, notes: Arc<Mutex<NotesStore>>) -> Self {
        Self { timers, notes }
    }

    pub fn dispatch(&mut self, capability: Capability, arguments: Value) -> ToolResult {
        let tool_name = capability_tool_name(capability);
        let result: Result<Value, ToolError> =
            match capability {
                Capability::TimersCreate => parse_tool_args(tool_name, arguments)
                    .and_then(|args| lock(&self.timers).create(args)),
                Capability::TimersList => parse_tool_args::<EmptyArgs>(tool_name, arguments)
                    .and_then(|_args| lock(&self.timers).list()),
                Capability::TimersGet => parse_tool_args(tool_name, arguments)
                    .and_then(|args| lock(&self.timers).get(args)),
                Capability::TimersCancel => parse_tool_args(tool_name, arguments)
                    .and_then(|args| lock(&self.timers).cancel(args)),
                Capability::NotesList => parse_tool_args(tool_name, arguments)
                    .and_then(|args| lock(&self.notes).list(args)),
                Capability::NotesSearch => parse_tool_args(tool_name, arguments)
                    .and_then(|args| lock(&self.notes).search(args)),
                Capability::NotesGet => parse_tool_args(tool_name, arguments)
                    .and_then(|args| lock(&self.notes).get(args)),
                Capability::NotesCreate => parse_tool_args(tool_name, arguments)
                    .and_then(|args| lock(&self.notes).create(args)),
                Capability::NotesAppend => parse_tool_args(tool_name, arguments)
                    .and_then(|args| lock(&self.notes).append(args)),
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

fn capability_tool_name(capability: Capability) -> &'static str {
    match capability {
        Capability::TimersCreate => "timers_create",
        Capability::TimersList => "timers_list",
        Capability::TimersGet => "timers_get",
        Capability::TimersCancel => "timers_cancel",
        Capability::NotesList => "notes_list",
        Capability::NotesSearch => "notes_search",
        Capability::NotesGet => "notes_get",
        Capability::NotesCreate => "notes_create",
        Capability::NotesAppend => "notes_append",
    }
}

/// Error helper used by capability backends.
pub fn unknown_capability_error(capability: &str) -> ToolError {
    let known = [
        Capability::TimersCreate,
        Capability::TimersList,
        Capability::TimersGet,
        Capability::TimersCancel,
        Capability::NotesList,
        Capability::NotesSearch,
        Capability::NotesGet,
        Capability::NotesCreate,
        Capability::NotesAppend,
    ]
    .into_iter()
    .map(|cap| cap.as_str())
    .collect::<Vec<_>>()
    .join(", ");
    ToolError::new(
        ErrorCode::NotFound,
        format!("unknown capability `{capability}`. Known capabilities: {known}."),
    )
    .with_hint("use one of the known capabilities or fix the plugin manifest/SDK call; do not retry the same capability.")
    .retryable(false)
}
