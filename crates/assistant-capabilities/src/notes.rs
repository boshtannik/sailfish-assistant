use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use assistant_contract::{ErrorCode, ToolError};
use assistant_extension_sdk::humanize::ordinal_word;
use rusqlite::{params, Connection, OptionalExtension};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

const DEFAULT_LIMIT: usize = 10;
const MAX_LIMIT: u32 = 50;
const MAX_BODY_BYTES: usize = 1_048_576;
const MAX_TITLE_CHARS: usize = 60;
const MAX_TITLE_WORDS: usize = 8;
const SQLITE_BUSY_TIMEOUT: Duration = Duration::from_secs(5);

/// Jolla Notes stores its QML LocalStorage database as MD5("silicanotes").sqlite.
const JOLLA_NOTES_DIR: &str = ".local/share/com.jolla/notes/QML/OfflineStorage/Databases";
const JOLLA_NOTES_DB_FILE: &str = "8b63c31a7656301b3f7bcbbfef8a2b6f.sqlite";
const JOLLA_NOTES_SCHEMA: &str =
    "CREATE TABLE IF NOT EXISTS notes (pagenr INTEGER, color TEXT, body TEXT)";
const JOLLA_NOTES_SCHEMA_CHECK: &str = "SELECT rowid, pagenr, color, body FROM notes LIMIT 0";
const JOLLA_NOTES_LOCALSTORAGE_INI: &str = "\
[General]
Description=Notes
Driver=QSQLITE
EstimatedSize=10000
Name=silicanotes
Version=3
";
const JOLLA_NOTES_COLORS: [&str; 9] = [
    "#cc0000", "#cc7700", "#ccbb00", "#88cc00", "#00b315", "#00bf9f", "#005fcc", "#0016de",
    "#bb00cc",
];

/// Default Jolla Notes SQLite database path under a Sailfish home directory.
pub fn jolla_notes_db_path(home: &Path) -> PathBuf {
    home.join(JOLLA_NOTES_DIR).join(JOLLA_NOTES_DB_FILE)
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NotesListArgs {
    /// Maximum number of notes to return (1..=50, default 10).
    pub limit: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NotesSearchArgs {
    /// Text to search for in Jolla Notes note bodies.
    pub query: String,
    /// Maximum number of matches to return (1..=50, default 10).
    pub limit: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NotesGetArgs {
    /// Numeric Jolla Notes note id returned by `notes_list`, `notes_search` or `notes_create`.
    pub id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NotesCreateArgs {
    /// Note text. Jolla Notes has no separate title; the first line is used for display.
    pub body: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NotesAppendArgs {
    /// Numeric Jolla Notes note id to append to.
    pub id: String,
    /// Plain text to append.
    pub body: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NotesRemoveTextArgs {
    /// Numeric Jolla Notes note id to edit.
    pub id: String,
    /// Text/phrase/line to remove from the note body.
    pub text: String,
}

#[derive(Debug, Clone)]
struct NoteRow {
    id: i64,
    pagenr: i64,
    color: String,
    body: String,
}

impl NoteRow {
    fn id_string(&self) -> String {
        self.id.to_string()
    }

    fn title(&self) -> String {
        note_title(&self.body)
    }
}

/// Jolla Notes capability backend backed by the Jolla Notes SQLite database.
#[derive(Debug)]
pub struct NotesStore {
    db_path: PathBuf,
}

impl NotesStore {
    pub fn open(db_path: impl Into<PathBuf>) -> io::Result<Self> {
        let db_path = db_path.into();
        if let Some(parent) = db_path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }

        let existed = db_path.exists();
        let conn = Connection::open(&db_path).map_err(sqlite_io_error)?;
        conn.busy_timeout(SQLITE_BUSY_TIMEOUT)
            .map_err(sqlite_io_error)?;
        if existed {
            conn.prepare(JOLLA_NOTES_SCHEMA_CHECK).map_err(|error| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!(
                        "`{}` is not a Jolla Notes database: {error}",
                        db_path.display()
                    ),
                )
            })?;
        } else {
            conn.execute_batch(JOLLA_NOTES_SCHEMA)
                .map_err(sqlite_io_error)?;
            let ini_path = db_path.with_extension("ini");
            if !ini_path.exists() {
                fs::write(ini_path, JOLLA_NOTES_LOCALSTORAGE_INI)?;
            }
        }

        Ok(Self { db_path })
    }

    pub fn db_path(&self) -> &Path {
        &self.db_path
    }

    pub fn list(&self, args: NotesListArgs) -> Result<Value, ToolError> {
        let limit = parse_limit(args.limit)?;
        let conn = self.connect()?;
        let rows = load_rows(&conn)?;
        let displays = note_display_map(&rows);
        let notes: Vec<Value> = rows
            .into_iter()
            .take(limit)
            .map(|row| {
                let mut value = json!({
                    "id": row.id_string(),
                    "title": row.title(),
                    "pagenr": row.pagenr,
                    "color": row.color,
                    "size_bytes": row.body.len()
                });
                apply_note_display(&mut value, displays.get(&row.id));
                value
            })
            .collect();
        Ok(json!({ "notes": notes }))
    }

    pub fn search(&self, args: NotesSearchArgs) -> Result<Value, ToolError> {
        let query = args.query.trim();
        if query.is_empty() {
            return Err(ToolError::new(
                ErrorCode::InvalidArgument,
                "`notes_search` argument `query` must not be empty.",
            )
            .with_field("query")
            .with_hint("provide non-empty search text and retry; call `notes_help` for usage.")
            .retryable(true));
        }
        let limit = parse_limit(args.limit)?;
        let conn = self.connect()?;
        let rows = load_rows(&conn)?;
        let displays = note_display_map(&rows);
        let needle = query.to_lowercase();
        let needle_tokens = search_tokens(query);
        let mut matches = Vec::new();
        for row in rows {
            let body_lower = row.body.to_lowercase();
            let normalized_match = !needle_tokens.is_empty()
                && contains_token_window(&search_tokens(&row.body), &needle_tokens);
            if body_lower.contains(&needle) || normalized_match {
                let mut value = json!({
                    "id": row.id_string(),
                    "title": row.title(),
                    "pagenr": row.pagenr,
                    "color": row.color,
                    "snippet": snippet(&row.body)
                });
                apply_note_display(&mut value, displays.get(&row.id));
                matches.push(value);
                if matches.len() >= limit {
                    break;
                }
            }
        }
        Ok(json!({ "matches": matches }))
    }

    pub fn get(&self, args: NotesGetArgs) -> Result<Value, ToolError> {
        let id = validate_id(&args.id)?;
        let conn = self.connect()?;
        let row = get_row(&conn, id)?.ok_or_else(|| note_not_found(id))?;
        let displays = note_display_map(&load_rows(&conn)?);
        let mut note = json!({
            "id": row.id_string(),
            "title": row.title(),
            "pagenr": row.pagenr,
            "color": row.color,
            "body": row.body
        });
        apply_note_display(&mut note, displays.get(&row.id));
        Ok(json!({ "note": note }))
    }

    pub fn create(&self, args: NotesCreateArgs) -> Result<Value, ToolError> {
        validate_new_body(&args.body)?;
        let mut conn = self.connect()?;
        let tx = conn.transaction().map_err(sqlite_to_tool)?;
        let existing_count: i64 = tx
            .query_row("SELECT COUNT(*) FROM notes", [], |row| row.get(0))
            .map_err(sqlite_to_tool)?;
        let color = JOLLA_NOTES_COLORS
            [(existing_count.rem_euclid(JOLLA_NOTES_COLORS.len() as i64)) as usize];
        tx.execute("UPDATE notes SET pagenr = pagenr + 1 WHERE pagenr >= 1", [])
            .map_err(sqlite_to_tool)?;
        tx.execute(
            "INSERT INTO notes (pagenr, color, body) VALUES (1, ?1, ?2)",
            params![color, args.body],
        )
        .map_err(sqlite_to_tool)?;
        let id = tx.last_insert_rowid();
        let displays = note_display_map(&load_rows(&tx)?);
        let display = displays.get(&id).cloned();
        tx.commit().map_err(sqlite_to_tool)?;
        let mut note = json!({
            "id": id.to_string(),
            "title": note_title(&args.body),
            "pagenr": 1,
            "color": color,
            "size_bytes": args.body.len()
        });
        apply_note_display(&mut note, display.as_ref());
        Ok(json!({ "note": note }))
    }

    pub fn delete(&self, id: &str) -> Result<Value, ToolError> {
        let id = validate_id(id)?;
        let mut conn = self.connect()?;
        let tx = conn.transaction().map_err(sqlite_to_tool)?;
        let row = get_row(&tx, id)?.ok_or_else(|| note_not_found(id))?;
        let displays = note_display_map(&load_rows(&tx)?);
        let display = displays.get(&row.id).cloned();
        tx.execute("DELETE FROM notes WHERE rowid = ?1", params![id])
            .map_err(sqlite_to_tool)?;
        tx.commit().map_err(sqlite_to_tool)?;
        let mut note = json!({
            "id": row.id_string(),
            "title": row.title(),
            "pagenr": row.pagenr,
            "color": row.color,
            "body": row.body
        });
        apply_note_display(&mut note, display.as_ref());
        Ok(json!({
            "deleted": true,
            "note": note
        }))
    }

    pub fn append(&self, args: NotesAppendArgs) -> Result<Value, ToolError> {
        let id = validate_id(&args.id)?;
        if args.body.is_empty() {
            return Err(ToolError::new(
                ErrorCode::InvalidArgument,
                "`notes_append` argument `body` must not be empty.",
            )
            .with_field("body")
            .with_hint("provide non-empty text to append and retry; call `notes_help` for usage.")
            .retryable(true));
        }
        if args.body.len() > MAX_BODY_BYTES {
            return Err(body_too_large());
        }
        let mut conn = self.connect()?;
        let tx = conn.transaction().map_err(sqlite_to_tool)?;
        let row = get_row(&tx, id)?.ok_or_else(|| note_not_found(id))?;
        let mut updated = row.body;
        if !updated.is_empty() && !updated.ends_with('\n') {
            updated.push('\n');
        }
        updated.push_str(&args.body);
        if updated.len() > MAX_BODY_BYTES {
            return Err(body_too_large());
        }
        tx.execute(
            "UPDATE notes SET body = ?1 WHERE rowid = ?2",
            params![updated, id],
        )
        .map_err(sqlite_to_tool)?;
        let displays = note_display_map(&load_rows(&tx)?);
        let display = displays.get(&id).cloned();
        tx.commit().map_err(sqlite_to_tool)?;
        let mut note = json!({
            "id": id.to_string(),
            "title": note_title(&updated),
            "pagenr": row.pagenr,
            "color": row.color,
            "size_bytes": updated.len()
        });
        apply_note_display(&mut note, display.as_ref());
        Ok(json!({ "note": note }))
    }

    /// Return whether `text` (matched with article/plural/homophone tolerance)
    /// occurs in note `id`'s body.
    pub fn contains_text(&self, id: &str, text: &str) -> Result<bool, ToolError> {
        let id = validate_id(id)?;
        let conn = self.connect()?;
        let row = get_row(&conn, id)?.ok_or_else(|| note_not_found(id))?;
        Ok(removal_span(&row.body, text).is_some())
    }

    /// Remove the first matching phrase/line from note `id`, preserving the
    /// note id, pagenr and color.
    pub fn remove_text(&self, args: NotesRemoveTextArgs) -> Result<Value, ToolError> {
        let id = validate_id(&args.id)?;
        let target = args.text.trim();
        if target.is_empty() {
            return Err(ToolError::new(
                ErrorCode::InvalidArgument,
                "`notes_remove_text` argument `text` must not be empty.",
            )
            .with_field("text")
            .with_hint("provide the phrase or line to remove and retry.")
            .retryable(true));
        }
        if target.len() > MAX_BODY_BYTES {
            return Err(body_too_large());
        }
        let mut conn = self.connect()?;
        let tx = conn.transaction().map_err(sqlite_to_tool)?;
        let row = get_row(&tx, id)?.ok_or_else(|| note_not_found(id))?;
        let Some((start, end)) = removal_span(&row.body, target) else {
            return Err(ToolError::new(
                ErrorCode::NotFound,
                format!("text `{target}` was not found in note {id}."),
            )
            .with_field("text")
            .with_hint("call `notes_get` to inspect the note body, then retry with exact text.")
            .retryable(false));
        };
        let mut start = start;
        let mut end = end;
        if row.body[end..].starts_with('\n') {
            end += 1;
        } else if start > 0 && row.body[..start].ends_with('\n') {
            start -= 1;
        }
        let updated = format!("{}{}", &row.body[..start], &row.body[end..]);
        tx.execute(
            "UPDATE notes SET body = ?1 WHERE rowid = ?2",
            params![updated, id],
        )
        .map_err(sqlite_to_tool)?;
        let displays = note_display_map(&load_rows(&tx)?);
        let display = displays.get(&id).cloned();
        tx.commit().map_err(sqlite_to_tool)?;
        let mut note = json!({
            "id": id.to_string(),
            "title": note_title(&updated),
            "pagenr": row.pagenr,
            "color": row.color,
            "body": updated,
            "size_bytes": updated.len()
        });
        apply_note_display(&mut note, display.as_ref());
        Ok(json!({ "note": note }))
    }

    fn connect(&self) -> Result<Connection, ToolError> {
        let conn = Connection::open(&self.db_path).map_err(sqlite_to_tool)?;
        conn.busy_timeout(SQLITE_BUSY_TIMEOUT)
            .map_err(sqlite_to_tool)?;
        Ok(conn)
    }
}

fn map_note_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<NoteRow> {
    Ok(NoteRow {
        id: row.get(0)?,
        pagenr: row.get::<_, Option<i64>>(1)?.unwrap_or(0),
        color: row.get::<_, Option<String>>(2)?.unwrap_or_default(),
        body: row.get::<_, Option<String>>(3)?.unwrap_or_default(),
    })
}

fn load_rows(conn: &Connection) -> Result<Vec<NoteRow>, ToolError> {
    let mut statement = conn
        .prepare("SELECT rowid, pagenr, color, body FROM notes ORDER BY pagenr ASC, rowid ASC")
        .map_err(sqlite_to_tool)?;
    let rows = statement
        .query_map([], map_note_row)
        .map_err(sqlite_to_tool)?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(sqlite_to_tool)
}

fn get_row(conn: &Connection, id: i64) -> Result<Option<NoteRow>, ToolError> {
    conn.query_row(
        "SELECT rowid, pagenr, color, body FROM notes WHERE rowid = ?1",
        params![id],
        map_note_row,
    )
    .optional()
    .map_err(sqlite_to_tool)
}

fn parse_limit(limit: Option<u32>) -> Result<usize, ToolError> {
    let limit = limit.unwrap_or(DEFAULT_LIMIT as u32);
    if limit == 0 || limit > MAX_LIMIT {
        return Err(ToolError::new(
            ErrorCode::InvalidArgument,
            format!("argument `limit` must be between 1 and 50 (got {limit})."),
        )
        .with_field("limit")
        .with_hint("use a limit of 1..=50, or omit `limit` for the default 10, then retry.")
        .retryable(true));
    }
    Ok(limit as usize)
}

fn validate_id(id: &str) -> Result<i64, ToolError> {
    if id.is_empty() || !id.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(invalid_id());
    }
    let id = id.parse::<i64>().map_err(|_| invalid_id())?;
    if id <= 0 {
        return Err(invalid_id());
    }
    Ok(id)
}

fn invalid_id() -> ToolError {
    ToolError::new(
        ErrorCode::InvalidArgument,
        "argument `id` must be a positive numeric Jolla Notes note id.",
    )
    .with_field("id")
    .with_hint("call `notes_list` or `notes_search` to get a valid id; do not guess ids.")
    .retryable(true)
}

fn note_not_found(id: i64) -> ToolError {
    ToolError::new(ErrorCode::NotFound, format!("note `{id}` was not found."))
        .with_field("id")
        .with_hint(
            "call `notes_list` or `notes_search` to get a currently valid id; do not guess ids.",
        )
        .retryable(false)
}

fn validate_new_body(body: &str) -> Result<(), ToolError> {
    if body.trim().is_empty() {
        return Err(ToolError::new(
            ErrorCode::InvalidArgument,
            "`notes_create` argument `body` must not be empty.",
        )
        .with_field("body")
        .with_hint("provide non-empty note text and retry; call `notes_help` for usage.")
        .retryable(true));
    }
    if body.len() > MAX_BODY_BYTES {
        return Err(body_too_large());
    }
    Ok(())
}

fn body_too_large() -> ToolError {
    ToolError::new(
        ErrorCode::InvalidArgument,
        format!("note body must be at most {MAX_BODY_BYTES} bytes."),
    )
    .with_field("body")
    .with_hint("shorten the note text and retry; do not send the same oversized body again.")
    .retryable(false)
}

fn note_title(body: &str) -> String {
    let first_line = body
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("(untitled)");
    let words: Vec<&str> = first_line.split_whitespace().collect();
    let mut out = String::new();
    let mut truncated = false;
    for (index, word) in words.iter().enumerate() {
        if index >= MAX_TITLE_WORDS {
            truncated = true;
            break;
        }
        let separator = usize::from(!out.is_empty());
        let next_width = out.chars().count() + separator + word.chars().count();
        if next_width > MAX_TITLE_CHARS {
            if out.is_empty() {
                let mut chars = word.chars();
                out = chars.by_ref().take(MAX_TITLE_CHARS).collect();
                truncated = chars.next().is_some() || words.len() > 1;
            } else {
                truncated = true;
            }
            break;
        }
        if separator == 1 {
            out.push(' ');
        }
        out.push_str(word);
    }
    if trimmed_words_truncated(&words, &out) {
        truncated = true;
    }
    if truncated {
        out.push('…');
    }
    if out.is_empty() {
        "(untitled)".to_string()
    } else {
        out
    }
}

fn trimmed_words_truncated(words: &[&str], out: &str) -> bool {
    let kept = out.split_whitespace().count();
    words.len() > kept
}

#[derive(Debug, Clone)]
struct NoteDisplay {
    label: String,
    disambiguator: Option<String>,
    duplicate_index: Option<usize>,
    duplicate_total: Option<usize>,
}

fn note_display_map(rows: &[NoteRow]) -> BTreeMap<i64, NoteDisplay> {
    let mut ordered: Vec<(i64, String)> = rows.iter().map(|row| (row.id, row.title())).collect();
    ordered.sort_by_key(|(id, _)| *id);
    let mut titles: BTreeMap<i64, String> = BTreeMap::new();
    let mut groups: BTreeMap<String, Vec<i64>> = BTreeMap::new();
    for (id, title) in &ordered {
        titles.insert(*id, title.clone());
        groups.entry(title.to_lowercase()).or_default().push(*id);
    }
    let mut displays = BTreeMap::new();
    for mut ids in groups.into_values() {
        ids.sort_unstable();
        let total = ids.len();
        for (rank, id) in ids.into_iter().enumerate() {
            let base = titles.get(&id).cloned().unwrap_or_default();
            let disambiguator = if total > 1 {
                Some(if total == 2 {
                    if rank == 0 {
                        "created earlier".to_string()
                    } else {
                        "created later".to_string()
                    }
                } else {
                    format!("created {} of {total}", ordinal_word(rank + 1))
                })
            } else {
                None
            };
            let label = match &disambiguator {
                Some(suffix) => format!("\"{base}\" ({suffix})"),
                None => format!("\"{base}\""),
            };
            displays.insert(
                id,
                NoteDisplay {
                    label,
                    disambiguator,
                    duplicate_index: (total > 1).then_some(rank),
                    duplicate_total: (total > 1).then_some(total),
                },
            );
        }
    }
    displays
}

fn apply_note_display(value: &mut Value, display: Option<&NoteDisplay>) {
    let Some(display) = display else {
        return;
    };
    let Some(object) = value.as_object_mut() else {
        return;
    };
    object.insert("label".to_string(), json!(display.label));
    object.insert("disambiguator".to_string(), json!(display.disambiguator));
    object.insert(
        "duplicate_index".to_string(),
        json!(display.duplicate_index),
    );
    object.insert(
        "duplicate_total".to_string(),
        json!(display.duplicate_total),
    );
}

struct MatchToken {
    norm: String,
    start: usize,
    end: usize,
}

fn normalize_match_word(word: &str) -> Option<String> {
    if matches!(word, "a" | "an" | "the") {
        return None;
    }
    let canonical = match word {
        "buy" | "by" | "bye" => "by",
        "too" | "two" => "to",
        "fore" | "four" => "for",
        "rite" | "right" => "write",
        "red" => "read",
        "knew" => "new",
        "hear" => "here",
        "won" => "one",
        "sea" => "see",
        "weak" => "week",
        "weight" => "wait",
        "ate" => "eight",
        other => other,
    };
    let stem = search_stem(canonical);
    if stem.is_empty() {
        None
    } else {
        Some(stem)
    }
}

fn match_tokens(text: &str) -> Vec<MatchToken> {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut tokens = Vec::new();
    let mut index = 0;
    while index < chars.len() {
        while index < chars.len() && !chars[index].1.is_alphanumeric() {
            index += 1;
        }
        if index >= chars.len() {
            break;
        }
        let start = chars[index].0;
        let mut end = start;
        while index < chars.len() && chars[index].1.is_alphanumeric() {
            end = chars[index].0 + chars[index].1.len_utf8();
            index += 1;
        }
        let raw = text[start..end].to_lowercase();
        if let Some(norm) = normalize_match_word(&raw) {
            tokens.push(MatchToken { norm, start, end });
        }
    }
    tokens
}

/// Locate `target` in `body` using normalized words (articles, plural/inflection
/// stemming, common ASR homophones). If the match spans all non-whitespace on
/// its line(s), the whole line span is returned so removal leaves clean text.
fn removal_span(body: &str, target: &str) -> Option<(usize, usize)> {
    let needle: Vec<String> = match_tokens(target)
        .into_iter()
        .map(|token| token.norm)
        .collect();
    if needle.is_empty() {
        return None;
    }
    let haystack = match_tokens(body);
    if needle.len() > haystack.len() {
        return None;
    }
    for start_index in 0..=haystack.len() - needle.len() {
        let window = &haystack[start_index..start_index + needle.len()];
        if window.iter().map(|token| &token.norm).eq(needle.iter()) {
            let mut start = window[0].start;
            let mut end = window[needle.len() - 1].end;
            let line_start = body[..start].rfind('\n').map(|idx| idx + 1).unwrap_or(0);
            let line_end = body[end..]
                .find('\n')
                .map(|idx| end + idx)
                .unwrap_or(body.len());
            if body[line_start..start].trim().is_empty() && body[end..line_end].trim().is_empty() {
                start = line_start;
                end = line_end;
            } else {
                if start == line_start && end < line_end {
                    let rest = &body[end..line_end];
                    if let Some(offset) = rest.find(|ch: char| !ch.is_whitespace()) {
                        end += offset;
                    } else {
                        end = line_end;
                    }
                }
                if end == line_end && start > line_start {
                    let prefix = &body[line_start..start];
                    let trimmed_len = prefix.trim_end().len();
                    start = line_start + trimmed_len;
                }
            }
            return Some((start, end));
        }
    }
    None
}

fn search_tokens(text: &str) -> Vec<String> {
    text.split(|ch: char| !ch.is_alphanumeric())
        .filter(|part| !part.is_empty())
        .map(|part| part.to_lowercase())
        .filter(|word| !matches!(word.as_str(), "a" | "an" | "the"))
        .map(|word| search_stem(&word))
        .filter(|word| !word.is_empty())
        .collect()
}

fn search_stem(word: &str) -> String {
    let mut stem = word.to_string();
    if stem.len() > 5 && stem.ends_with("ing") {
        stem.truncate(stem.len() - 3);
    } else if stem.len() > 4 && (stem.ends_with("ed") || stem.ends_with("es")) {
        stem.truncate(stem.len() - 2);
    } else if stem.len() > 3 && stem.ends_with('s') && !stem.ends_with("ss") {
        stem.truncate(stem.len() - 1);
    }
    if stem.len() > 3 && stem.ends_with('e') {
        stem.truncate(stem.len() - 1);
    }
    let bytes = stem.as_bytes();
    if stem.len() > 3
        && bytes[stem.len() - 1] == bytes[stem.len() - 2]
        && bytes[stem.len() - 1].is_ascii_alphabetic()
    {
        stem.truncate(stem.len() - 1);
    }
    stem
}

fn contains_token_window(haystack: &[String], needle: &[String]) -> bool {
    if needle.is_empty() || haystack.len() < needle.len() {
        return false;
    }
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}

fn snippet(body: &str) -> String {
    let one_line = body.split_whitespace().collect::<Vec<_>>().join(" ");
    one_line.chars().take(160).collect()
}

fn sqlite_to_tool(error: rusqlite::Error) -> ToolError {
    ToolError::new(
        ErrorCode::Unavailable,
        format!("Jolla Notes database error: {error}."),
    )
    .with_hint("tell the user the notes database could not be accessed; do not retry in a loop.")
}

fn sqlite_io_error(error: rusqlite::Error) -> io::Error {
    io::Error::other(format!("Jolla Notes database error: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn test_db(dir: &tempfile::TempDir) -> PathBuf {
        dir.path().join("silicanotes.sqlite")
    }

    #[test]
    fn creates_jolla_notes_database_and_ini_when_missing() {
        let dir = tempdir().unwrap();
        let db_path = test_db(&dir);
        let store = NotesStore::open(&db_path).unwrap();
        assert_eq!(store.db_path(), db_path);
        assert!(db_path.is_file());
        let ini = fs::read_to_string(db_path.with_extension("ini")).unwrap();
        assert_eq!(ini, JOLLA_NOTES_LOCALSTORAGE_INI);

        let conn = Connection::open(&db_path).unwrap();
        let columns: Vec<String> = conn
            .prepare("PRAGMA table_info(notes)")
            .unwrap()
            .query_map([], |row| row.get(1))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(columns, ["pagenr", "color", "body"]);
    }

    #[test]
    fn open_rejects_non_jolla_notes_database() {
        let dir = tempdir().unwrap();
        let db_path = dir.path().join("other.sqlite");
        let conn = Connection::open(&db_path).unwrap();
        conn.execute("CREATE TABLE other (value TEXT)", []).unwrap();
        drop(conn);
        let error = NotesStore::open(&db_path).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    }

    #[test]
    fn reads_preserves_order_and_updates_existing_jolla_notes_rows() {
        let dir = tempdir().unwrap();
        let db_path = test_db(&dir);
        {
            let conn = Connection::open(&db_path).unwrap();
            conn.execute_batch(JOLLA_NOTES_SCHEMA).unwrap();
            conn.execute(
                "INSERT INTO notes (pagenr, color, body) VALUES (?1, ?2, ?3)",
                params![1, "#005fcc", "Older existing note"],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO notes (pagenr, color, body) VALUES (?1, ?2, ?3)",
                params![2, "#cc0000", "Even older note"],
            )
            .unwrap();
        }

        let store = NotesStore::open(&db_path).unwrap();
        let created = store
            .create(NotesCreateArgs {
                body: "New note from assistant".to_string(),
            })
            .unwrap();
        assert_eq!(created["note"]["pagenr"], 1);
        assert_eq!(created["note"]["color"], JOLLA_NOTES_COLORS[2]);
        let new_id = created["note"]["id"].as_str().unwrap().to_string();

        let listed = store.list(NotesListArgs { limit: None }).unwrap();
        let notes = listed["notes"].as_array().unwrap();
        assert_eq!(notes.len(), 3);
        assert_eq!(notes[0]["id"], new_id);
        assert_eq!(notes[0]["pagenr"], 1);
        assert!(notes[1].get("body").is_none());
        assert_eq!(notes[1]["title"], "Older existing note");
        assert_eq!(notes[1]["pagenr"], 2);
        assert_eq!(notes[1]["color"], "#005fcc");
        assert_eq!(notes[2]["pagenr"], 3);
        assert_eq!(notes[2]["color"], "#cc0000");

        let appended = store
            .append(NotesAppendArgs {
                id: new_id.clone(),
                body: "second line".to_string(),
            })
            .unwrap();
        assert_eq!(appended["note"]["pagenr"], 1);
        assert_eq!(appended["note"]["color"], JOLLA_NOTES_COLORS[2]);

        let got = store.get(NotesGetArgs { id: new_id.clone() }).unwrap();
        assert_eq!(got["note"]["body"], "New note from assistant\nsecond line");
        assert_eq!(got["note"]["color"], JOLLA_NOTES_COLORS[2]);

        let conn = Connection::open(&db_path).unwrap();
        let colors: Vec<String> = conn
            .prepare("SELECT color FROM notes ORDER BY pagenr")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(colors, [JOLLA_NOTES_COLORS[2], "#005fcc", "#cc0000"]);
    }
    #[test]
    fn duplicate_titles_get_creation_order_labels_and_long_titles_are_limited_words() {
        let dir = tempdir().unwrap();
        let store = NotesStore::open(test_db(&dir)).unwrap();
        store
            .create(NotesCreateArgs {
                body: "buy milk\nfirst".to_string(),
            })
            .unwrap();
        let second = store
            .create(NotesCreateArgs {
                body: "buy milk\nsecond".to_string(),
            })
            .unwrap();
        assert_eq!(second["note"]["label"], "\"buy milk\" (created later)");
        let listed = store.list(NotesListArgs { limit: None }).unwrap();
        let notes = listed["notes"].as_array().unwrap();
        assert_eq!(notes[0]["label"], "\"buy milk\" (created later)");
        assert_eq!(notes[0]["disambiguator"], "created later");
        assert_eq!(notes[0]["duplicate_index"], 1);
        assert_eq!(notes[0]["duplicate_total"], 2);
        assert_eq!(notes[1]["label"], "\"buy milk\" (created earlier)");
        assert_eq!(notes[1]["disambiguator"], "created earlier");
        assert_eq!(notes[1]["duplicate_index"], 0);
        assert_eq!(notes[1]["duplicate_total"], 2);

        let long = store
            .create(NotesCreateArgs {
                body: "one two three four five six seven eight nine ten\nmore".to_string(),
            })
            .unwrap();
        let title = long["note"]["title"].as_str().unwrap();
        assert_eq!(title, "one two three four five six seven eight…");
        assert!(long["note"]["label"].as_str().unwrap().contains(title));
    }

    #[test]
    fn removes_text_line_with_homophone_tolerance() {
        let dir = tempdir().unwrap();
        let db_path = test_db(&dir);
        let store = NotesStore::open(&db_path).unwrap();
        let created = store
            .create(NotesCreateArgs {
                body: "buy a bicycle\nbuy garbage packages".to_string(),
            })
            .unwrap();
        let id = created["note"]["id"].as_str().unwrap().to_string();
        assert!(store.contains_text(&id, "by a bicycle").unwrap());
        let updated = store
            .remove_text(NotesRemoveTextArgs {
                id: id.clone(),
                text: "by a bicycle".to_string(),
            })
            .unwrap();
        assert_eq!(updated["note"]["body"], "buy garbage packages");
        assert_eq!(updated["note"]["title"], "buy garbage packages");
        assert!(!store.contains_text(&id, "buy a bicycle").unwrap());
        let error = store
            .remove_text(NotesRemoveTextArgs {
                id: id.clone(),
                text: "not present".to_string(),
            })
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::NotFound);
        assert_eq!(error.field.as_deref(), Some("text"));
        // Removing the last line leaves clean note text.
        let updated = store
            .remove_text(NotesRemoveTextArgs {
                id,
                text: "garbage packages".to_string(),
            })
            .unwrap();
        assert_eq!(updated["note"]["body"], "buy");
        let _ = (&dir, &db_path);
    }
}
