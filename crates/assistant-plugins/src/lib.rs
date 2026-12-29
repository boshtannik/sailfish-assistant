pub mod notes;
pub mod timers;

pub use notes::{notes_metadata, NotesPlugin};
pub use timers::{timers_metadata, TimersPlugin};

use assistant_contract::PackageMetadata;

/// Every tool exposed by the built-in reference plugins.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BuiltinTool {
    TimersHelp,
    TimersCreate,
    TimersList,
    TimersGet,
    TimersCancel,
    NotesHelp,
    NotesList,
    NotesSearch,
    NotesGet,
    NotesCreate,
    NotesAppend,
}

impl BuiltinTool {
    pub const ALL: [BuiltinTool; 11] = [
        BuiltinTool::TimersHelp,
        BuiltinTool::TimersCreate,
        BuiltinTool::TimersList,
        BuiltinTool::TimersGet,
        BuiltinTool::TimersCancel,
        BuiltinTool::NotesHelp,
        BuiltinTool::NotesList,
        BuiltinTool::NotesSearch,
        BuiltinTool::NotesGet,
        BuiltinTool::NotesCreate,
        BuiltinTool::NotesAppend,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            BuiltinTool::TimersHelp => "timers_help",
            BuiltinTool::TimersCreate => "timers_create",
            BuiltinTool::TimersList => "timers_list",
            BuiltinTool::TimersGet => "timers_get",
            BuiltinTool::TimersCancel => "timers_cancel",
            BuiltinTool::NotesHelp => "notes_help",
            BuiltinTool::NotesList => "notes_list",
            BuiltinTool::NotesSearch => "notes_search",
            BuiltinTool::NotesGet => "notes_get",
            BuiltinTool::NotesCreate => "notes_create",
            BuiltinTool::NotesAppend => "notes_append",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        BuiltinTool::ALL
            .into_iter()
            .find(|tool| tool.as_str() == value)
    }
}

/// Metadata for all built-in reference plugins (used by `mcp-lint` and export tool).
pub fn builtin_metadata() -> Vec<PackageMetadata> {
    vec![timers_metadata(), notes_metadata()]
}
