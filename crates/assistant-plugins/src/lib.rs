pub mod notes;
pub mod timers;

pub use notes::{notes_metadata, NotesPlugin};
pub use timers::{timers_metadata, TimersPlugin};

use assistant_contract::PackageMetadata;

/// Metadata for all built-in reference plugins (used by `mcp-lint` and export tool).
pub fn builtin_metadata() -> Vec<PackageMetadata> {
    vec![timers_metadata(), notes_metadata()]
}
