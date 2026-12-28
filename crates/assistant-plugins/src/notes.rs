use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use assistant_contract::{
    parse_args, render_help, strict_schema, tool_metadata, ErrorCode, Manifest, PackageMetadata,
    Plugin, RiskClass, Runtime, ToolError, ToolResult,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

const DEFAULT_LIMIT: usize = 10;
const MAX_LIMIT: u32 = 50;
const MAX_TITLE_CHARS: usize = 120;
const MAX_BODY_BYTES: usize = 1_048_576;

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct HelpArgs {
    /// Optional tool name (e.g. `notes_create`) to show only that tool's docs.
    tool: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct NotesListArgs {
    /// Maximum number of notes to return (1..=50, default 10).
    limit: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct NotesSearchArgs {
    /// Text to search for in note titles and bodies.
    query: String,
    /// Maximum number of matches to return (1..=50, default 10).
    limit: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct NotesGetArgs {
    /// Note id (the file stem) returned by `notes_list`, `notes_search` or `notes_create`.
    id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct NotesCreateArgs {
    /// Title used as the note filename (without `.txt`).
    title: String,
    /// Note body (plain text).
    body: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct NotesAppendArgs {
    /// Note id (file stem) to append to.
    id: String,
    /// Plain text to append.
    body: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct EmptyArgs {}

#[derive(Debug, Clone)]
struct NoteSummary {
    id: String,
    title: String,
    size_bytes: u64,
}

pub struct NotesPlugin {
    root: PathBuf,
    metadata: PackageMetadata,
}

impl NotesPlugin {
    pub fn open(root: impl Into<PathBuf>) -> io::Result<Self> {
        let root = root.into();
        fs::create_dir_all(&root)?;
        Ok(Self {
            root,
            metadata: notes_metadata(),
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn help(&self, args: HelpArgs) -> ToolResult {
        ToolResult::success(json!({
            "markdown": render_help(&self.metadata, args.tool.as_deref())
        }))
    }

    fn list(&self, args: NotesListArgs) -> ToolResult {
        let limit = match parse_limit(args.limit) {
            Ok(limit) => limit,
            Err(error) => return failure(error),
        };
        let mut notes = match self.list_summaries() {
            Ok(notes) => notes,
            Err(error) => return failure(error),
        };
        notes.truncate(limit);
        let notes: Vec<Value> = notes
            .into_iter()
            .map(|note| {
                json!({
                    "id": note.id,
                    "title": note.title,
                    "size_bytes": note.size_bytes
                })
            })
            .collect();
        ToolResult::success(json!({ "notes": notes }))
    }

    fn search(&self, args: NotesSearchArgs) -> ToolResult {
        let query = args.query.trim();
        if query.is_empty() {
            return failure(
                ToolError::new(ErrorCode::InvalidArgument, "query must not be empty")
                    .with_field("query")
                    .retryable(true),
            );
        }
        let limit = match parse_limit(args.limit) {
            Ok(limit) => limit,
            Err(error) => return failure(error),
        };
        let notes = match self.list_summaries() {
            Ok(notes) => notes,
            Err(error) => return failure(error),
        };
        let needle = query.to_lowercase();
        let mut matches = Vec::new();
        for note in notes {
            let body = match self.read_body(&note.id) {
                Ok(body) => body,
                Err(error) => return failure(error),
            };
            let title_match = note.title.to_lowercase().contains(&needle);
            let body_match = body.to_lowercase().contains(&needle);
            if title_match || body_match {
                matches.push(json!({
                    "id": note.id,
                    "title": note.title,
                    "snippet": snippet(&body)
                }));
                if matches.len() >= limit {
                    break;
                }
            }
        }
        ToolResult::success(json!({ "matches": matches }))
    }

    fn get(&self, args: NotesGetArgs) -> ToolResult {
        let id = match validate_id(&args.id) {
            Ok(id) => id,
            Err(error) => return failure(error),
        };
        match self.read_body(id) {
            Ok(body) => ToolResult::success(json!({
                "note": { "id": id, "title": id, "body": body }
            })),
            Err(error) => failure(error),
        }
    }

    fn create(&self, args: NotesCreateArgs) -> ToolResult {
        let id = match validate_title(&args.title) {
            Ok(id) => id,
            Err(error) => return failure(error),
        };
        if args.body.len() > MAX_BODY_BYTES {
            return failure(body_too_large());
        }
        let path = self.note_path(id);
        if path.exists() {
            return failure(
                ToolError::new(
                    ErrorCode::Conflict,
                    format!("note `{id}` already exists; use notes_append to add to it"),
                )
                .with_field("title"),
            );
        }
        if let Err(error) = atomic_write(&self.root, &path, args.body.as_bytes()) {
            return failure(io_error_to_tool(error, "could not write note"));
        }
        ToolResult::success(json!({
            "note": {
                "id": id,
                "title": id,
                "size_bytes": args.body.len()
            }
        }))
    }

    fn append(&self, args: NotesAppendArgs) -> ToolResult {
        let id = match validate_id(&args.id) {
            Ok(id) => id,
            Err(error) => return failure(error),
        };
        if args.body.is_empty() {
            return failure(
                ToolError::new(ErrorCode::InvalidArgument, "body must not be empty")
                    .with_field("body")
                    .retryable(true),
            );
        }
        if args.body.len() > MAX_BODY_BYTES {
            return failure(body_too_large());
        }
        let mut existing = match self.read_body(id) {
            Ok(body) => body,
            Err(error) => return failure(error),
        };
        if existing.len().saturating_add(args.body.len()) > MAX_BODY_BYTES {
            return failure(body_too_large());
        }
        if !existing.is_empty() && !existing.ends_with('\n') {
            existing.push('\n');
        }
        existing.push_str(&args.body);
        let path = self.note_path(id);
        if let Err(error) = atomic_write(&self.root, &path, existing.as_bytes()) {
            return failure(io_error_to_tool(error, "could not write note"));
        }
        ToolResult::success(json!({
            "note": {
                "id": id,
                "title": id,
                "size_bytes": existing.len()
            }
        }))
    }

    fn note_path(&self, id: &str) -> PathBuf {
        self.root.join(format!("{id}.txt"))
    }

    fn read_body(&self, id: &str) -> Result<String, ToolError> {
        let path = self.note_path(id);
        match fs::read_to_string(&path) {
            Ok(body) => Ok(body),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Err(ToolError::new(
                ErrorCode::NotFound,
                format!("note `{id}` was not found"),
            )
            .with_field("id")),
            Err(error) => Err(io_error_to_tool(error, "could not read note")),
        }
    }

    fn list_summaries(&self) -> Result<Vec<NoteSummary>, ToolError> {
        let entries = fs::read_dir(&self.root)
            .map_err(|error| io_error_to_tool(error, "could not read notes directory"))?;
        let mut notes = Vec::new();
        for entry in entries {
            let entry =
                entry.map_err(|error| io_error_to_tool(error, "could not read notes directory"))?;
            let path = entry.path();
            if !path.is_file() || path.extension().and_then(|e| e.to_str()) != Some("txt") {
                continue;
            }
            let Some(id) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            if validate_id(id).is_err() {
                continue;
            }
            let size_bytes = entry.metadata().map(|m| m.len()).unwrap_or(0);
            notes.push(NoteSummary {
                id: id.to_string(),
                title: id.to_string(),
                size_bytes,
            });
        }
        notes.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(notes)
    }
}

impl Plugin for NotesPlugin {
    fn metadata(&self) -> PackageMetadata {
        self.metadata.clone()
    }

    fn call(&mut self, tool: &str, arguments: Value) -> ToolResult {
        match tool {
            "notes_help" => parse_args(arguments).map_or_else(failure, |args| self.help(args)),
            "notes_list" => parse_args(arguments).map_or_else(failure, |args| self.list(args)),
            "notes_search" => parse_args(arguments).map_or_else(failure, |args| self.search(args)),
            "notes_get" => parse_args(arguments).map_or_else(failure, |args| self.get(args)),
            "notes_create" => parse_args(arguments).map_or_else(failure, |args| self.create(args)),
            "notes_append" => parse_args(arguments).map_or_else(failure, |args| self.append(args)),
            _ => failure(ToolError::new(
                ErrorCode::NotFound,
                format!("unknown notes tool `{tool}`"),
            )),
        }
    }
}

fn failure(error: ToolError) -> ToolResult {
    ToolResult::failure(error)
}

fn parse_limit(limit: Option<u32>) -> Result<usize, ToolError> {
    let limit = limit.unwrap_or(DEFAULT_LIMIT as u32);
    if limit == 0 || limit > MAX_LIMIT {
        return Err(
            ToolError::new(ErrorCode::InvalidArgument, "limit must be between 1 and 50")
                .with_field("limit")
                .retryable(true),
        );
    }
    Ok(limit as usize)
}

fn validate_id(id: &str) -> Result<&str, ToolError> {
    let trimmed = id.trim();
    if trimmed.is_empty()
        || trimmed != id
        || trimmed == "."
        || trimmed == ".."
        || trimmed.starts_with('.')
        || trimmed.chars().count() > MAX_TITLE_CHARS
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains('\0')
        || trimmed.chars().any(|c| c.is_control())
    {
        return Err(
            ToolError::new(
                ErrorCode::InvalidArgument,
                "id must be a non-empty note filename stem without path separators or control characters",
            )
            .with_field("id")
            .retryable(true),
        );
    }
    Ok(id)
}

fn validate_title(title: &str) -> Result<&str, ToolError> {
    let trimmed = title.trim();
    if trimmed.is_empty()
        || trimmed != title
        || trimmed == "."
        || trimmed == ".."
        || trimmed.starts_with('.')
        || trimmed.chars().count() > MAX_TITLE_CHARS
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains('\0')
        || trimmed.chars().any(|c| c.is_control())
    {
        return Err(
            ToolError::new(
                ErrorCode::InvalidArgument,
                "title must be 1..=120 characters, without path separators, control characters, leading/trailing spaces or a leading dot",
            )
            .with_field("title")
            .retryable(true),
        );
    }
    Ok(title)
}

fn body_too_large() -> ToolError {
    ToolError::new(
        ErrorCode::InvalidArgument,
        format!("note body must be at most {MAX_BODY_BYTES} bytes"),
    )
    .with_field("body")
    .retryable(false)
}

fn snippet(body: &str) -> String {
    let one_line = body.split_whitespace().collect::<Vec<_>>().join(" ");
    one_line.chars().take(160).collect()
}

fn io_error_to_tool(error: io::Error, context: &str) -> ToolError {
    let code = if error.kind() == io::ErrorKind::NotFound {
        ErrorCode::NotFound
    } else {
        ErrorCode::Unavailable
    };
    ToolError::new(code, format!("{context}: {error}"))
}

fn atomic_write(root: &Path, final_path: &Path, bytes: &[u8]) -> io::Result<()> {
    let _ = root;
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let mut attempt = 0u64;
    loop {
        let counter = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let tmp_path = final_path.with_file_name(format!(
            ".tmp-{}-{stamp}-{counter}-{attempt}",
            std::process::id()
        ));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp_path)
        {
            Ok(mut file) => {
                let result = (|| -> io::Result<()> {
                    file.write_all(bytes)?;
                    file.sync_all()?;
                    fs::rename(&tmp_path, final_path)?;
                    Ok(())
                })();
                if result.is_err() {
                    let _ = fs::remove_file(&tmp_path);
                }
                return result;
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists && attempt < 100 => {
                attempt += 1;
            }
            Err(error) => return Err(error),
        }
    }
}

pub fn notes_metadata() -> PackageMetadata {
    let mut manifest = Manifest::new(
        "notes",
        "Notes",
        Runtime::Wasm,
        ["wasm32"],
        ["notes.read", "notes.write"],
    );
    manifest.description =
        "Read and write plain-text notes in a configured directory. No delete tool in v1."
            .to_string();
    manifest.entry = Some("notes.wasm".to_string());

    let tools = vec![
        tool_metadata(
            "notes_help",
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
            "notes_list",
            "List plain-text notes, sorted by id, up to the given limit.",
            strict_schema::<NotesListArgs>(),
            RiskClass::Read,
            &["notes.read"],
            true,
            false,
            true,
            false,
        ),
        tool_metadata(
            "notes_search",
            "Search note titles and bodies for a query string.",
            strict_schema::<NotesSearchArgs>(),
            RiskClass::Read,
            &["notes.read"],
            true,
            false,
            true,
            false,
        ),
        tool_metadata(
            "notes_get",
            "Get one note's title and body by id.",
            strict_schema::<NotesGetArgs>(),
            RiskClass::Read,
            &["notes.read"],
            true,
            false,
            true,
            false,
        ),
        tool_metadata(
            "notes_create",
            "Create a new plain-text note. Fails if a note with that title already exists.",
            strict_schema::<NotesCreateArgs>(),
            RiskClass::Write,
            &["notes.write"],
            false,
            false,
            false,
            false,
        ),
        tool_metadata(
            "notes_append",
            "Append plain text to an existing note, adding a newline first if needed.",
            strict_schema::<NotesAppendArgs>(),
            RiskClass::Write,
            &["notes.write"],
            false,
            false,
            false,
            false,
        ),
    ];

    PackageMetadata::new(manifest, tools)
}

/// Keep clippy quiet about the intentionally unused empty-args marker used by schema generation.
#[allow(dead_code)]
fn _empty_args_schema() -> Value {
    strict_schema::<EmptyArgs>()
}
