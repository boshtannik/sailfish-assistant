use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use assistant_contract::{ErrorCode, ToolError};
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
pub struct NotesListArgs {
    /// Maximum number of notes to return (1..=50, default 10).
    pub limit: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NotesSearchArgs {
    /// Text to search for in note titles and bodies.
    pub query: String,
    /// Maximum number of matches to return (1..=50, default 10).
    pub limit: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NotesGetArgs {
    /// Note id (the file stem) returned by `notes_list`, `notes_search` or `notes_create`.
    pub id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NotesCreateArgs {
    /// Title used as the note filename (without `.txt`).
    pub title: String,
    /// Note body (plain text).
    pub body: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NotesAppendArgs {
    /// Note id (file stem) to append to.
    pub id: String,
    /// Plain text to append.
    pub body: String,
}

#[derive(Debug, Clone)]
struct NoteSummary {
    id: String,
    title: String,
    size_bytes: u64,
}

pub struct NotesStore {
    root: PathBuf,
}

impl NotesStore {
    pub fn open(root: impl Into<PathBuf>) -> io::Result<Self> {
        let root = root.into();
        fs::create_dir_all(&root)?;
        Ok(Self { root })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn list(&self, args: NotesListArgs) -> Result<Value, ToolError> {
        let limit = parse_limit(args.limit)?;
        let mut notes = self.list_summaries()?;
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
        Ok(json!({ "notes": notes }))
    }

    pub fn search(&self, args: NotesSearchArgs) -> Result<Value, ToolError> {
        let query = args.query.trim();
        if query.is_empty() {
            return Err(
                ToolError::new(ErrorCode::InvalidArgument, "query must not be empty")
                    .with_field("query")
                    .retryable(true),
            );
        }
        let limit = parse_limit(args.limit)?;
        let notes = self.list_summaries()?;
        let needle = query.to_lowercase();
        let mut matches = Vec::new();
        for note in notes {
            let body = self.read_body(&note.id)?;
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
        Ok(json!({ "matches": matches }))
    }

    pub fn get(&self, args: NotesGetArgs) -> Result<Value, ToolError> {
        let id = validate_id(&args.id)?;
        let body = self.read_body(id)?;
        Ok(json!({
            "note": { "id": id, "title": id, "body": body }
        }))
    }

    pub fn create(&self, args: NotesCreateArgs) -> Result<Value, ToolError> {
        let id = validate_title(&args.title)?;
        if args.body.len() > MAX_BODY_BYTES {
            return Err(body_too_large());
        }
        let path = self.note_path(id);
        if path.exists() {
            return Err(ToolError::new(
                ErrorCode::Conflict,
                format!("note `{id}` already exists; use notes_append to add to it"),
            )
            .with_field("title"));
        }
        atomic_write(&path, args.body.as_bytes())
            .map_err(|error| io_error_to_tool(error, "could not write note"))?;
        Ok(json!({
            "note": {
                "id": id,
                "title": id,
                "size_bytes": args.body.len()
            }
        }))
    }

    pub fn append(&self, args: NotesAppendArgs) -> Result<Value, ToolError> {
        let id = validate_id(&args.id)?;
        if args.body.is_empty() {
            return Err(
                ToolError::new(ErrorCode::InvalidArgument, "body must not be empty")
                    .with_field("body")
                    .retryable(true),
            );
        }
        if args.body.len() > MAX_BODY_BYTES {
            return Err(body_too_large());
        }
        let mut existing = self.read_body(id)?;
        if existing.len().saturating_add(args.body.len()) > MAX_BODY_BYTES {
            return Err(body_too_large());
        }
        if !existing.is_empty() && !existing.ends_with('\n') {
            existing.push('\n');
        }
        existing.push_str(&args.body);
        let path = self.note_path(id);
        atomic_write(&path, existing.as_bytes())
            .map_err(|error| io_error_to_tool(error, "could not write note"))?;
        Ok(json!({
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
        return Err(ToolError::new(
            ErrorCode::InvalidArgument,
            "id must be a non-empty note filename stem without path separators or control characters",
        )
        .with_field("id")
        .retryable(true));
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
        return Err(ToolError::new(
            ErrorCode::InvalidArgument,
            "title must be 1..=120 characters, without path separators, control characters, leading/trailing spaces or a leading dot",
        )
        .with_field("title")
        .retryable(true));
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

fn atomic_write(final_path: &Path, bytes: &[u8]) -> io::Result<()> {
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
