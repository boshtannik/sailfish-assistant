use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use assistant_capabilities::{
    NotesAppendArgs, NotesCreateArgs, NotesGetArgs, NotesListArgs, NotesSearchArgs, NotesStore,
};
use assistant_contract::{
    parse_args, render_help, strict_schema, tool_metadata, ErrorCode, Manifest, PackageMetadata,
    Permission, Plugin, RiskClass, Runtime, ToolError, ToolResult,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::BuiltinTool;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct HelpArgs {
    /// Optional tool name (e.g. `notes_list`) to show only that tool's docs.
    tool: Option<String>,
}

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

    fn help(&self, args: HelpArgs) -> ToolResult {
        ToolResult::success(json!({
            "markdown": render_help(&self.metadata, args.tool.as_deref())
        }))
    }
}

impl Plugin for NotesPlugin {
    fn metadata(&self) -> PackageMetadata {
        self.metadata.clone()
    }

    fn call(&mut self, tool: &str, arguments: Value) -> ToolResult {
        let Some(parsed) = BuiltinTool::parse(tool) else {
            return unknown_tool(tool);
        };
        match parsed {
            BuiltinTool::NotesHelp => {
                parse_args(arguments).map_or_else(failure, |args| self.help(args))
            }
            BuiltinTool::NotesList => parse_args(arguments)
                .map_or_else(failure, |args: NotesListArgs| {
                    to_result(lock(&self.store).list(args))
                }),
            BuiltinTool::NotesSearch => parse_args(arguments)
                .map_or_else(failure, |args: NotesSearchArgs| {
                    to_result(lock(&self.store).search(args))
                }),
            BuiltinTool::NotesGet => parse_args(arguments)
                .map_or_else(failure, |args: NotesGetArgs| {
                    to_result(lock(&self.store).get(args))
                }),
            BuiltinTool::NotesCreate => parse_args(arguments)
                .map_or_else(failure, |args: NotesCreateArgs| {
                    to_result(lock(&self.store).create(args))
                }),
            BuiltinTool::NotesAppend => parse_args(arguments)
                .map_or_else(failure, |args: NotesAppendArgs| {
                    to_result(lock(&self.store).append(args))
                }),
            other => unknown_tool(other.as_str()),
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

fn unknown_tool(tool: &str) -> ToolResult {
    failure(
        ToolError::new(ErrorCode::NotFound, format!("unknown notes tool `{tool}`"))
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
        "Read and append notes in the Sailfish OS Jolla Notes SQLite database. No delete tool in v1."
            .to_string();
    manifest.entry = Some("notes.wasm".to_string());

    let tools = vec![
        tool_metadata(
            BuiltinTool::NotesHelp.as_str(),
            "Show detailed usage documentation for notes tools. Optionally filter to one tool.",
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
            "List Jolla Notes notes ordered by page, up to the given limit.",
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
            "Search Jolla Notes note bodies for a query string.",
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
            "Get one Jolla Notes note by numeric id.",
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
            "Create a new note at the top of Jolla Notes. The body is required.",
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
            "Append plain text to an existing Jolla Notes note, adding a newline first if needed.",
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
