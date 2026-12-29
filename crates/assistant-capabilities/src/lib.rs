pub mod notes;
pub mod timed;
pub mod timers;

pub use notes::{
    jolla_notes_db_path, NotesAppendArgs, NotesCreateArgs, NotesGetArgs, NotesListArgs,
    NotesSearchArgs, NotesStore,
};
pub use timed::{CommandRunner, SystemCommandRunner, TimedBackend};
pub use timers::{
    EmptyArgs, MemoryTimerBackend, Timer, TimerBackend, TimerCreateArgs, TimerIdArgs, TimerStore,
};

use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use assistant_contract::{parse_args, Capability, ErrorCode, ToolError, ToolResult};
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
        let result: Result<Value, ToolError> = match capability {
            Capability::TimersCreate => {
                parse_args(arguments).and_then(|args| lock(&self.timers).create(args))
            }
            Capability::TimersList => {
                parse_args(arguments).and_then(|_args: EmptyArgs| lock(&self.timers).list())
            }
            Capability::TimersGet => {
                parse_args(arguments).and_then(|args| lock(&self.timers).get(args))
            }
            Capability::TimersCancel => {
                parse_args(arguments).and_then(|args| lock(&self.timers).cancel(args))
            }
            Capability::NotesList => {
                parse_args(arguments).and_then(|args| lock(&self.notes).list(args))
            }
            Capability::NotesSearch => {
                parse_args(arguments).and_then(|args| lock(&self.notes).search(args))
            }
            Capability::NotesGet => {
                parse_args(arguments).and_then(|args| lock(&self.notes).get(args))
            }
            Capability::NotesCreate => {
                parse_args(arguments).and_then(|args| lock(&self.notes).create(args))
            }
            Capability::NotesAppend => {
                parse_args(arguments).and_then(|args| lock(&self.notes).append(args))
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

/// Error helper used by capability backends.
pub fn unknown_capability_error(capability: &str) -> ToolError {
    ToolError::new(
        ErrorCode::NotFound,
        format!("unknown capability `{capability}`"),
    )
    .retryable(false)
}
