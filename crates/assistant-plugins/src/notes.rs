use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use assistant_capabilities::{
    NotesAppendArgs, NotesCreateArgs, NotesGetArgs, NotesListArgs, NotesSearchArgs, NotesStore,
};
use assistant_contract::{
    help_response, parse_tool_args, strict_schema, tool_metadata, ErrorCode, HelpArgs, Manifest,
    PackageMetadata, Permission, Plugin, RiskClass, Runtime, ToolError, ToolResult,
};
use serde_json::Value;

use crate::BuiltinTool;

pub struct NotesPlugin {
    store: Arc<Mutex<NotesStore>>,
    metadata: PackageMetadata,
}

impl NotesPlugin {
    pub fn open(db_path: impl Into<PathBuf>) -> io::Result<Self> {
        Ok(Self::from_store(Arc::new(Mutex::new(NotesStore::open(
            db_path,
        )?))))
    }

    /// Use a shared notes store (same state as the WASM host capability bridge).
    pub fn from_store(store: Arc<Mutex<NotesStore>>) -> Self {
        Self {
            store,
            metadata: notes_metadata(),
        }
    }

    pub fn db_path(&self) -> PathBuf {
        lock(&self.store).db_path().to_path_buf()
    }
}

impl Plugin for NotesPlugin {
    fn metadata(&self) -> PackageMetadata {
        self.metadata.clone()
    }

    fn call(&mut self, tool: &str, arguments: Value) -> ToolResult {
        let Some(parsed) = BuiltinTool::parse(tool) else {
            return unknown_tool(&self.metadata, tool);
        };
        match parsed {
            BuiltinTool::NotesHelp => help_response(&self.metadata, arguments),
            BuiltinTool::NotesList => parse_tool_args(BuiltinTool::NotesList.as_str(), arguments)
                .map_or_else(failure, |args: NotesListArgs| {
                    to_result(lock(&self.store).list(args))
                }),
            BuiltinTool::NotesSearch => {
                parse_tool_args(BuiltinTool::NotesSearch.as_str(), arguments)
                    .map_or_else(failure, |args: NotesSearchArgs| {
                        to_result(lock(&self.store).search(args))
                    })
            }
            BuiltinTool::NotesGet => parse_tool_args(BuiltinTool::NotesGet.as_str(), arguments)
                .map_or_else(failure, |args: NotesGetArgs| {
                    to_result(lock(&self.store).get(args))
                }),
            BuiltinTool::NotesCreate => {
                parse_tool_args(BuiltinTool::NotesCreate.as_str(), arguments)
                    .map_or_else(failure, |args: NotesCreateArgs| {
                        to_result(lock(&self.store).create(args))
                    })
            }
            BuiltinTool::NotesAppend => {
                parse_tool_args(BuiltinTool::NotesAppend.as_str(), arguments)
                    .map_or_else(failure, |args: NotesAppendArgs| {
                        to_result(lock(&self.store).append(args))
                    })
            }
            other => unknown_tool(&self.metadata, other.as_str()),
        }
    }
}

fn lock(store: &Mutex<NotesStore>) -> std::sync::MutexGuard<'_, NotesStore> {
    store
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn to_result(result: Result<Value, ToolError>) -> ToolResult {
    match result {
        Ok(data) => ToolResult::success(data),
        Err(error) => ToolResult::failure(error),
    }
}

fn failure(error: ToolError) -> ToolResult {
    ToolResult::failure(error)
}

fn unknown_tool(metadata: &PackageMetadata, tool: &str) -> ToolResult {
    let id = &metadata.manifest.id;
    let available = metadata
        .tools
        .iter()
        .map(|item| item.name.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    failure(
        ToolError::new(
            ErrorCode::NotFound,
            format!("unknown {id} tool `{tool}`. Available {id} tools: {available}."),
        )
        .with_hint(format!(
            "use one of the listed tools or call `{id}_help` for usage and examples; do not invent tool names."
        ))
        .retryable(false),
    )
}

pub fn notes_metadata() -> PackageMetadata {
    let mut manifest = Manifest::new(
        "notes",
        "Notes",
        Runtime::Wasm,
        ["wasm32"],
        [Permission::NotesRead, Permission::NotesWrite],
    );
    manifest.description =
        "Read and append notes in the Sailfish OS Jolla Notes SQLite database. Call notes_help for detailed usage, examples and error guidance. No delete tool in v1."
            .to_string();
    manifest.entry = Some("notes.wasm".to_string());

    let tools = vec![
        tool_metadata(
            BuiltinTool::NotesHelp.as_str(),
            "Show usage docs (arguments, examples, errors) for notes tools. Call when unsure how to call a notes tool; optional `tool` filter.",
            strict_schema::<HelpArgs>(),
            RiskClass::Read,
            &[],
            true,
            false,
            true,
            false,
        ),
        tool_metadata(
            BuiltinTool::NotesList.as_str(),
            "List Jolla Notes notes ordered by page, up to the given limit. Use returned ids for notes_get/notes_append.",
            strict_schema::<NotesListArgs>(),
            RiskClass::Read,
            &[Permission::NotesRead],
            true,
            false,
            true,
            false,
        ),
        tool_metadata(
            BuiltinTool::NotesSearch.as_str(),
            "Search Jolla Notes note bodies for a non-empty query string. Returns matching ids.",
            strict_schema::<NotesSearchArgs>(),
            RiskClass::Read,
            &[Permission::NotesRead],
            true,
            false,
            true,
            false,
        ),
        tool_metadata(
            BuiltinTool::NotesGet.as_str(),
            "Get one Jolla Notes note by numeric id from notes_list, notes_search or notes_create.",
            strict_schema::<NotesGetArgs>(),
            RiskClass::Read,
            &[Permission::NotesRead],
            true,
            false,
            true,
            false,
        ),
        tool_metadata(
            BuiltinTool::NotesCreate.as_str(),
            "Create a new note at the top of Jolla Notes. The body is required; the first line becomes the display title.",
            strict_schema::<NotesCreateArgs>(),
            RiskClass::Write,
            &[Permission::NotesWrite],
            false,
            false,
            false,
            false,
        ),
        tool_metadata(
            BuiltinTool::NotesAppend.as_str(),
            "Append plain text to an existing Jolla Notes note id, adding a newline first if needed. Get ids from notes_list or notes_search.",
            strict_schema::<NotesAppendArgs>(),
            RiskClass::Write,
            &[Permission::NotesWrite],
            false,
            false,
            false,
            false,
        ),
    ];

    PackageMetadata::new(manifest, tools)
}
