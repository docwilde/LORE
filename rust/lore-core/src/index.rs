//! Provider transcript parsing and descriptor-owned incremental FTS indexing.
//! Payloads are scrubbed before truncation and before any persistent write.
use crate::{
    beliefs::{crop, one_line},
    config::{self, Config},
    scrub, store, Error, Result,
};
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    os::unix::{
        ffi::OsStrExt,
        fs::{FileExt, MetadataExt},
        io::{AsRawFd, FromRawFd},
    },
    path::{Component, Path, PathBuf},
    sync::OnceLock,
};
const MAX_FILE: u64 = 256 * 1024 * 1024;
const MAX_LINE: usize = 8 * 1024 * 1024;
const MAX_MESSAGES: usize = 20000;
/// Opening lines of LORE's own provider prompts. A provider call leaves its
/// transcript in the project it ran from; those sessions are never indexed or
/// reviewed as work.
pub const INTERNAL_PROMPT_MARKERS: [&str; 4] = [
    "You are the background memory reviewer",
    "You are the dreamer of a belief store",
    "You are given every active belief in a memory store",
    "You are the belief reconciler",
];
/// Internal sessions have nothing to review; recording them keeps the
/// unreviewed backlog to sessions that can still produce memory.
pub fn mark_internal_reviewed(conn: &Connection, sid: &str, project: &str) -> Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO reviewed(session_id,project,ts) VALUES(?,?,?)",
        params![sid, project, crate::utcnow()],
    )?;
    Ok(())
}
pub fn internal_prompt(text: &str) -> bool {
    let head = text.trim_start();
    INTERNAL_PROMPT_MARKERS
        .iter()
        .any(|marker| head.starts_with(marker))
}
#[derive(Clone, Debug, Default)]
pub struct Metadata {
    pub cwd: Option<String>,
    pub title: Option<String>,
    pub first_ts: Option<String>,
    pub last_ts: Option<String>,
    pub session_id: Option<String>,
    pub internal: bool,
    pub engine: String,
}
#[derive(Clone, Debug)]
pub struct Message {
    pub ts: String,
    pub role: String,
    pub content: String,
}
fn string(v: &Value, cap: usize) -> Option<String> {
    v.as_str()
        .filter(|s| !s.is_empty() && s.len() <= cap && !s.contains('\0'))
        .map(str::to_owned)
}
fn engine(v: &Value) -> String {
    v.as_str()
        .filter(|s| {
            !s.is_empty()
                && s.len() <= 32
                && s.bytes().all(|c| {
                    c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'_' | b'-')
                })
        })
        .unwrap_or("claude")
        .to_owned()
}
fn safe_optional(value: &Option<String>) -> Result<Option<String>> {
    value.as_deref().map(scrub::scrub).transpose()
}
fn clean_text(raw: &str) -> Result<String> {
    Ok(crop(&scrub::scrub(raw)?, 4000))
}
fn boilerplate() -> &'static regex::Regex {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    RE.get_or_init(||regex::Regex::new(r"(?s)<command-(?:message|name|args)>.*?</command-(?:message|name|args)>|<local-command-(?:caveat|stdout)>.*?</local-command-(?:caveat|stdout)>|<system-reminder>.*?</system-reminder>|<task-notification>.*?</task-notification>").expect("static transcript grammar"))
}
pub fn extract_text(content: &Value) -> String {
    let raw = if let Some(s) = content.as_str() {
        s.to_owned()
    } else {
        content
            .as_array()
            .into_iter()
            .flatten()
            .filter(|b| b["type"] == "text")
            .filter_map(|b| b["text"].as_str())
            .collect::<Vec<_>>()
            .join(" ")
    };
    boilerplate().replace_all(&raw, "").trim().to_owned()
}
fn parse_record(
    meta: &mut Metadata,
    rows: &mut Vec<Message>,
    v: &Value,
    codex: bool,
) -> Result<()> {
    if !v.is_object() {
        return Ok(());
    }
    if codex {
        let payload = &v["payload"];
        if v["type"] == "session_meta" {
            if meta.session_id.is_none() {
                meta.session_id =
                    string(&payload["id"], 128).or_else(|| string(&payload["session_id"], 128))
            }
            if meta.cwd.is_none() {
                meta.cwd = string(&payload["cwd"], 4096)
            }
            meta.internal = meta.internal
                || payload
                    .get("parent_thread_id")
                    .is_some_and(|v| !v.is_null() && v != &json!(""))
                || payload
                    .get("agent_path")
                    .is_some_and(|v| !v.is_null() && v != &json!(""))
                || payload["thread_source"] == "subagent";
            return Ok(());
        }
        if v["type"] != "response_item" || payload["type"] != "message" {
            return Ok(());
        }
        let Some(role) = payload["role"]
            .as_str()
            .filter(|s| matches!(*s, "user" | "assistant"))
        else {
            return Ok(());
        };
        let text = payload["content"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|b| matches!(b["type"].as_str(), Some("input_text" | "output_text")))
            .filter_map(|b| b["text"].as_str())
            .collect::<Vec<_>>()
            .join(" ");
        let text = text.trim();
        if text.is_empty() {
            return Ok(());
        }
        let ts = scrub::scrub(&string(&v["timestamp"], 128).unwrap_or_default())?;
        if !ts.is_empty() {
            if meta.first_ts.is_none() {
                meta.first_ts = Some(ts.clone())
            }
            meta.last_ts = Some(ts.clone())
        }
        rows.push(Message {
            ts,
            role: role.into(),
            content: clean_text(text)?,
        });
    } else {
        if v.get("engine").is_some() {
            meta.engine = engine(&v["engine"])
        }
        if let Some(ts) = string(&v["timestamp"], 128) {
            if meta.first_ts.is_none() {
                meta.first_ts = Some(ts.clone())
            }
            meta.last_ts = Some(ts)
        }
        if meta.cwd.is_none() {
            meta.cwd = string(&v["cwd"], 4096)
        }
        if v["type"] == "custom-title" {
            if let Some(title) = string(&v["customTitle"], 4096) {
                meta.title = Some(title)
            }
        } else if v["type"] == "ai-title" && meta.title.is_none() {
            meta.title = string(&v["aiTitle"], 4096)
        }
        let Some(role) = v["type"]
            .as_str()
            .filter(|s| matches!(*s, "user" | "assistant"))
        else {
            return Ok(());
        };
        if v["isMeta"].as_bool().unwrap_or(false) || meta.internal {
            return Ok(());
        }
        let text = extract_text(&v["message"]["content"]);
        // The provider's first attempt can log an assistant row (for example
        // "Not logged in") before the prompt, so only earlier user rows count.
        if role == "user" && internal_prompt(&text) && !rows.iter().any(|m| m.role == "user") {
            meta.internal = true;
            rows.clear();
            return Ok(());
        }
        if !text.is_empty() {
            rows.push(Message {
                ts: scrub::scrub(&string(&v["timestamp"], 128).unwrap_or_default())?,
                role: role.into(),
                content: clean_text(&text)?,
            })
        }
    }
    if rows.len() > MAX_MESSAGES {
        return Err(Error::TooLarge);
    }
    Ok(())
}
/// Fixed-size pread snapshots: a logical path is never reopened here. Offsets
/// remain unchanged; shortening, non-UTF8, or oversized records fail honestly.
pub(crate) fn lines(
    file: &File,
    size: u64,
    mut visit: impl FnMut(usize, &str, bool) -> Result<()>,
) -> Result<usize> {
    if size > MAX_FILE {
        return Err(Error::TooLarge);
    }
    let mut offset = 0;
    let mut pending = Vec::new();
    let mut number = 0;
    let mut buf = [0u8; 65536];
    while offset < size {
        let n = file.read_at(&mut buf[..(size - offset).min(65536) as usize], offset)?;
        if n == 0 {
            return Err(Error::Changed);
        }
        offset += n as u64;
        for byte in &buf[..n] {
            pending.push(*byte);
            if pending.len() > MAX_LINE {
                return Err(Error::TooLarge);
            }
            if *byte == b'\n' {
                number += 1;
                visit(
                    number,
                    std::str::from_utf8(&pending).map_err(|_| Error::InvalidRequest)?,
                    true,
                )?;
                pending.clear();
            }
        }
    }
    if !pending.is_empty() {
        number += 1;
        visit(
            number,
            std::str::from_utf8(&pending).map_err(|_| Error::InvalidRequest)?,
            false,
        )?
    }
    Ok(number)
}
fn descriptor(file: &File) -> Result<fs::Metadata> {
    let st = file.metadata()?;
    if !st.is_file() || st.uid() != unsafe { libc::geteuid() } || st.nlink() != 1 {
        return Err(Error::UnsafePath);
    }
    Ok(st)
}
fn open_regular(path: &Path) -> Result<File> {
    if !path.is_absolute() {
        return Err(Error::InvalidRequest);
    }
    // Walk from an owned directory fd, rejecting symlinks at every component.
    // Checking path ancestors before a normal open leaves a replacement race.
    let mut parent = File::open("/")?;
    let names = path
        .components()
        .filter_map(|c| match c {
            Component::RootDir | Component::CurDir => None,
            Component::Normal(s) => Some(Ok(s)),
            _ => Some(Err(Error::UnsafePath)),
        })
        .collect::<Result<Vec<_>>>()?;
    for (index, name) in names.iter().enumerate() {
        let name = std::ffi::CString::new(name.as_bytes()).map_err(|_| Error::UnsafePath)?;
        let last = index + 1 == names.len();
        let flags = libc::O_RDONLY
            | libc::O_NOFOLLOW
            | libc::O_CLOEXEC
            | if last {
                libc::O_NONBLOCK
            } else {
                libc::O_DIRECTORY
            };
        let fd = unsafe { libc::openat(parent.as_raw_fd(), name.as_ptr(), flags) };
        if fd < 0 {
            return Err(Error::UnsafePath);
        }
        parent = unsafe { File::from_raw_fd(fd) };
    }
    descriptor(&parent)?;
    Ok(parent)
}

/// Raise when the parser judges a native transcript differently.
const CODEX_FILES_FORMAT: &str = "1";
fn stamp(st: &fs::Metadata) -> String {
    format!(
        "{}:{}",
        st.mtime() as f64 + st.mtime_nsec() as f64 / 1e9,
        st.len()
    )
}
pub fn parse_transcript_fd(file: &File, codex: bool) -> Result<(Metadata, Vec<Message>)> {
    let (meta, rows, _) = parse_transcript_inner(file, codex, false)?;
    Ok((meta, rows))
}
/// The indexing parse: messages for `msg`, plus each tool call and the
/// location of its result for `tool_actions`.
pub(crate) fn parse_transcript_actions_fd(
    file: &File,
    codex: bool,
) -> Result<(Metadata, Vec<Message>, crate::tool_actions::Extracted)> {
    parse_transcript_inner(file, codex, true)
}
fn parse_transcript_inner(
    file: &File,
    codex: bool,
    want_actions: bool,
) -> Result<(Metadata, Vec<Message>, crate::tool_actions::Extracted)> {
    let st = descriptor(file)?;
    let mut meta = Metadata {
        engine: if codex { "codex" } else { "claude" }.into(),
        ..Metadata::default()
    };
    let mut rows = Vec::new();
    let mut actions = crate::tool_actions::Extracted::default();
    let mut offset = 0u64;
    lines(file, st.len(), |number, raw, _| {
        let at = offset;
        offset += raw.len() as u64;
        if let Ok(v) = serde_json::from_str(raw) {
            parse_record(&mut meta, &mut rows, &v, codex)?;
            if want_actions {
                crate::tool_actions::extract(&mut actions, &v, raw, number, at, codex)
            }
        }
        Ok(())
    })?;
    meta.cwd = safe_optional(&meta.cwd)?;
    meta.title = safe_optional(&meta.title)?;
    meta.first_ts = safe_optional(&meta.first_ts)?;
    meta.last_ts = safe_optional(&meta.last_ts)?;
    Ok((meta, rows, actions))
}

/// The user or assistant text of one finished Antigravity step.
pub(crate) fn antigravity_message(row: &Value) -> Option<(&'static str, &str)> {
    if row["status"] != "DONE" {
        return None;
    }
    let text = row["content"].as_str()?;
    let (role, text) = match (row["type"].as_str(), row["source"].as_str()) {
        (Some("USER_INPUT"), Some("USER_EXPLICIT")) => {
            // The CLI appends clock and settings annotations to wrapped input.
            let request = text
                .strip_prefix("<USER_REQUEST>\n")
                .and_then(|body| body.rsplit_once("\n</USER_REQUEST>"))
                .map_or(text, |(request, _)| request);
            ("user", request)
        }
        (Some("PLANNER_RESPONSE"), Some("MODEL")) => ("assistant", text),
        _ => return None,
    };
    let text = text.trim();
    (!text.is_empty()).then_some((role, text))
}

/// Import a snapshot of the owned native conversation admitted by the hook.
/// Provider tool steps, reasoning and injected system context stay out of the
/// message FTS; tool calls go to the separate action index.
pub(crate) fn index_antigravity(cfg: &Config, path: &Path, cwd: &Path, sid: &str) -> Result<()> {
    let Some(file) = crate::files::open_regular_if_exists(path, MAX_FILE as usize)? else {
        return Ok(());
    };
    let version = |st: &fs::Metadata| {
        (
            st.dev(),
            st.ino(),
            st.len(),
            st.mtime(),
            st.mtime_nsec(),
            st.ctime(),
            st.ctime_nsec(),
        )
    };
    let st = descriptor(&file)?;
    let mut rows = Vec::new();
    let mut actions = crate::tool_actions::Extracted::default();
    let mut calls = crate::tool_actions::AntigravityCalls::default();
    let mut offset = 0u64;
    lines(&file, st.len(), |number, raw, _| {
        let at = offset;
        offset += raw.len() as u64;
        if raw.trim().is_empty() {
            return Ok(());
        }
        let row: Value = serde_json::from_str(raw).map_err(|_| Error::Changed)?;
        crate::tool_actions::extract_antigravity(&mut actions, &mut calls, &row, raw, number, at);
        let Some((role, text)) = antigravity_message(&row) else {
            return Ok(());
        };
        if rows.len() == MAX_MESSAGES {
            return Err(Error::TooLarge);
        }
        rows.push(Message {
            ts: scrub::scrub(&string(&row["created_at"], 128).unwrap_or_default())?,
            role: role.into(),
            content: clean_text(text)?,
        });
        Ok(())
    })?;
    let (Some(first), Some(last)) = (rows.first(), rows.last()) else {
        return Ok(());
    };
    let cwd_text = scrub::scrub(cwd.to_str().ok_or(Error::InvalidRequest)?)?;
    let project = config::project_slug(cwd);
    let mut conn = store::connect(cfg)?;
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    // Recheck under the index lock so a late hook cannot replace newer rows
    // with a snapshot captured before another Stop notification.
    let current = crate::files::open_regular(path, MAX_FILE as usize)?;
    if version(&st) != version(&current.metadata()?) {
        return Err(Error::Changed);
    }
    let existing = tx
        .query_row(
            "SELECT engine,project,cwd FROM sessions WHERE session_id=?",
            [sid],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, Option<String>>(2)?,
                ))
            },
        )
        .optional()?;
    if existing
        .as_ref()
        .is_some_and(|(engine, saved_project, saved_cwd)| {
            engine != "antigravity"
                || saved_project.as_deref() != Some(project.as_str())
                || saved_cwd.as_deref() != Some(cwd_text.as_str())
        })
    {
        return Err(Error::Changed);
    }
    tx.execute("DELETE FROM msg WHERE session_id=?", [sid])?;
    write_rows(&tx, sid, &project, &rows)?;
    // Each Stop reads the whole transcript, so its actions replace the last set.
    crate::tool_actions::delete_session(&tx, sid)?;
    crate::tool_actions::write(cfg, &tx, sid, &project, path, &actions)?;
    tx.execute(
        "INSERT INTO sessions(session_id,project,cwd,first_ts,last_ts,messages,engine)
         VALUES(?,?,?,?,?,?,'antigravity') ON CONFLICT(session_id) DO UPDATE
         SET first_ts=excluded.first_ts,last_ts=excluded.last_ts,messages=excluded.messages",
        params![sid, project, cwd_text, first.ts, last.ts, crate::beliefs::sql_integer(rows.len())?],
    )?;
    tx.commit()?;
    Ok(())
}

fn msgs_payload(conn: &Connection, sid: &str) -> Result<Value> {
    // Read the current persisted snapshot inside the caller's mutation lock.
    let mut stmt = conn
        .prepare("SELECT ts,role,content FROM msg WHERE session_id=? ORDER BY rowid LIMIT 20001")?;
    let mut cursor = stmt.query([sid])?;
    let mut rows = Vec::new();
    let mut budget = crate::MAX_FRAME_BYTES;
    while let Some(row) = cursor.next()? {
        if rows.len() >= MAX_MESSAGES {
            return Err(Error::TooLarge);
        }
        let ts = crate::graph::db_text(row, 0, 128, &mut budget)?;
        let role = crate::graph::db_text(row, 1, 32, &mut budget)?;
        let content = crate::graph::db_text(row, 2, 65536, &mut budget)?;
        rows.push(json!({"ts":ts,"role":role,"content":content}));
    }
    let payload = json!({"session_id":sid,"rows":rows});
    if serde_json::to_vec(&payload)
        .map_err(|_| Error::Unavailable)?
        .len()
        > crate::MAX_FRAME_BYTES
    {
        return Err(Error::TooLarge);
    }
    Ok(payload)
}
fn emit(
    cfg: &Config,
    conn: &Connection,
    sid: &str,
    project: &str,
    _new_rows: &[Message],
) -> Result<()> {
    if !cfg.sync.enabled || !cfg.sync.classes.contains("sessions") {
        return Ok(());
    }
    let pk = store::project_key_for_slug(conn, project)?;
    let mid = store::machine_id(conn)?;
    let (cwd, title, first, last, count, engine): (
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
        u64,
        String,
    ) = conn.query_row(
        "SELECT cwd,title,first_ts,last_ts,messages,engine FROM sessions WHERE session_id=?",
        [sid],
        |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                crate::beliefs::sql_count(r, 4)?,
                r.get(5)?,
            ))
        },
    )?;
    // An index pass often finds the session as it was: a tool call adds no
    // message, and `--force` reads everything again. Each copy holds the whole
    // session, so log only one that differs from the last.
    let log = |op: &str, payload: &Value| -> Result<()> {
        let digest = crate::digest(
            &serde_json::to_vec(&json!([mid, pk, payload])).map_err(|_| Error::Unavailable)?,
        );
        let last: Option<String> = conn
            .query_row(
                "SELECT digest FROM sync_session_log WHERE session_id=? AND op=?",
                [sid, op],
                |r| r.get(0),
            )
            .optional()?;
        if last.as_ref() == Some(&digest) {
            return Ok(());
        }
        store::append_op(cfg, conn, "session", op, Some(&pk), payload)?;
        conn.execute(
            "INSERT OR REPLACE INTO sync_session_log(session_id,op,digest) VALUES(?,?,?)",
            [sid, op, &digest],
        )?;
        Ok(())
    };
    log(
        "upsert",
        &json!({"session_id":sid,"project_key":pk,"machine_id":mid,"cwd":cwd,"title":title,"first_ts":first,"last_ts":last,"messages":count,"engine":engine}),
    )?;
    // Canonical msgs is a complete replacement, never a tail or a chunk, so a
    // session whose full message set does not fit one frame has no valid msgs
    // operation. It stays indexed locally; refusing it here would abort the
    // whole index transaction and freeze every other session.
    let payload = match msgs_payload(conn, sid) {
        Ok(payload) => payload,
        Err(Error::TooLarge) => return Ok(()),
        Err(error) => return Err(error),
    };
    log("msgs", &payload)
}
fn identity(path: &Path) -> Result<(String, String)> {
    let sid = path
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| config::valid_id(s))
        .ok_or(Error::InvalidRequest)?;
    let project = path
        .parent()
        .and_then(Path::file_name)
        .and_then(|s| s.to_str())
        .filter(|s| config::valid_slug(s))
        .ok_or(Error::InvalidRequest)?;
    Ok((sid.into(), project.into()))
}
fn write_rows(conn: &Connection, sid: &str, project: &str, rows: &[Message]) -> Result<()> {
    let mut stmt =
        conn.prepare("INSERT INTO msg(session_id,project,ts,role,content) VALUES(?,?,?,?,?)")?;
    for row in rows {
        stmt.execute(params![sid, project, row.ts, row.role, row.content])?;
    }
    Ok(())
}
/// The caller owns the descriptor and transaction. A savepoint isolates read
/// failure even when cursor zero has already deleted previously indexed rows.
pub fn index_live_fd(
    cfg: &Config,
    conn: &Connection,
    file: &File,
    logical_path: &Path,
) -> Result<(usize, usize)> {
    if !logical_path.is_absolute()
        || logical_path
            .components()
            .any(|c| matches!(c, Component::ParentDir))
    {
        return Err(Error::InvalidRequest);
    }
    let st = descriptor(file)?;
    let (sid, project) = identity(logical_path)?;
    let owned = conn.is_autocommit();
    if owned {
        conn.execute_batch("BEGIN IMMEDIATE")?
    }
    let savepoint = format!("index_live_{}", uuid::Uuid::new_v4().simple());
    conn.execute_batch(&format!("SAVEPOINT {savepoint}"))?;
    let result = (|| {
        let start = conn
            .query_row(
                "SELECT coalesce(lines_indexed,0) FROM files WHERE path=?",
                [logical_path.to_string_lossy().as_ref()],
                |r| r.get::<_, i64>(0),
            )
            .optional()?
            .unwrap_or(0);
        let start = usize::try_from(start).map_err(|_| Error::InvalidRequest)?;
        let old = conn
            .query_row(
                "SELECT cwd,title,engine FROM sessions WHERE session_id=?",
                [&sid],
                |r| {
                    Ok((
                        r.get::<_, Option<String>>(0)?,
                        r.get::<_, Option<String>>(1)?,
                        r.get::<_, String>(2)?,
                    ))
                },
            )
            .optional()?;
        let mut meta = Metadata {
            cwd: old.as_ref().and_then(|x| x.0.clone()),
            title: old.as_ref().and_then(|x| x.1.clone()),
            engine: old
                .as_ref()
                .map_or_else(|| "claude".into(), |x| x.2.clone()),
            ..Metadata::default()
        };
        let original = (meta.cwd.clone(), meta.title.clone(), meta.engine.clone());
        let mut rows = Vec::new();
        let mut actions = crate::tool_actions::Extracted::default();
        let mut offset = 0u64;
        let mut consumed = start;
        let mut incomplete = false;
        if start == 0 {
            conn.execute("DELETE FROM msg WHERE session_id=?", [&sid])?;
            crate::tool_actions::delete_session(conn, &sid)?;
        }
        let total = lines(file, st.len(), |i, raw, newline| {
            // Every line advances the offset, including those already indexed.
            let at = offset;
            offset += raw.len() as u64;
            if i <= start {
                return Ok(());
            }
            match serde_json::from_str::<Value>(raw) {
                Ok(v) => {
                    consumed = i;
                    parse_record(&mut meta, &mut rows, &v, false)?;
                    crate::tool_actions::extract(&mut actions, &v, raw, i, at, false)
                }
                Err(_) => {
                    if newline {
                        consumed = i
                    } else {
                        incomplete = true
                    }
                }
            }
            Ok(())
        })?;
        // A replaced/truncated file cannot retain a cursor beyond EOF. Retry
        // atomically from zero using the same owned descriptor snapshot.
        if total < start {
            conn.execute(
                "DELETE FROM files WHERE path=?",
                [logical_path.to_string_lossy().as_ref()],
            )?;
            return index_live_fd(cfg, conn, file, logical_path);
        }
        meta.cwd = safe_optional(&meta.cwd)?;
        meta.title = safe_optional(&meta.title)?;
        meta.first_ts = safe_optional(&meta.first_ts)?;
        meta.last_ts = safe_optional(&meta.last_ts)?;
        write_rows(conn, &sid, &project, &rows)?;
        if meta.internal {
            crate::tool_actions::remove_session(conn, &sid)?;
        } else {
            crate::tool_actions::write(cfg, conn, &sid, &project, logical_path, &actions)?;
        }
        if !rows.is_empty()
            || (meta.cwd.clone(), meta.title.clone(), meta.engine.clone()) != original
            || start == 0
        {
            let count: i64 =
                conn.query_row("SELECT count(*) FROM msg WHERE session_id=?", [&sid], |r| {
                    r.get(0)
                })?;
            if count < 0 {
                return Err(Error::InvalidRequest);
            }
            let first = rows.first().map(|r| r.ts.clone());
            let last = rows.last().map(|r| r.ts.clone());
            conn.execute("INSERT INTO sessions(session_id,project,cwd,title,first_ts,last_ts,messages,engine) VALUES(?,?,?,?,?,?,?,?) ON CONFLICT(session_id) DO UPDATE SET messages=excluded.messages,cwd=coalesce(sessions.cwd,excluded.cwd),title=coalesce(excluded.title,sessions.title),last_ts=coalesce(excluded.last_ts,sessions.last_ts),engine=excluded.engine",params![sid,project,meta.cwd,meta.title,first,last,count,meta.engine])?;
            emit(cfg, conn, &sid, &project, &rows)?;
        }
        conn.execute(
            "INSERT OR REPLACE INTO files(path,stamp,lines_indexed) VALUES(?,?,?)",
            params![
                logical_path.to_string_lossy(),
                if incomplete { None } else { Some(stamp(&st)) },
                crate::beliefs::sql_integer(consumed)?
            ],
        )?;
        Ok((rows.len(), consumed))
    })();
    match result {
        Ok(value) => {
            if let Err(error) = conn.execute_batch(&format!("RELEASE {savepoint}")) {
                if owned {
                    let _ = conn.execute_batch("ROLLBACK");
                }
                return Err(error.into());
            }
            if owned {
                if let Err(error) = conn.execute_batch("COMMIT") {
                    let _ = conn.execute_batch("ROLLBACK");
                    return Err(error.into());
                }
            }
            Ok(value)
        }
        Err(error) => {
            let _ = conn.execute_batch(&format!("ROLLBACK TO {savepoint}; RELEASE {savepoint}"));
            if owned {
                let _ = conn.execute_batch("ROLLBACK");
            }
            Err(error)
        }
    }
}
/// Codex threads that belong to DOXA sessions. DOXA writes those sessions to
/// its own transcripts, so their rollouts are not indexed a second time.
fn doxa_threads(cfg: &Config) -> Result<BTreeSet<String>> {
    let mut sidecars = Vec::new();
    collect(&cfg.projects, 0, &mut sidecars, ".codex.json")?;
    let mut threads = BTreeSet::new();
    for path in sidecars
        .into_iter()
        .filter(|p| p.parent().and_then(Path::parent) == Some(cfg.projects.as_path()))
    {
        if let Ok(bytes) = crate::files::read_regular(&path, 65536) {
            if let Ok(v) = serde_json::from_slice::<Value>(&bytes) {
                if let Some(id) = v["thread_id"].as_str().filter(|s| config::valid_id(s)) {
                    threads.insert(id.to_owned());
                }
            }
        }
    }
    Ok(threads)
}
/// The project folder and path of every standalone Codex session. Only the
/// start of each rollout is read; its header comes first. Subagent threads and
/// threads that belong to DOXA sessions are left out.
pub(crate) fn codex_rollouts(cfg: &Config) -> Result<Vec<(PathBuf, PathBuf)>> {
    use std::io::{BufRead, Read};
    let owned = doxa_threads(cfg)?;
    let mut paths = Vec::new();
    collect(&cfg.codex_sessions, 0, &mut paths, ".jsonl")?;
    let mut found = Vec::new();
    for path in paths {
        let file = open_regular(&path)?;
        let mut meta = Metadata::default();
        for line in std::io::BufReader::new(file.take(MAX_LINE as u64))
            .lines()
            .take(20)
        {
            let Ok(line) = line else { break };
            if let Ok(v) = serde_json::from_str::<Value>(&line) {
                parse_record(&mut meta, &mut Vec::new(), &v, true)?;
            }
            if meta.session_id.is_some() {
                break;
            }
        }
        if let (Some(id), Some(cwd), false) = (&meta.session_id, &meta.cwd, meta.internal) {
            if config::valid_id(id) && Path::new(cwd).is_absolute() && !owned.contains(id) {
                found.push((PathBuf::from(cwd), path));
            }
        }
    }
    Ok(found)
}
/// Store one complete parse of a transcript in place of what was indexed.
#[allow(clippy::too_many_arguments)]
fn replace_session(
    cfg: &Config,
    conn: &Connection,
    path: &Path,
    stamp: &str,
    (sid, project): (&str, &str),
    meta: &Metadata,
    rows: &[Message],
    actions: &crate::tool_actions::Extracted,
) -> Result<()> {
    conn.execute("DELETE FROM msg WHERE session_id=?", [sid])?;
    write_rows(conn, sid, project, rows)?;
    crate::tool_actions::delete_session(conn, sid)?;
    crate::tool_actions::write(cfg, conn, sid, project, path, actions)?;
    conn.execute("INSERT OR REPLACE INTO sessions(session_id,project,cwd,title,first_ts,last_ts,messages,engine) VALUES(?,?,?,?,?,?,?,?)",params![sid,project,meta.cwd,meta.title,meta.first_ts,meta.last_ts,crate::beliefs::sql_integer(rows.len())?,meta.engine])?;
    conn.execute(
        "INSERT OR REPLACE INTO files(path,stamp) VALUES(?,?)",
        params![path.to_string_lossy(), stamp],
    )?;
    emit(cfg, conn, sid, project, rows)
}
/// Index one oh-my-pi session file in place of what was indexed for it.
/// Returns its session id and working directory when it holds a session.
fn index_omp(
    cfg: &Config,
    conn: &Connection,
    path: &Path,
    file: &File,
    current: &str,
) -> Result<Option<(String, String, crate::tool_actions::Extracted)>> {
    let (meta, rows, actions) = crate::omp::parse_fd(file, true)?;
    let (Some(id), Some(cwd)) = (
        meta.session_id.as_deref().filter(|s| config::valid_id(s)),
        meta.cwd.as_deref().filter(|cwd| Path::new(cwd).is_absolute()),
    ) else {
        conn.execute(
            "INSERT OR REPLACE INTO files(path,stamp) VALUES(?,?)",
            params![path.to_string_lossy(), current],
        )?;
        return Ok(None);
    };
    let project = config::project_slug(Path::new(cwd));
    if meta.internal {
        conn.execute("DELETE FROM msg WHERE session_id=?", [id])?;
        crate::tool_actions::remove_session(conn, id)?;
        conn.execute("DELETE FROM sessions WHERE session_id=?", [id])?;
        conn.execute(
            "INSERT OR REPLACE INTO files(path,stamp) VALUES(?,?)",
            params![path.to_string_lossy(), current],
        )?;
        return Ok(None);
    }
    replace_session(cfg, conn, path, current, (id, &project), &meta, &rows, &actions)?;
    Ok(Some((id.to_owned(), cwd.to_owned(), actions)))
}
/// Index the one session that just ended, so a review of it can resolve the
/// calls it cites. Codex and oh-my-pi sessions also get the outcomes their
/// hooks did not report.
pub(crate) fn ended(cfg: &Config, path: &Path) -> Result<()> {
    if cfg.disabled("LORE_DISABLE_INDEX") {
        return Ok(());
    }
    let file = open_regular(path)?;
    if crate::omp::transcript(cfg, path) {
        let current = stamp(&descriptor(&file)?);
        let mut conn = store::connect(cfg)?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let found = index_omp(cfg, &tx, path, &file, &current)?;
        tx.commit()?;
        if let Some((id, cwd, actions)) = found {
            crate::tool_evidence::record_outcomes(cfg, "omp", Path::new(&cwd), &id, &actions.outcomes())?;
        }
        return Ok(());
    }
    if !path.starts_with(&cfg.codex_sessions) {
        let conn = store::connect(cfg)?;
        index_live_fd(cfg, &conn, &file, path)?;
        return Ok(());
    }
    let current = stamp(&descriptor(&file)?);
    let (meta, rows, actions) = parse_transcript_actions_fd(&file, true)?;
    let (Some(id), Some(cwd)) = (
        meta.session_id.as_deref().filter(|s| config::valid_id(s)),
        meta.cwd.as_deref(),
    ) else {
        return Ok(());
    };
    if meta.internal || doxa_threads(cfg)?.contains(id) {
        return Ok(());
    }
    let (sid, project) = (format!("codex:{id}"), config::project_slug(Path::new(cwd)));
    let mut conn = store::connect(cfg)?;
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    replace_session(cfg, &tx, path, &current, (&sid, &project), &meta, &rows, &actions)?;
    tx.commit()?;
    crate::tool_evidence::record_outcomes(cfg, "codex", Path::new(cwd), id, &actions.outcomes())?;
    Ok(())
}
pub fn live(cfg: &Config, req: &Value) -> Result<Value> {
    let cwd = crate::beliefs::text(req, "cwd", 4096)?;
    let sid = crate::beliefs::text(req, "session_id", 128)?;
    if !config::valid_id(sid) {
        return Err(Error::InvalidRequest);
    }
    let path = cfg
        .projects
        .join(config::project_slug(Path::new(cwd)))
        .join(format!("{sid}.jsonl"));
    let file = open_regular(&path)?;
    let conn = store::connect(cfg)?;
    let (messages, lines) = index_live_fd(cfg, &conn, &file, &path)?;
    Ok(json!({"messages":messages,"lines_consumed":lines}))
}
fn collect(root: &Path, depth: usize, out: &mut Vec<PathBuf>, suffix: &str) -> Result<()> {
    if !root.exists() {
        return Ok(());
    }
    if depth > 16 {
        return Err(Error::TooLarge);
    }
    let st = fs::symlink_metadata(root)?;
    if !st.is_dir() || st.file_type().is_symlink() {
        return Err(Error::UnsafePath);
    }
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        if ty.is_dir() {
            collect(&entry.path(), depth + 1, out, suffix)?
        } else if ty.is_file() && entry.file_name().to_string_lossy().ends_with(suffix) {
            out.push(entry.path());
            if out.len() > 100000 {
                return Err(Error::TooLarge);
            }
        }
    }
    Ok(())
}
pub fn index(cfg: &Config, req: &Value) -> Result<Value> {
    let force = req
        .get("force")
        .map_or(Some(false), Value::as_bool)
        .ok_or(Error::InvalidRequest)?;
    let mut conn = store::connect(cfg)?;
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let threads = doxa_threads(cfg)?;
    // What a full parse of a native transcript found: its thread and whether it
    // holds a session to index, nothing to index (a subagent, no header), or
    // too much. Codex keeps gigabytes of these files, so an unchanged one must
    // not be read again to learn that.
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS index_state(key TEXT PRIMARY KEY,value TEXT);
         CREATE TABLE IF NOT EXISTS codex_files(
             path TEXT PRIMARY KEY, stamp TEXT NOT NULL, thread TEXT,
             holds TEXT NOT NULL CHECK (holds IN ('session','nothing','too_much')))",
    )?;
    // A later parser may judge a file otherwise: a new format starts over.
    let format: Option<String> = tx
        .query_row("SELECT value FROM index_state WHERE key='codex_files_format'", [], |r| {
            r.get(0)
        })
        .optional()?;
    if format.as_deref() != Some(CODEX_FILES_FORMAT) {
        tx.execute_batch("DELETE FROM codex_files")?;
        tx.execute(
            "INSERT OR REPLACE INTO index_state(key,value) VALUES('codex_files_format',?)",
            [CODEX_FILES_FORMAT],
        )?;
    }
    let known: BTreeMap<String, (String, Option<String>, String)> = tx
        .prepare("SELECT path,stamp,thread,holds FROM codex_files")?
        .query_map([], |r| {
            Ok((r.get(0)?, (r.get(1)?, r.get(2)?, r.get(3)?)))
        })?
        .collect::<std::result::Result<_, _>>()?;
    crate::tool_actions::ensure(&tx)?;
    let state = serde_json::to_string(&threads).map_err(|_| Error::Unavailable)?;
    let mut stmt = tx.prepare("SELECT path,stamp FROM files")?;
    let cached: BTreeMap<String, Option<String>> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<std::result::Result<_, _>>()?;
    drop(stmt);
    // An earlier build sharing the store compares this value and starts over
    // when it differs, so it stays up to date.
    tx.execute(
        "INSERT OR REPLACE INTO index_state(key,value) VALUES('codex_sidecar_threads',?)",
        [state],
    )?;
    for thread in &threads {
        let sid = format!("codex:{thread}");
        // `msg` has no index on the session, so each delete reads all of it.
        let indexed: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM sessions WHERE session_id=?1)
                 OR EXISTS(SELECT 1 FROM tool_actions WHERE session_id=?1)",
            [&sid],
            |r| r.get(0),
        )?;
        if !indexed {
            continue;
        }
        tx.execute("DELETE FROM msg WHERE session_id=?", [&sid])?;
        crate::tool_actions::remove_session(&tx, &sid)?;
        tx.execute("DELETE FROM sessions WHERE session_id=?", [sid])?;
        // Also a rollout that is absent now: back unchanged, it must be read
        // again once DOXA lets go of the thread.
        tx.execute(
            "DELETE FROM files WHERE path IN (SELECT path FROM codex_files WHERE thread=?)",
            [thread],
        )?;
    }
    let mut claude = Vec::new();
    collect(&cfg.projects, 0, &mut claude, ".jsonl")?;
    claude.retain(|p| p.parent().and_then(Path::parent) == Some(cfg.projects.as_path()));
    let mut codex = Vec::new();
    collect(&cfg.codex_sessions, 0, &mut codex, ".jsonl")?;
    let mut indexed = 0;
    let mut skipped = 0;
    let mut refused = 0;
    for (path, native) in claude
        .into_iter()
        .map(|p| (p, false))
        .chain(codex.into_iter().map(|p| (p, true)))
    {
        let file = open_regular(&path)?;
        let st = descriptor(&file)?;
        let pathkey = path.to_string_lossy().into_owned();
        let current = stamp(&st);
        // Which file this is, beyond its time and size: a rollout recreated
        // with both preserved may belong to another thread.
        let identity_stamp = format!("{current}:{}:{}", st.dev(), st.ino());
        // Only a full parse tells whose native transcript this is: session_meta
        // may follow a large preamble. Its answer holds until the file changes,
        // while the set of DOXA threads can change at any time.
        let mut parsed = None;
        if native {
            let (thread, holds) = match known.get(&pathkey) {
                Some((stamp, thread, holds)) if !force && *stamp == identity_stamp => {
                    (thread.clone(), holds.clone())
                }
                _ => {
                    let (thread, holds) = match parse_transcript_actions_fd(&file, true) {
                        Ok(found) => {
                            let meta = &found.0;
                            let thread = meta.session_id.clone();
                            let session = thread.as_deref().is_some_and(config::valid_id)
                                && meta.cwd.is_some()
                                && !meta.internal;
                            parsed = Some(found);
                            (thread, if session { "session" } else { "nothing" })
                        }
                        Err(Error::TooLarge) => (None, "too_much"),
                        Err(error) => return Err(error),
                    };
                    tx.execute(
                        "INSERT OR REPLACE INTO codex_files(path,stamp,thread,holds) VALUES(?,?,?,?)",
                        params![pathkey, identity_stamp, thread, holds],
                    )?;
                    (thread, holds.to_owned())
                }
            };
            if holds == "too_much" {
                refused += 1;
                continue;
            }
            if thread.is_some_and(|id| threads.contains(&id)) {
                tx.execute("DELETE FROM files WHERE path=?", [&pathkey])?;
                continue;
            }
            if holds == "nothing" {
                continue;
            }
        }
        if !force && cached.get(&pathkey).and_then(Option::as_ref) == Some(&current) {
            skipped += 1;
            continue;
        }
        // A file past the size limits is refused alone; one such transcript
        // must not roll back the whole run and freeze every other session.
        let (meta, rows, actions) = match parsed {
            Some(v) => v,
            None => match parse_transcript_actions_fd(&file, native) {
                Ok(parsed) => parsed,
                Err(Error::TooLarge) => {
                    refused += 1;
                    continue;
                }
                Err(error) => return Err(error),
            },
        };
        if !native && meta.internal {
            let (sid, project) = identity(&path)?;
            mark_internal_reviewed(&tx, &sid, &project)?;
            tx.execute("DELETE FROM msg WHERE session_id=?", [&sid])?;
            crate::tool_actions::remove_session(&tx, &sid)?;
            tx.execute("DELETE FROM sessions WHERE session_id=?", [&sid])?;
            tx.execute(
                "INSERT OR REPLACE INTO files(path,stamp) VALUES(?,?)",
                params![pathkey, current],
            )?;
            skipped += 1;
            continue;
        }
        let (sid, project) = if native {
            let (Some(id), Some(cwd)) = (meta.session_id.as_deref(), meta.cwd.as_deref()) else {
                continue;
            };
            if meta.internal {
                continue;
            }
            (format!("codex:{id}"), config::project_slug(Path::new(cwd)))
        } else {
            identity(&path)?
        };
        replace_session(cfg, &tx, &path, &current, (&sid, &project), &meta, &rows, &actions)?;
        indexed += 1;
    }
    // oh-my-pi sessions are named by their own id. A file this process may
    // not open safely, such as a hard link, is left out alone.
    for path in crate::omp::session_files(cfg)? {
        let file = match open_regular(&path) {
            Ok(file) => file,
            Err(Error::UnsafePath) => continue,
            Err(error) => return Err(error),
        };
        let pathkey = path.to_string_lossy().into_owned();
        let current = stamp(&descriptor(&file)?);
        if !force && cached.get(&pathkey).and_then(Option::as_ref) == Some(&current) {
            skipped += 1;
            continue;
        }
        match index_omp(cfg, &tx, &path, &file, &current) {
            Ok(Some(_)) => indexed += 1,
            Ok(None) => skipped += 1,
            Err(Error::TooLarge) => refused += 1,
            Err(error) => return Err(error),
        }
    }
    tx.commit()?;
    Ok(json!({"indexed":indexed,"skipped":skipped,"refused":refused}))
}
/// The words a query searches for, each with its byte offset in the query.
fn words(query: &str) -> Vec<(usize, &str)> {
    let mut out = Vec::new();
    let mut start = None;
    for (at, c) in query.char_indices().chain([(query.len(), ' ')]) {
        if c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '/' | ':' | '-') {
            start.get_or_insert(at);
        } else if let Some(from) = start.take() {
            out.push((from, &query[from..at]));
        }
    }
    out
}
pub fn fts_expr(query: &str, op: &str) -> String {
    let words = words(query).into_iter().map(|(_, word)| format!("\"{word}\""));
    words.collect::<Vec<_>>().join(op)
}
/// English words that say nothing about what a question is on.
const FILLER: &[&str] = &[
    "a", "about", "also", "am", "an", "and", "any", "are", "as", "at", "be", "been", "but", "by",
    "can", "could", "did", "do", "does", "for", "from", "had", "has", "have", "how", "i", "if",
    "in", "into", "is", "it", "its", "just", "last", "long", "many", "me", "much", "my", "no",
    "not", "of", "on", "or", "our", "so", "some", "than", "that", "the", "their", "them", "then",
    "there", "these", "they", "this", "to", "was", "we", "were", "what", "when", "where", "which",
    "who", "why", "will", "with", "would", "you", "your",
];
fn filler(word: &str) -> bool {
    // CAN, IT, plan B: a word in capitals is a name.
    let name = word.bytes().all(|b| b.is_ascii_uppercase()) && !matches!(word, "I" | "A");
    let letter = word.len() == 1 && !word.as_bytes()[0].is_ascii_digit();
    !name && (letter || FILLER.contains(&word.to_ascii_lowercase().as_str()))
}
/// The byte ranges a query puts in quotes. The apostrophe of "don't" or
/// "users'" opens none, because a letter stands before it.
fn quoted(query: &str) -> Vec<std::ops::Range<usize>> {
    let chars = query.char_indices().collect::<Vec<_>>();
    let letter = |i: usize| chars.get(i).is_some_and(|(_, c)| c.is_alphanumeric());
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let close = match chars[i].1 {
            c @ ('"' | '\'' | '`') => c,
            '“' => '”',
            '„' => '“',
            '‘' => '’',
            _ => '\0',
        };
        let end = (i + 1..chars.len()).find(|&j| chars[j].1 == close && !letter(j + 1));
        if let Some(end) = end.filter(|_| i == 0 || !letter(i - 1)) {
            out.push(chars[i].0..chars[end].0);
            i = end;
        }
        i += 1;
    }
    out
}
/// `fts_expr` for a question asked in a sentence: any of its words except
/// filler, which matches messages on every subject. Numbers, words in capitals,
/// words with one of `_./:-` and everything in quotes always count. A question
/// of nothing but filler keeps all its words.
pub(crate) fn question_expr(query: &str) -> String {
    let quoted = quoted(query);
    let kept = words(query)
        .into_iter()
        .filter(|(at, word)| {
            word.bytes().any(|b| b.is_ascii_alphanumeric())
                && (quoted.iter().any(|range| range.contains(at)) || !filler(word))
        })
        .map(|(_, word)| format!("\"{word}\""))
        .collect::<Vec<_>>();
    if kept.is_empty() {
        return fts_expr(query, " OR ");
    }
    kept.join(" OR ")
}
fn valid_session(s: &str) -> bool {
    config::valid_id(s) || s.strip_prefix("codex:").is_some_and(config::valid_id)
}
pub fn search(cfg: &Config, req: &Value) -> Result<Value> {
    let cwd = crate::beliefs::text(req, "cwd", 4096)?;
    let query = crate::beliefs::text(req, "query", 200)?;
    if query.chars().any(char::is_control) {
        return Err(Error::InvalidRequest);
    }
    let conn = store::connect(cfg)?;
    let slug = config::project_slug(Path::new(cwd));
    let exprs = [fts_expr(query, " "), fts_expr(query, " OR ")];
    for scope in [Some(slug.as_str()), None] {
        for expr in &exprs {
            if expr.is_empty() {
                continue;
            }
            let mut stmt=conn.prepare("SELECT session_id,project,snippet(msg,4,'[',']','…',16) FROM msg WHERE msg MATCH ? AND (? IS NULL OR project=?) ORDER BY bm25(msg) LIMIT 20")?;
            let rows = stmt
                .query_map(params![expr, scope, scope], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, Option<String>>(1)?,
                        r.get::<_, String>(2)?,
                    ))
                })?
                .collect::<std::result::Result<Vec<_>, _>>()?;
            let mut hits = Vec::new();
            for (sid, project, snippet) in rows {
                let Some(project) = project else { continue };
                if valid_session(&sid) && config::valid_slug(&project) {
                    hits.push(json!({"session_id":sid,"project":project,"snippet":crop(&one_line(&scrub::scrub(&snippet)?),280)}))
                }
            }
            if !hits.is_empty() {
                return Ok(json!(hits));
            }
        }
        // LIKE fallback escapes metacharacters; code identifiers and punctuation
        // are literal rather than wildcard expressions or executable FTS syntax.
        let pattern = format!(
            "%{}%",
            query
                .replace('\\', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_")
        );
        let mut stmt=conn.prepare("SELECT session_id,project,content FROM msg WHERE content LIKE ? ESCAPE '\\' AND (? IS NULL OR project=?) LIMIT 20")?;
        let mut hits = Vec::new();
        for row in stmt.query_map(params![pattern, scope, scope], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, Option<String>>(1)?,
                r.get::<_, String>(2)?,
            ))
        })? {
            let (sid, project, content) = row?;
            let Some(project) = project else { continue };
            if valid_session(&sid) && config::valid_slug(&project) {
                hits.push(json!({"session_id":sid,"project":project,"snippet":crop(&one_line(&scrub::scrub(&content)?),280)}))
            }
        }
        if !hits.is_empty() {
            return Ok(json!(hits));
        }
    }
    Ok(json!([]))
}
pub fn session(cfg: &Config, req: &Value) -> Result<Value> {
    let sid = crate::beliefs::text(req, "session_id", 134)?;
    if !valid_session(sid) {
        return Err(Error::InvalidRequest);
    }
    let (offset, limit) = crate::beliefs::page(req, 50)?;
    let conn = store::connect(cfg)?;
    let meta=conn.query_row("SELECT project,cwd,title,first_ts,last_ts,messages,engine FROM sessions WHERE session_id=?",[sid],|r|Ok(json!({"session_id":sid,"project":r.get::<_,Option<String>>(0)?,"cwd":r.get::<_,Option<String>>(1)?,"title":r.get::<_,Option<String>>(2)?,"first_ts":r.get::<_,Option<String>>(3)?,"last_ts":r.get::<_,Option<String>>(4)?,"messages":crate::beliefs::sql_count(r,5)?,"engine":r.get::<_,String>(6)?}))).optional()?.ok_or(Error::Changed)?;
    let mut stmt = conn.prepare(
        "SELECT ts,role,content FROM msg WHERE session_id=? ORDER BY rowid LIMIT ? OFFSET ?",
    )?;
    let mut rows = Vec::new();
    for row in stmt.query_map(params![sid, limit, offset], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
        ))
    })? {
        let (ts, role, content) = row?;
        rows.push(json!({"ts":scrub::scrub(&ts)?,"role":role,"content":scrub::scrub(&content)?}))
    }
    let value = scrub::scrub_json(&json!({"session":meta,"rows":rows}))?;
    if serde_json::to_vec(&value)
        .map_err(|_| Error::Unavailable)?
        .len()
        > crate::MAX_FRAME_BYTES - 512
    {
        return Err(Error::TooLarge);
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs::OpenOptions,
        io::{Seek, SeekFrom, Write},
    };
    fn fixture() -> (tempfile::TempDir, Config) {
        let temp = tempfile::tempdir().unwrap();
        let mut cfg = Config::for_root(temp.path().join("lore"));
        cfg.sync.enabled = true;
        cfg.sync.classes = ["sessions".into(), "beliefs".into()].into_iter().collect();
        (temp, cfg)
    }
    fn user(content: &str) -> String {
        format!(
            "{}\n",
            json!({"type":"user","cwd":"/owned/fixture","timestamp":"2026-09-27T00:00:00Z","message":{"content":content}})
        )
    }
    fn count(conn: &Connection) -> u64 {
        conn.query_row("SELECT count(*) FROM msg", [], |r| {
            crate::beliefs::sql_count(r, 0)
        })
        .unwrap()
    }
    #[test]
    fn live_fd_keeps_offset_retries_partial_tail_and_full_live_interleaving() {
        let (_temp, cfg) = fixture();
        let dir = cfg.projects.join("fixture");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("owned.jsonl");
        fs::write(
            &path,
            format!(
                "{}{{\"type\":\"assistant\",\"message\":{{\"content\":\"partial",
                user("first entry")
            ),
        )
        .unwrap();
        let mut file = open_regular(&path).unwrap();
        file.seek(SeekFrom::Start(7)).unwrap();
        let conn = store::connect(&cfg).unwrap();
        assert_eq!(index_live_fd(&cfg, &conn, &file, &path).unwrap(), (1, 1));
        assert_eq!(file.stream_position().unwrap(), 7);
        assert_eq!(count(&conn), 1);
        assert_eq!(index_live_fd(&cfg, &conn, &file, &path).unwrap(), (0, 1));
        OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap()
            .write_all(b" complete\"}}\n")
            .unwrap();
        assert_eq!(index_live_fd(&cfg, &conn, &file, &path).unwrap(), (1, 2));
        assert_eq!(count(&conn), 2);
        drop(conn);
        assert_eq!(index(&cfg, &json!({"force":true})).unwrap()["indexed"], 1);
        let conn = store::connect(&cfg).unwrap();
        assert_eq!(index_live_fd(&cfg, &conn, &file, &path).unwrap(), (2, 2));
        assert_eq!(count(&conn), 2);
        let ops: u64 = conn
            .query_row(
                "SELECT count(*) FROM sync_ops WHERE class='session' AND op='msgs'",
                [],
                |r| crate::beliefs::sql_count(r, 0),
            )
            .unwrap();
        // One per change. The forced pass and the live pass after it found the
        // same messages and logged no further copy.
        assert_eq!(ops, 2);
        let raw:String=conn.query_row("SELECT payload FROM sync_ops WHERE class='session' AND op='msgs' ORDER BY seq DESC LIMIT 1",[],|r|r.get(0)).unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&raw).unwrap()["rows"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
    }
    #[test]
    fn failed_fd_pass_rolls_back_delete_but_preserves_caller_transaction() {
        let (_temp, cfg) = fixture();
        let dir = cfg.projects.join("fixture");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("owned.jsonl");
        fs::write(&path, user("previous searchable row")).unwrap();
        let file = open_regular(&path).unwrap();
        let conn = store::connect(&cfg).unwrap();
        index_live_fd(&cfg, &conn, &file, &path).unwrap();
        conn.execute_batch("BEGIN IMMEDIATE;UPDATE files SET lines_indexed=0;INSERT INTO reviewed(session_id,project,ts) VALUES('caller','fixture','now')").unwrap();
        fs::write(&path, b"\xff\n").unwrap();
        assert!(index_live_fd(&cfg, &conn, &file, &path).is_err());
        assert!(!conn.is_autocommit());
        assert_eq!(count(&conn), 1);
        assert_eq!(
            conn.query_row(
                "SELECT count(*) FROM reviewed WHERE session_id='caller'",
                [],
                |r| crate::beliefs::sql_count(r, 0)
            )
            .unwrap(),
            1
        );
        conn.execute_batch("ROLLBACK").unwrap();
        // Swapping the logical pathname must never redirect an already-owned fd.
        fs::write(&path, user("descriptor truth")).unwrap();
        let owned = open_regular(&path).unwrap();
        fs::rename(&path, dir.join("old.jsonl")).unwrap();
        fs::write(&path, user("replacement decoy")).unwrap();
        conn.execute("UPDATE files SET lines_indexed=0", [])
            .unwrap();
        index_live_fd(&cfg, &conn, &owned, &path).unwrap();
        let content: String = conn
            .query_row("SELECT content FROM msg", [], |r| r.get(0))
            .unwrap();
        assert_eq!(content, "descriptor truth");
    }
    #[test]
    fn an_unchanged_native_transcript_is_judged_without_reading_it_again() {
        let (_temp, cfg) = fixture();
        fs::create_dir_all(&cfg.codex_sessions).unwrap();
        let write = |name: &str, meta: Value| {
            let row = json!({"type":"response_item","timestamp":"now","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":format!("{name} fact")}]}});
            let head = json!({"type":"session_meta","payload":meta});
            fs::write(cfg.codex_sessions.join(format!("{name}.jsonl")), format!("{head}\n{row}\n")).unwrap();
        };
        write("main", json!({"id":"thread-main","cwd":"/w"}));
        write("sub", json!({"id":"thread-sub","cwd":"/w","parent_thread_id":"thread-main"}));
        let run = || index(&cfg, &json!({})).unwrap();
        assert_eq!(run()["indexed"], 1);
        // The stored answer now contradicts both files. Only a pass that reads
        // them again would notice.
        let conn = store::connect(&cfg).unwrap();
        conn.execute("UPDATE codex_files SET holds='too_much'", []).unwrap();
        let second = run();
        assert_eq!((&second["indexed"], &second["refused"]), (&json!(0), &json!(2)));
        // A changed file is read again, and so is every file on request.
        write("main", json!({"id":"thread-main","cwd":"/w","more":"changed"}));
        assert_eq!(run()["indexed"], 1);
        assert_eq!(run()["indexed"], 0);
        assert_eq!(index(&cfg, &json!({"force":true})).unwrap()["indexed"], 1);
        assert_eq!(count(&conn), 1);
    }

    #[test]
    fn native_codex_late_header_dedup_recovers_when_owned_sidecar_disappears() {
        let (_temp, cfg) = fixture();
        let claude = cfg.projects.join("fixture");
        fs::create_dir_all(&claude).unwrap();
        fs::create_dir_all(&cfg.codex_sessions).unwrap();
        let rollout = cfg.codex_sessions.join("rollout.jsonl");
        let preamble = format!(
            "{}\n",
            json!({"type":"event_msg","payload":"x".repeat(70000)})
        );
        let meta = format!(
            "{}\n",
            json!({"type":"session_meta","payload":{"id":"thread-owned","cwd":"/owned/fixture"}})
        );
        let row = format!(
            "{}\n",
            json!({"type":"response_item","timestamp":"now","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"native search fact"},{"type":"reasoning","text":"must not index"}]}})
        );
        fs::write(&rollout, format!("{preamble}{meta}{row}")).unwrap();
        index(&cfg, &json!({})).unwrap();
        let conn = store::connect(&cfg).unwrap();
        assert_eq!(count(&conn), 1);
        drop(conn);
        let sidecar = claude.join("doxa.codex.json");
        fs::write(&sidecar, json!({"thread_id":"thread-owned"}).to_string()).unwrap();
        fs::write(claude.join("doxa.jsonl"), user("one owned conversation")).unwrap();
        index(&cfg, &json!({})).unwrap();
        let conn = store::connect(&cfg).unwrap();
        assert_eq!(count(&conn), 1);
        assert_eq!(
            conn.query_row(
                "SELECT count(*) FROM sessions WHERE session_id='codex:thread-owned'",
                [],
                |r| crate::beliefs::sql_count(r, 0)
            )
            .unwrap(),
            0
        );
        drop(conn);
        fs::remove_file(sidecar).unwrap();
        index(&cfg, &json!({})).unwrap();
        let conn = store::connect(&cfg).unwrap();
        assert_eq!(count(&conn), 2);
        let content: String = conn
            .query_row(
                "SELECT content FROM msg WHERE session_id='codex:thread-owned'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(content, "native search fact");
    }
    #[test]
    fn transcript_scrubbing_precedes_character_truncation_and_literal_search() {
        let (_temp, cfg) = fixture();
        let dir = cfg.projects.join("fixture");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("owned.jsonl");
        let secret = "sk-abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ012345";
        fs::write(
            &path,
            user(&format!(
                "{} {secret} literal_identifier 100%",
                "a".repeat(3990)
            )),
        )
        .unwrap();
        let (meta, rows) = parse_transcript_fd(&open_regular(&path).unwrap(), false).unwrap();
        assert_eq!(meta.engine, "claude");
        assert!(!rows[0].content.contains("sk-"));
        assert!(rows[0].content.chars().count() <= 4000);
        fs::write(&path, user("literal_identifier and 100% exact")).unwrap();
        index(&cfg, &json!({})).unwrap();
        assert!(!search(
            &cfg,
            &json!({"cwd":"/fixture","query":"literal_identifier"})
        )
        .unwrap()
        .as_array()
        .unwrap()
        .is_empty());
        assert!(search(
            &cfg,
            &json!({"cwd":"/fixture","query":"no_such_identifier"})
        )
        .unwrap()
        .as_array()
        .unwrap()
        .is_empty());
        assert_eq!(fts_expr("a OR b; \"c\"", " "), "\"a\" \"OR\" \"b\" \"c\"");
    }
    #[test]
    fn lore_provider_sessions_are_internal_and_leave_the_index_and_backlog() {
        let (_temp, cfg) = fixture();
        let dir = cfg.projects.join("fixture");
        fs::create_dir_all(&dir).unwrap();
        let big = format!(
            "You are the dreamer of a belief store (Honcho-pattern): {}",
            "token secret _key ".repeat(30000)
        );
        fs::write(dir.join("dreamer.jsonl"), user(&big)).unwrap();
        fs::write(dir.join("work.jsonl"), user("plain work message")).unwrap();
        let (meta, rows) =
            parse_transcript_fd(&open_regular(&dir.join("dreamer.jsonl")).unwrap(), false)
                .unwrap();
        assert!(meta.internal);
        assert!(rows.is_empty());
        let conn = store::connect(&cfg).unwrap();
        conn.execute("INSERT INTO sessions(session_id,project,messages,engine) VALUES('dreamer','fixture',1,'claude')",[]).unwrap();
        conn.execute("INSERT INTO msg(session_id,project,ts,role,content) VALUES('dreamer','fixture','now','user','stale')",[]).unwrap();
        drop(conn);
        index(&cfg, &json!({"force":true})).unwrap();
        let conn = store::connect(&cfg).unwrap();
        let sessions: Vec<String> = conn
            .prepare("SELECT session_id FROM sessions ORDER BY 1")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<std::result::Result<_, _>>()
            .unwrap();
        assert_eq!(sessions, ["work"]);
        let stale: i64 = conn
            .query_row("SELECT count(*) FROM msg WHERE session_id='dreamer'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(stale, 0);
        let reviewed: Vec<String> = conn
            .prepare("SELECT session_id FROM reviewed ORDER BY 1")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<std::result::Result<_, _>>()
            .unwrap();
        assert_eq!(reviewed, ["dreamer"]);
    }
    #[test]
    fn an_assistant_row_before_the_prompt_does_not_hide_an_internal_session() {
        let (_temp, cfg) = fixture();
        let dir = cfg.projects.join("fixture");
        fs::create_dir_all(&dir).unwrap();
        let first = format!(
            "{}\n",
            json!({"type":"assistant","cwd":"/owned/fixture","timestamp":"2026-09-27T00:00:00Z","message":{"content":[{"type":"text","text":"Not logged in"}]}})
        );
        let prompt = user("You are the background memory reviewer for a coding agent");
        fs::write(dir.join("retry.jsonl"), format!("{first}{prompt}")).unwrap();
        let (meta, rows) =
            parse_transcript_fd(&open_regular(&dir.join("retry.jsonl")).unwrap(), false).unwrap();
        assert!(meta.internal);
        assert!(rows.is_empty());
    }
    #[test]
    fn a_session_that_merely_quotes_a_lore_prompt_stays_work() {
        assert!(internal_prompt("  You are the background memory reviewer for a coding agent"));
        assert!(!internal_prompt("Please explain \"You are the background memory reviewer\""));
    }
    #[test]
    fn a_session_too_large_for_one_sync_frame_does_not_abort_the_index() {
        let (_temp, cfg) = fixture();
        let dir = cfg.projects.join("fixture");
        fs::create_dir_all(&dir).unwrap();
        let line = user(&"word ".repeat(900));
        fs::write(dir.join("huge.jsonl"), line.repeat(300)).unwrap();
        fs::write(dir.join("small.jsonl"), user("plain work message")).unwrap();
        assert_eq!(index(&cfg, &json!({"force":true})).unwrap()["indexed"], 2);
        let conn = store::connect(&cfg).unwrap();
        let rows = |sid: &str| -> i64 {
            conn.query_row("SELECT count(*) FROM msg WHERE session_id=?", [sid], |r| r.get(0))
                .unwrap()
        };
        assert_eq!(rows("huge"), 300);
        assert_eq!(rows("small"), 1);
        let ops = |op: &str| -> i64 {
            conn.query_row(
                "SELECT count(*) FROM sync_ops WHERE class='session' AND op=?",
                [op],
                |r| r.get(0),
            )
            .unwrap()
        };
        assert_eq!(ops("upsert"), 2);
        assert_eq!(ops("msgs"), 1);
    }
    #[test]
    fn a_transcript_past_the_line_limit_is_refused_alone() {
        let (_temp, cfg) = fixture();
        let dir = cfg.projects.join("fixture");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("huge.jsonl"), user(&"x".repeat(MAX_LINE + 1))).unwrap();
        fs::write(dir.join("small.jsonl"), user("plain work message")).unwrap();
        let done = index(&cfg, &json!({"force":true})).unwrap();
        assert_eq!((done["indexed"].as_u64(), done["refused"].as_u64()), (Some(1), Some(1)));
        let conn = store::connect(&cfg).unwrap();
        let sessions: Vec<String> = conn
            .prepare("SELECT session_id FROM sessions")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<std::result::Result<_, _>>()
            .unwrap();
        assert_eq!(sessions, ["small"]);
    }
    #[test]
    fn malformed_negative_cursor_and_session_count_are_refused() {
        let (_temp, cfg) = fixture();
        let dir = cfg.projects.join("fixture");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("owned.jsonl");
        fs::write(&path, user("one row")).unwrap();
        let file = open_regular(&path).unwrap();
        let conn = store::connect(&cfg).unwrap();
        index_live_fd(&cfg, &conn, &file, &path).unwrap();
        conn.execute("UPDATE files SET lines_indexed=-1", [])
            .unwrap();
        assert!(index_live_fd(&cfg, &conn, &file, &path).is_err());
        assert!(conn.is_autocommit());
        assert_eq!(count(&conn), 1);
        conn.execute("UPDATE sessions SET messages=-1", []).unwrap();
        assert!(session(&cfg, &json!({"session_id":"owned"})).is_err());
    }

    #[test]
    fn nullable_remote_project_does_not_poison_local_search_or_session_metadata() {
        let (_temp, cfg) = fixture();
        let conn = store::connect(&cfg).unwrap();
        conn.execute("INSERT INTO sessions(session_id,project,messages,engine) VALUES('codex:remote',NULL,1,'codex')",[]).unwrap();
        conn.execute("INSERT INTO msg(session_id,project,ts,role,content) VALUES('codex:remote',NULL,'now','user','shared keyword')",[]).unwrap();
        conn.execute("INSERT INTO msg(session_id,project,ts,role,content) VALUES('local','owned-project','now','user','shared keyword')",[]).unwrap();
        drop(conn);
        let hits = search(
            &cfg,
            &json!({"cwd":"/owned/fixture","query":"shared keyword"}),
        )
        .unwrap();
        assert_eq!(hits.as_array().unwrap().len(), 1);
        assert_eq!(hits[0]["session_id"], "local");
        let remote = session(&cfg, &json!({"session_id":"codex:remote"})).unwrap();
        assert!(remote["session"]["project"].is_null());
        assert_eq!(remote["rows"][0]["content"], "shared keyword");
    }
    #[test]
    fn a_question_is_searched_by_the_words_that_name_its_subject() {
        for (question, words) in [
            ("What did we decide about the staging host?", "decide staging host"),
            // Names stay: numbers, identifiers, paths, capitals, quotes.
            ("why is it 3 and not 14 in v0.62.5?", "3 14 v0.62.5"),
            ("where is do_it in src/a.rs or a/b", "do_it src/a.rs a/b"),
            ("does the CAN bus of plan B have an IT owner?", "CAN bus plan B IT owner"),
            ("who sang \"Who Are You\" on it?", "sang Who Are You"),
            ("what is `do` in 'my.not' and “the who”?", "do my.not the who"),
            // An apostrophe opens no quote.
            ("I don't know what the users' own notes don't say", "don know users own notes don say"),
            // Other languages keep what English does not fill.
            ("Was hat der Kunde in Köln bestellt?", "hat der Kunde K ln bestellt"),
            // Nothing but filler: all of it counts.
            ("What was it that you did?", "What was it that you did"),
            ("a -- b", "a -- b"),
        ] {
            let quoted = words.split(' ').map(|word| format!("\"{word}\""));
            let expected = quoted.collect::<Vec<_>>().join(" OR ");
            assert_eq!(question_expr(question), expected, "{question}");
        }
        assert_eq!(question_expr("漢字?"), "");
        assert_eq!(fts_expr("what is a/b, 3?", " "), "\"what\" \"is\" \"a/b\" \"3\"");
    }
}
