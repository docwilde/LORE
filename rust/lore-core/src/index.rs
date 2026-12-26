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
    collections::{BTreeMap, BTreeSet, VecDeque},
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
    /// A user message that is not one of LORE's own prompts was read.
    pub prompted: bool,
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
        if role == "user" && internal_prompt(&text) && !meta.prompted {
            meta.internal = true;
            rows.clear();
            return Ok(());
        }
        if !text.is_empty() {
            meta.prompted |= role == "user";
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
#[cfg(test)]
thread_local! {
    /// Runs after the first read of a transcript: what another process does
    /// to the files while an index run is reading them.
    static AFTER_FIRST_READ: std::cell::RefCell<Option<Box<dyn FnOnce()>>> = const { std::cell::RefCell::new(None) };
}
/// One line of a transcript, as `lines` hands it out.
pub(crate) struct Line<'a> {
    /// Counted from 1. Damaged lines count too.
    pub number: usize,
    /// The byte offset of the line in the file.
    pub offset: u64,
    /// The line with its newline, or None when it is not valid UTF-8.
    pub text: Option<&'a str>,
    /// Its bytes in either case.
    pub bytes: &'a [u8],
    /// Whether it ends in a newline. The last line may still be being written.
    pub complete: bool,
}
impl Line<'_> {
    /// The record on this line, with its text. None when the line is damaged.
    pub(crate) fn record(&self) -> Option<(&str, Value)> {
        let text = self.text?;
        Some((text, serde_json::from_str(text).ok()?))
    }
}
/// Fixed-size pread snapshots: a logical path is never reopened here. Offsets
/// remain unchanged; shortening or oversized records fail honestly. A line that
/// is not UTF-8 is handed out without its text, so a damaged line costs only
/// itself. A file with such a line and no record at all is no transcript any
/// more: it fails, so that what was indexed from it before stays.
pub(crate) fn lines(
    file: &File,
    size: u64,
    mut visit: impl FnMut(Line) -> Result<()>,
) -> Result<usize> {
    if size > MAX_FILE {
        return Err(Error::TooLarge);
    }
    let (mut read, mut number, mut offset) = (0u64, 0usize, 0u64);
    let (mut damaged, mut sound) = (false, false);
    let mut pending = Vec::new();
    let mut hand_out = |bytes: &[u8]| -> Result<()> {
        let complete = bytes.ends_with(b"\n");
        let text = std::str::from_utf8(bytes);
        // A tail that only ends inside a character is still being written.
        damaged |= text.is_err_and(|error| complete || error.error_len().is_some());
        let text = text.ok();
        sound = sound
            || text.is_some_and(|text| {
                serde_json::from_str::<Value>(text).is_ok_and(|record| record.is_object())
            });
        number += 1;
        visit(Line { number, offset, text, bytes, complete })?;
        offset += bytes.len() as u64;
        Ok(())
    };
    let mut buf = [0u8; 65536];
    while read < size {
        let n = file.read_at(&mut buf[..(size - read).min(65536) as usize], read)?;
        if n == 0 {
            return Err(Error::Changed);
        }
        #[cfg(test)]
        AFTER_FIRST_READ.with(|hook| hook.take().map(|change| change()));
        read += n as u64;
        for byte in &buf[..n] {
            pending.push(*byte);
            if pending.len() > MAX_LINE {
                return Err(Error::TooLarge);
            }
            if *byte == b'\n' {
                hand_out(&pending)?;
                pending.clear();
            }
        }
    }
    if !pending.is_empty() {
        hand_out(&pending)?;
    }
    if damaged && !sound {
        return Err(Error::InvalidRequest);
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
/// Which file this is, beyond its time and size: one recreated with both
/// preserved is another file.
fn file_stamp(st: &fs::Metadata) -> String {
    format!("{}:{}:{}", stamp(st), st.dev(), st.ino())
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
    lines(file, st.len(), |line| {
        if let Some((raw, v)) = line.record() {
            parse_record(&mut meta, &mut rows, &v, codex)?;
            if want_actions {
                crate::tool_actions::extract(&mut actions, &v, raw, line.number, line.offset, codex)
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
    lines(&file, st.len(), |line| {
        let Some((raw, row)) = line.record() else {
            // A step still being written: the next Stop reads it whole.
            let written = line.complete || line.text.is_some_and(|text| text.trim().is_empty());
            return if written { Ok(()) } else { Err(Error::Changed) };
        };
        crate::tool_actions::extract_antigravity(
            &mut actions, &mut calls, &row, raw, line.number, line.offset,
        );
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
    delete_messages(&tx, sid)?;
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

/// Which rows of `msg` a session has. FTS5 has no index on such a column, and a
/// condition on it reads all messages. The table that holds them for FTS5 has one.
macro_rules! of_session {
    () => {
        "rowid IN (SELECT id FROM msg_content WHERE c0=?)"
    };
}
pub(crate) fn delete_messages(conn: &Connection, sid: &str) -> Result<()> {
    conn.execute(concat!("DELETE FROM msg WHERE ", of_session!()), [sid])?;
    Ok(())
}
/// All messages of a session: `whole` when the caller has just read them, or
/// what the store holds of it.
fn msgs_payload(conn: &Connection, sid: &str, whole: Option<&[Message]>) -> Result<Value> {
    if let Some(rows) = whole {
        let rows = rows
            .iter()
            .map(|row| json!({"ts":row.ts,"role":row.role,"content":row.content}))
            .collect::<Vec<_>>();
        return framed(json!({"session_id":sid,"rows":rows}));
    }
    let mut stmt = conn.prepare(concat!(
        "SELECT ts,role,content FROM msg WHERE ",
        of_session!(),
        " ORDER BY rowid LIMIT 20001"
    ))?;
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
    framed(json!({"session_id":sid,"rows":rows}))
}
fn framed(payload: Value) -> Result<Value> {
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
    whole: Option<&[Message]>,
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
        // Messages just read are scrubbed already. Doing it again takes longer
        // than all the rest, with the database locked.
        if op == "msgs" && whole.is_some() {
            store::append_scrubbed_op(cfg, conn, "session", op, Some(&pk), payload)?;
        } else {
            store::append_op(cfg, conn, "session", op, Some(&pk), payload)?;
        }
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
    // The signed operation is a little longer than its payload, so logging it
    // can find that too; nothing is written then.
    match msgs_payload(conn, sid, whole).and_then(|payload| log("msgs", &payload)) {
        Err(Error::TooLarge) => Ok(()),
        done => done,
    }
}
/// The session a Claude Code or DOXA transcript is named after, and the folder
/// it lies in. DOXA names that one after the project, Claude Code after the
/// folder the session was started in: see `session_project`.
pub(crate) fn identity(path: &Path) -> Result<(String, String)> {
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
fn filed_project(conn: &Connection, sid: &str) -> Result<Option<String>> {
    Ok(conn
        .query_row("SELECT project FROM sessions WHERE session_id=?", [sid], |r| r.get(0))
        .optional()?
        .flatten())
}
/// The project of a session that was started in `cwd` and whose transcript lies
/// in `folder`: the one memory has there, so that a session of a subfolder or a
/// linked worktree is found where its repository is searched.
fn session_project(conn: &Connection, sid: &str, folder: &str, cwd: Option<&str>) -> Result<String> {
    let cwd = cwd.map(Path::new).filter(|cwd| cwd.is_absolute());
    let Some(cwd) = cwd.filter(|cwd| config::checkout_slug(cwd) == folder) else {
        return Ok(folder.into());
    };
    let project = config::project_slug(cwd);
    if project == folder && !cwd.exists() {
        // A removed worktree or a moved checkout. What it belongs to is known
        // only from before.
        return Ok(filed_project(conn, sid)?.unwrap_or(project));
    }
    Ok(project)
}
/// File the sessions of an earlier build, which took the folder of a transcript
/// for the project, under their project. It happens once and reads no transcript.
fn refile_sessions(conn: &mut Connection) -> Result<()> {
    const DONE: &str = "sessions_by_project";
    let done = conn
        .query_row("SELECT 1 FROM index_state WHERE key=?", [DONE], |_| Ok(()))
        .optional()?;
    if done.is_some() {
        return Ok(());
    }
    let filed = conn
        .prepare("SELECT session_id,project,cwd FROM sessions WHERE project IS NOT NULL AND cwd IS NOT NULL")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<std::result::Result<Vec<(String, String, String)>, _>>()?;
    let mut projects = BTreeMap::new();
    let mut moves = VecDeque::new();
    for (sid, folder, cwd) in filed {
        let dir = Path::new(&cwd);
        if !dir.is_absolute() || config::checkout_slug(dir) != folder {
            continue;
        }
        let project = projects.entry(cwd.clone()).or_insert_with(|| config::project_slug(dir));
        if *project != folder {
            moves.push_back((sid, folder, project.clone()));
        }
    }
    loop {
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let since = std::time::Instant::now();
        while let Some((sid, folder, project)) = moves.pop_front() {
            let still = tx.execute(
                "UPDATE sessions SET project=? WHERE session_id=? AND project=?",
                [&project, &sid, &folder],
            )?;
            if still > 0 {
                // No word of this column is in the search index. Changed through
                // `msg`, each message would be taken out of it and put back.
                tx.execute("UPDATE msg_content SET c1=? WHERE c0=?", [&project, &sid])?;
                tx.execute("UPDATE tool_actions SET project=? WHERE session_id=?", [&project, &sid])?;
            }
            if since.elapsed() >= LOCKED {
                break;
            }
        }
        if moves.is_empty() {
            tx.execute("INSERT OR REPLACE INTO index_state(key,value) VALUES(?,'1')", [DONE])?;
            tx.commit()?;
            return Ok(());
        }
        tx.commit()?;
        std::thread::sleep(RELEASED);
    }
}
fn write_rows(conn: &Connection, sid: &str, project: &str, rows: &[Message]) -> Result<()> {
    let mut stmt =
        conn.prepare("INSERT INTO msg(session_id,project,ts,role,content) VALUES(?,?,?,?,?)")?;
    for row in rows {
        stmt.execute(params![sid, project, row.ts, row.role, row.content])?;
    }
    Ok(())
}
/// A digest of the lines a live cursor has passed. The newline is left out of
/// it: the last line can be read just before its newline is written.
#[derive(Default)]
struct Prefix(sha2::Sha256);
impl Prefix {
    fn add(&mut self, line: &[u8]) {
        use sha2::Digest;
        self.0.update(line.strip_suffix(b"\n").unwrap_or(line));
        self.0.update(b"\n");
    }
    fn digest(&self) -> String {
        use sha2::Digest;
        format!("{:x}", self.0.clone().finalize())
    }
}
/// What one pass over a live transcript found.
struct Live {
    /// The row of `files` it went on from.
    seen: Option<Seen>,
    start: usize,
    consumed: usize,
    incomplete: bool,
    prefix: Prefix,
    /// Working directory, title and engine as they were recorded before.
    original: (Option<String>, Option<String>, String),
    meta: Metadata,
    rows: Vec<Message>,
    actions: crate::tool_actions::Extracted,
}
/// Read what a transcript has beyond the recorded cursor, without writing.
fn read_live(conn: &Connection, file: &File, size: u64, pathkey: &str, sid: &str) -> Result<Live> {
    let seen = recorded(conn, pathkey)?;
    let mut start = usize::try_from(seen.as_ref().and_then(|seen| seen.1).unwrap_or(0))
        .map_err(|_| Error::InvalidRequest)?;
    let old: Option<(Option<String>, Option<String>, String)> = conn
        .query_row("SELECT cwd,title,engine FROM sessions WHERE session_id=?", [sid], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .optional()?;
    let original = old.unwrap_or_else(|| (None, None, "claude".into()));
    loop {
        // What the cursor stands on. A version that does not keep this leaves
        // none, or one of another length; the transcript is then read anew.
        let held: Option<(String, Option<String>)> = conn
            .query_row(
                "SELECT sha256,first_prompt FROM index_prefix WHERE path=? AND lines=?",
                params![pathkey, crate::beliefs::sql_integer(start)?],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?
            .filter(|_| start > 0);
        let first_prompt = held.as_ref().and_then(|held| held.1.as_deref());
        let mut live = Live {
            seen: seen.clone(),
            start,
            consumed: start,
            incomplete: false,
            prefix: Prefix::default(),
            original: original.clone(),
            meta: Metadata {
                cwd: original.0.clone(),
                title: original.1.clone(),
                engine: original.2.clone(),
                internal: first_prompt == Some("internal"),
                prompted: first_prompt == Some("work"),
                ..Metadata::default()
            },
            rows: Vec::new(),
            actions: crate::tool_actions::Extracted::default(),
        };
        let mut grown = start == 0;
        let total = lines(file, size, |line| {
            if line.number <= start {
                live.prefix.add(line.bytes);
                if line.number == start {
                    grown = held.as_ref().is_some_and(|held| held.0 == live.prefix.digest());
                }
                return Ok(());
            }
            let record = line.record();
            if record.is_some() || line.complete {
                live.consumed = line.number;
                live.prefix.add(line.bytes);
            } else {
                // Cut in its JSON or inside a character: read again later.
                live.incomplete = true
            }
            if let Some((raw, v)) = record {
                parse_record(&mut live.meta, &mut live.rows, &v, false)?;
                crate::tool_actions::extract(&mut live.actions, &v, raw, line.number, line.offset, false)
            }
            Ok(())
        })?;
        // A replaced/truncated file cannot retain a cursor beyond EOF, nor one
        // that stands on other lines. Read it from the start then.
        if total < start || !grown {
            start = 0;
            continue;
        }
        let meta = &mut live.meta;
        meta.cwd = safe_optional(&meta.cwd)?;
        meta.title = safe_optional(&meta.title)?;
        meta.first_ts = safe_optional(&meta.first_ts)?;
        meta.last_ts = safe_optional(&meta.last_ts)?;
        return Ok(live);
    }
}
/// Write one pass over a live transcript inside the caller's transaction.
fn write_live(
    cfg: &Config,
    conn: &Connection,
    logical_path: &Path,
    current: &str,
    (sid, project): (&str, &str),
    live: &Live,
) -> Result<()> {
    let Live { start, meta, rows, .. } = live;
    let whole = *start == 0;
    if whole {
        delete_messages(conn, sid)?;
        crate::tool_actions::delete_session(conn, sid)?;
    }
    write_rows(conn, sid, project, rows)?;
    if meta.internal {
        crate::tool_actions::remove_session(conn, sid)?;
    } else {
        crate::tool_actions::write(cfg, conn, sid, project, logical_path, &live.actions)?;
    }
    if !rows.is_empty()
        || (&meta.cwd, &meta.title, &meta.engine)
            != (&live.original.0, &live.original.1, &live.original.2)
        || whole
    {
        let count: i64 =
            conn.query_row("SELECT count(*) FROM msg_content WHERE c0=?", [sid], |r| r.get(0))?;
        if count < 0 {
            return Err(Error::InvalidRequest);
        }
        let first = rows.first().map(|r| r.ts.clone());
        let last = rows.last().map(|r| r.ts.clone());
        conn.execute("INSERT INTO sessions(session_id,project,cwd,title,first_ts,last_ts,messages,engine) VALUES(?,?,?,?,?,?,?,?) ON CONFLICT(session_id) DO UPDATE SET messages=excluded.messages,project=excluded.project,cwd=coalesce(sessions.cwd,excluded.cwd),title=coalesce(excluded.title,sessions.title),last_ts=coalesce(excluded.last_ts,sessions.last_ts),engine=excluded.engine",params![sid,project,meta.cwd,meta.title,first,last,count,meta.engine])?;
        emit(cfg, conn, sid, project, whole.then_some(rows.as_slice()))?;
    }
    conn.execute(
        "INSERT OR REPLACE INTO files(path,stamp,lines_indexed) VALUES(?,?,?)",
        params![
            logical_path.to_string_lossy(),
            if live.incomplete { None } else { Some(current) },
            crate::beliefs::sql_integer(live.consumed)?
        ],
    )?;
    conn.execute(
        "INSERT OR REPLACE INTO index_prefix(path,lines,sha256,first_prompt) VALUES(?,?,?,?)",
        params![
            logical_path.to_string_lossy(),
            crate::beliefs::sql_integer(live.consumed)?,
            live.prefix.digest(),
            match (meta.internal, meta.prompted) {
                (true, _) => Some("internal"),
                (_, true) => Some("work"),
                _ => None,
            }
        ],
    )?;
    Ok(())
}
/// The caller owns the descriptor. In a transaction of the caller's, a savepoint
/// isolates a failure. Without one the transcript, which can be long, is read
/// before the database is locked.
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
    let (sid, folder) = identity(logical_path)?;
    let pathkey = logical_path.to_string_lossy();
    let owned = conn.is_autocommit();
    let mut early = None;
    if owned {
        early = Some(read_live(conn, file, st.len(), &pathkey, &sid)?);
        conn.execute_batch("BEGIN IMMEDIATE")?
    }
    let savepoint = format!("index_live_{}", uuid::Uuid::new_v4().simple());
    conn.execute_batch(&format!("SAVEPOINT {savepoint}"))?;
    let result = (|| {
        let live = match early {
            Some(live) if !overtaken(conn, &pathkey, live.seen.as_ref())? => live,
            _ => read_live(conn, file, st.len(), &pathkey, &sid)?,
        };
        // More of a session goes where the rest of it is.
        let filed = if live.start > 0 { filed_project(conn, &sid)? } else { None };
        let project = match filed {
            Some(project) => project,
            None => session_project(conn, &sid, &folder, live.meta.cwd.as_deref())?,
        };
        write_live(cfg, conn, logical_path, &stamp(&st), (&sid, &project), &live)?;
        Ok((live.rows.len(), live.consumed))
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
/// Files and folders of transcripts that an index run left out, by path, each
/// with the reason. The run goes on without them, and what was indexed from
/// them before stays. The table keeps the list of the last run for `lore
/// doctor`, and spares the next run reading an unchanged file again.
#[derive(Default)]
pub(crate) struct Refused {
    files: BTreeMap<String, (String, Option<String>)>,
    /// What the run before refused for its content: path, reason and stamp.
    judged: BTreeMap<String, (String, String)>,
    /// Set when a whole source, such as the Codex folder, cannot be listed.
    source: Option<Error>,
}
const REFUSED_TABLE: &str = "CREATE TABLE IF NOT EXISTS index_refused(
    path TEXT PRIMARY KEY, reason TEXT NOT NULL, stamp TEXT)";
/// Entries shown of the list, and characters of each path, from its end.
const REFUSED_SHOWN: usize = 20;
const REFUSED_CHARS: usize = 400;
impl Refused {
    fn add(&mut self, path: &Path, reason: &str, stamp: Option<&str>) {
        let entry = (reason.to_owned(), stamp.map(str::to_owned));
        self.files.insert(path.to_string_lossy().into_owned(), entry);
    }
    /// Note why a file could not be used. What is in a file is judged once, as
    /// long as `st` stays the same; whether it can be read, in every run.
    fn note(&mut self, path: &Path, error: Error, st: Option<&fs::Metadata>) {
        let (reason, lasting) = match error {
            Error::UnsafePath => ("unsafe_path", false),
            Error::Changed => ("changed", false),
            Error::TooLarge => ("too_large", true),
            Error::InvalidRequest => ("bad_content", true),
            _ => ("unreadable", false),
        };
        let stamp = st.filter(|_| lasting).map(Self::stamp);
        self.add(path, reason, stamp.as_deref());
    }
    /// Which file was judged, and by which build: a later one may read it.
    fn stamp(st: &fs::Metadata) -> String {
        format!("{}:{}", file_stamp(st), env!("CARGO_PKG_VERSION"))
    }
    /// Open a listed file and check that it is safe to read. None when it is
    /// not, when it is gone since it was listed, or when its content was
    /// refused before and is still the same.
    fn open(&mut self, path: &Path) -> Option<(File, fs::Metadata)> {
        let open = || {
            let Some(file) = crate::files::open_regular_if_exists(path, MAX_FILE as usize)? else {
                return Ok(None);
            };
            let st = descriptor(&file)?;
            Ok(Some((file, st)))
        };
        let (file, st) = open().unwrap_or_else(|error| {
            self.note(path, error, None);
            None
        })?;
        if let Some((reason, stamp)) = self.judged.get(path.to_string_lossy().as_ref()).cloned() {
            if stamp == Self::stamp(&st) {
                self.add(path, &reason, Some(&stamp));
                return None;
            }
        }
        Some((file, st))
    }
    /// Fails when a whole source is missing from what was listed.
    pub(crate) fn sources_listed(&self) -> Result<()> {
        self.source.map_or(Ok(()), Err)
    }
    fn save(&self, conn: &Connection) -> Result<()> {
        conn.execute("DELETE FROM index_refused", [])?;
        let mut insert = conn.prepare("INSERT INTO index_refused(path,reason,stamp) VALUES(?,?,?)")?;
        for (path, (reason, stamp)) in &self.files {
            insert.execute(params![path, reason, stamp])?;
        }
        Ok(())
    }
}
/// How many files the last index run left out, and the first of them.
pub(crate) fn refused(conn: &Connection) -> Result<Value> {
    let count: i64 = conn.query_row("SELECT count(*) FROM index_refused", [], |r| r.get(0))?;
    let mut stmt = conn.prepare("SELECT path,reason FROM index_refused ORDER BY path LIMIT ?")?;
    let mut files = Vec::new();
    for row in stmt.query_map([REFUSED_SHOWN as i64], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    })? {
        let (path, reason) = row?;
        // A name is data from outside: no secret, no terminal control.
        let path = path.replace(char::is_control, "\u{fffd}");
        let path = scrub::scrub(&path).unwrap_or_else(|_| "[REDACTED:path]".into());
        let extra = path.chars().count().saturating_sub(REFUSED_CHARS);
        files.push(json!({"path":path.chars().skip(extra).collect::<String>(),"reason":reason}));
    }
    Ok(json!({"count":count,"files":files}))
}
/// Write what one file holds, or nothing of it. An error of the database ends
/// the run; any other one is the file's own and is returned inside.
fn contained<T>(conn: &Connection, write: impl FnOnce() -> Result<T>) -> Result<Result<T>> {
    conn.execute_batch("SAVEPOINT index_file")?;
    let written = write();
    match written {
        Err(error @ (Error::Unavailable | Error::Timeout)) => return Err(error),
        Err(_) => conn.execute_batch("ROLLBACK TO index_file")?,
        Ok(_) => {}
    }
    conn.execute_batch("RELEASE index_file")?;
    Ok(written)
}
/// What is recorded of a file: its stamp and how far a live session read it.
type Seen = (Option<String>, Option<i64>);
/// Whether another process indexed a file since `cached` was read. What it
/// wrote is at least as new as what this run holds.
fn overtaken(conn: &Connection, path: &str, cached: Option<&Seen>) -> Result<bool> {
    Ok(recorded(conn, path)?.as_ref() != cached)
}
fn recorded(conn: &Connection, path: &str) -> Result<Option<Seen>> {
    Ok(conn
        .query_row("SELECT stamp,lines_indexed FROM files WHERE path=?", [path], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .optional()?)
}
type Parsed = (Metadata, Vec<Message>, crate::tool_actions::Extracted);
/// What a parsed transcript is to the index.
enum Holds {
    /// One of LORE's own reviews: session and project.
    Internal(String, String),
    Session(String, String, Parsed),
    /// Named by what it holds.
    Omp(Parsed),
}
/// Transcripts that were read and are still to be written. A commit waits for
/// the disk, so there is not one for each.
struct Batch<'a> {
    cfg: &'a Config,
    force: bool,
    files: VecDeque<(PathBuf, fs::Metadata, Option<Seen>, Holds)>,
    /// Rows for `codex_files`.
    judged: Vec<(String, String, Option<String>, &'static str)>,
    bytes: u64,
    /// `LOCKED`, except in tests.
    locked: std::time::Duration,
    since: std::time::Instant,
    indexed: usize,
    skipped: usize,
}
/// What a batch may hold: enough to be worth a commit. Small in tests, so that
/// they see several.
const BATCH_BYTES: u64 = if cfg!(test) { 1 << 20 } else { 16 << 20 };
/// How long writing a batch may hold the lock, and how long it then lets go when
/// there is more. SQLite looks for a free lock at least every 100 ms, and gives
/// up after the timeout of the process that waits.
const LOCKED: std::time::Duration = std::time::Duration::from_millis(200);
const RELEASED: std::time::Duration = std::time::Duration::from_millis(110);
impl Batch<'_> {
    fn add(
        &mut self,
        conn: &mut Connection,
        refused: &mut Refused,
        file: (PathBuf, fs::Metadata, Option<Seen>, Holds),
    ) -> Result<()> {
        if self.files.is_empty() {
            self.since = std::time::Instant::now();
        }
        self.bytes += file.1.len();
        self.files.push_back(file);
        if self.bytes >= BATCH_BYTES || self.since.elapsed().as_secs() >= 2 {
            self.write(conn, refused)?;
        }
        Ok(())
    }
    fn write(&mut self, conn: &mut Connection, refused: &mut Refused) -> Result<()> {
        self.bytes = 0;
        loop {
            self.write_some(conn, refused)?;
            if self.files.is_empty() {
                return Ok(());
            }
            std::thread::sleep(RELEASED);
        }
    }
    fn write_some(&mut self, conn: &mut Connection, refused: &mut Refused) -> Result<()> {
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let since = std::time::Instant::now();
        for (path, stamp, thread, holds) in self.judged.drain(..) {
            tx.execute(
                "INSERT OR REPLACE INTO codex_files(path,stamp,thread,holds) VALUES(?,?,?,?)",
                params![path, stamp, thread, holds],
            )?;
        }
        while let Some((path, st, seen, holds)) = self.files.pop_front() {
            let pathkey = path.to_string_lossy();
            let written = contained(&tx, || {
                if !self.force && overtaken(&tx, &pathkey, seen.as_ref())? {
                    return Ok(false);
                }
                self.store(&tx, &path, &stamp(&st), holds)
            })?;
            match written {
                Ok(true) => self.indexed += 1,
                Ok(false) => self.skipped += 1,
                Err(error) => refused.note(&path, error, Some(&st)),
            }
            if since.elapsed() >= self.locked {
                break;
            }
        }
        tx.commit()?;
        Ok(())
    }
    /// Whether the file held a session to index.
    fn store(&self, tx: &Connection, path: &Path, current: &str, holds: Holds) -> Result<bool> {
        match holds {
            Holds::Internal(sid, project) => {
                mark_internal_reviewed(tx, &sid, &project)?;
                delete_messages(tx, &sid)?;
                crate::tool_actions::remove_session(tx, &sid)?;
                tx.execute("DELETE FROM sessions WHERE session_id=?", [&sid])?;
                tx.execute(
                    "INSERT OR REPLACE INTO files(path,stamp) VALUES(?,?)",
                    params![path.to_string_lossy(), current],
                )?;
                Ok(false)
            }
            Holds::Session(sid, project, (meta, rows, actions)) => {
                let names = (sid.as_str(), project.as_str());
                replace_session(self.cfg, tx, path, current, names, &meta, &rows, &actions)?;
                Ok(true)
            }
            Holds::Omp(parsed) => Ok(index_omp(self.cfg, tx, path, current, parsed)?.is_some()),
        }
    }
}
/// Codex threads that belong to DOXA sessions. DOXA writes those sessions to
/// its own transcripts, so their rollouts are not indexed a second time.
fn doxa_threads(cfg: &Config, refused: &mut Refused) -> Result<BTreeSet<String>> {
    let mut threads = BTreeSet::new();
    for path in in_folders(&cfg.projects, ".codex.json", refused)? {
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
    // `lore index` names what is left out here.
    let mut refused = Refused::default();
    let owned = doxa_threads(cfg, &mut refused)?;
    let mut found = Vec::new();
    let paths = collect(&cfg.codex_sessions, CODEX_LEVELS, ".jsonl", &mut refused)?;
    refused.sources_listed()?;
    for path in paths {
        let Some((file, _)) = refused.open(&path) else {
            continue;
        };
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
    delete_messages(conn, sid)?;
    write_rows(conn, sid, project, rows)?;
    crate::tool_actions::delete_session(conn, sid)?;
    crate::tool_actions::write(cfg, conn, sid, project, path, actions)?;
    conn.execute("INSERT OR REPLACE INTO sessions(session_id,project,cwd,title,first_ts,last_ts,messages,engine) VALUES(?,?,?,?,?,?,?,?)",params![sid,project,meta.cwd,meta.title,meta.first_ts,meta.last_ts,crate::beliefs::sql_integer(rows.len())?,meta.engine])?;
    conn.execute(
        "INSERT OR REPLACE INTO files(path,stamp) VALUES(?,?)",
        params![path.to_string_lossy(), stamp],
    )?;
    emit(cfg, conn, sid, project, Some(rows))
}
/// Index the parse of one oh-my-pi session file in place of what was indexed
/// for it. Returns its session id and working directory when it holds a session.
fn index_omp(
    cfg: &Config,
    conn: &Connection,
    path: &Path,
    current: &str,
    (meta, rows, actions): (Metadata, Vec<Message>, crate::tool_actions::Extracted),
) -> Result<Option<(String, String, crate::tool_actions::Extracted)>> {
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
    let project = session_project(conn, id, &config::checkout_slug(Path::new(cwd)), Some(cwd))?;
    if meta.internal {
        delete_messages(conn, id)?;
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
        let parsed = crate::omp::parse_fd(&file, true)?;
        let mut conn = store::connect(cfg)?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let found = index_omp(cfg, &tx, path, &current, parsed)?;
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
    let mut refused = Refused::default();
    let threads = doxa_threads(cfg, &mut refused)?;
    refused.sources_listed()?;
    if meta.internal || threads.contains(id) {
        return Ok(());
    }
    let sid = format!("codex:{id}");
    let mut conn = store::connect(cfg)?;
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let project = session_project(&tx, &sid, &config::checkout_slug(Path::new(cwd)), Some(cwd))?;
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
/// Folders of rollouts below the Codex sessions root: Codex makes three.
const CODEX_LEVELS: usize = 16;
/// The files named `*suffix` in `root` and up to `levels` folders below it. A
/// folder that cannot be listed is left out alone, `root` too: other sources
/// hold sessions of their own.
fn collect(root: &Path, levels: usize, suffix: &str, refused: &mut Refused) -> Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    if !root.exists() {
        return Ok(found);
    }
    let is_folder = fs::symlink_metadata(root).is_ok_and(|st| st.is_dir());
    if !is_folder {
        refused.note(root, Error::UnsafePath, None);
        refused.source = Some(Error::UnsafePath);
        return Ok(found);
    }
    let mut folders = vec![(root.to_owned(), levels)];
    while let Some((folder, levels)) = folders.pop() {
        let entries = match fs::read_dir(&folder) {
            Ok(entries) => entries,
            // Gone since its parent was listed.
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => {
                let error = Error::from(error);
                refused.note(&folder, error, None);
                if folder == root {
                    refused.source = Some(error);
                }
                continue;
            }
        };
        for entry in entries {
            let entry = match entry {
                Ok(entry) => entry,
                Err(error) => {
                    refused.note(&folder, error.into(), None);
                    break;
                }
            };
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() && levels > 0 {
                folders.push((entry.path(), levels - 1));
            } else if kind.is_file() && entry.file_name().as_bytes().ends_with(suffix.as_bytes()) {
                found.push(entry.path());
                if found.len() > 100000 {
                    return Err(Error::TooLarge);
                }
            }
        }
    }
    found.sort();
    Ok(found)
}
/// The files named `*suffix` one folder below `root`: `<root>/<folder>/<file>`.
pub(crate) fn in_folders(root: &Path, suffix: &str, refused: &mut Refused) -> Result<Vec<PathBuf>> {
    let mut found = collect(root, 1, suffix, refused)?;
    found.retain(|path| path.parent().and_then(Path::parent) == Some(root));
    Ok(found)
}
pub fn index(cfg: &Config, req: &Value) -> Result<Value> {
    let force = req
        .get("force")
        .map_or(Some(false), Value::as_bool)
        .ok_or(Error::InvalidRequest)?;
    Ok(run(cfg, force)?.0)
}
/// One index run. Beside its report it returns the error of a source that
/// could not be listed at all: the others are indexed then.
///
/// Reading transcripts can take minutes. The database is locked only to write
/// what a batch of them holds, so that hooks and sessions can write in between.
pub(crate) fn run(cfg: &Config, force: bool) -> Result<(Value, Option<Error>)> {
    let mut refused = Refused::default();
    let mut threads = doxa_threads(cfg, &mut refused)?;
    let mut conn = store::connect(cfg)?;
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    tx.execute_batch(REFUSED_TABLE)?;
    if !force {
        refused.judged = tx
            .prepare("SELECT path,reason,stamp FROM index_refused WHERE stamp IS NOT NULL")?
            .query_map([], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?))))?
            .collect::<std::result::Result<_, _>>()?;
    }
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
    if !refused.files.is_empty() {
        // A folder that cannot be listed may name more threads: keep those the
        // last run knew, or their rollouts would be indexed a second time.
        let last: Option<String> = tx
            .query_row("SELECT value FROM index_state WHERE key='codex_sidecar_threads'", [], |r| {
                r.get(0)
            })
            .optional()?;
        let last = last.and_then(|last| serde_json::from_str::<BTreeSet<String>>(&last).ok());
        threads.extend(last.unwrap_or_default());
    }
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
    // An earlier build sharing the store compares this value and starts over
    // when it differs, so it stays up to date.
    tx.execute(
        "INSERT OR REPLACE INTO index_state(key,value) VALUES('codex_sidecar_threads',?)",
        [state],
    )?;
    for thread in &threads {
        let sid = format!("codex:{thread}");
        let indexed: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM sessions WHERE session_id=?1)
                 OR EXISTS(SELECT 1 FROM tool_actions WHERE session_id=?1)",
            [&sid],
            |r| r.get(0),
        )?;
        if !indexed {
            continue;
        }
        delete_messages(&tx, &sid)?;
        crate::tool_actions::remove_session(&tx, &sid)?;
        tx.execute("DELETE FROM sessions WHERE session_id=?", [sid])?;
        // Also a rollout that is absent now: back unchanged, it must be read
        // again once DOXA lets go of the thread.
        tx.execute(
            "DELETE FROM files WHERE path IN (SELECT path FROM codex_files WHERE thread=?)",
            [thread],
        )?;
    }
    let cached: BTreeMap<String, Seen> = tx
        .prepare("SELECT path,stamp,lines_indexed FROM files")?
        .query_map([], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?))))?
        .collect::<std::result::Result<_, _>>()?;
    tx.commit()?;
    refile_sessions(&mut conn)?;
    let claude = in_folders(&cfg.projects, ".jsonl", &mut refused)?;
    let codex = collect(&cfg.codex_sessions, CODEX_LEVELS, ".jsonl", &mut refused)?;
    let mut batch = Batch {
        cfg,
        force,
        files: VecDeque::new(),
        judged: Vec::new(),
        bytes: 0,
        locked: LOCKED,
        since: std::time::Instant::now(),
        indexed: 0,
        skipped: 0,
    };
    // One bad file must not roll back the whole run and freeze every other
    // session: it is parsed before anything is written, and refused alone.
    for (path, native) in claude
        .into_iter()
        .map(|p| (p, false))
        .chain(codex.into_iter().map(|p| (p, true)))
    {
        // A copy such as `<id>.bak.jsonl` names no session. A rollout names its
        // own inside.
        let named = identity(&path).ok().filter(|_| !native);
        if named.is_none() && !native {
            refused.add(&path, "bad_name", None);
            continue;
        }
        let Some((file, st)) = refused.open(&path) else {
            continue;
        };
        let pathkey = path.to_string_lossy().into_owned();
        let current = stamp(&st);
        // A rollout recreated with its time and size may belong to another
        // thread.
        let identity_stamp = file_stamp(&st);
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
                        Err(error) => {
                            refused.note(&path, error, Some(&st));
                            continue;
                        }
                    };
                    batch.judged.push((pathkey.clone(), identity_stamp, thread.clone(), holds));
                    (thread, holds.to_owned())
                }
            };
            if holds == "too_much" {
                refused.note(&path, Error::TooLarge, None);
                continue;
            }
            if thread.is_some_and(|id| threads.contains(&id)) {
                if cached.contains_key(&pathkey) {
                    conn.execute("DELETE FROM files WHERE path=?", [&pathkey])?;
                }
                continue;
            }
            if holds == "nothing" {
                continue;
            }
        }
        let seen = cached.get(&pathkey);
        if !force && seen.and_then(|seen| seen.0.as_ref()) == Some(&current) {
            batch.skipped += 1;
            continue;
        }
        let parsed = match parsed {
            Some(found) => Ok(found),
            None => parse_transcript_actions_fd(&file, native),
        };
        let (meta, rows, actions) = match parsed {
            Ok(found) => found,
            Err(error) => {
                refused.note(&path, error, Some(&st));
                continue;
            }
        };
        let holds = match (named, meta.session_id.as_deref(), meta.cwd.as_deref()) {
            (Some((sid, folder)), ..) if meta.internal => Holds::Internal(sid, folder),
            (Some((sid, folder)), _, cwd) => {
                let project = session_project(&conn, &sid, &folder, cwd)?;
                Holds::Session(sid, project, (meta, rows, actions))
            }
            (None, Some(id), Some(cwd)) if !meta.internal => {
                let (sid, folder) = (format!("codex:{id}"), config::checkout_slug(Path::new(cwd)));
                let project = session_project(&conn, &sid, &folder, Some(cwd))?;
                Holds::Session(sid, project, (meta, rows, actions))
            }
            _ => continue,
        };
        batch.add(&mut conn, &mut refused, (path, st, seen.cloned(), holds))?;
    }
    // oh-my-pi sessions are named by their own id.
    for path in crate::omp::session_files(cfg, &mut refused)? {
        let Some((file, st)) = refused.open(&path) else {
            continue;
        };
        let pathkey = path.to_string_lossy().into_owned();
        let current = stamp(&st);
        let seen = cached.get(&pathkey);
        if !force && seen.and_then(|seen| seen.0.as_ref()) == Some(&current) {
            batch.skipped += 1;
            continue;
        }
        match crate::omp::parse_fd(&file, true) {
            Ok(parsed) => {
                batch.add(&mut conn, &mut refused, (path, st, seen.cloned(), Holds::Omp(parsed)))?
            }
            Err(error) => refused.note(&path, error, Some(&st)),
        }
    }
    batch.write(&mut conn, &mut refused)?;
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    refused.save(&tx)?;
    let left_out = self::refused(&tx)?;
    tx.commit()?;
    let report = json!({"indexed":batch.indexed,"skipped":batch.skipped,"refused":left_out["count"],"refused_files":left_out["files"]});
    Ok((report, refused.source))
}
/// The words a query searches for, each with its byte offset in the query. What
/// the tokenizer of the index takes for a letter or digit is one here too, in
/// any script: a word cut inside finds other words.
fn words(query: &str) -> Vec<(usize, &str)> {
    static WORD: OnceLock<regex::Regex> = OnceLock::new();
    WORD.get_or_init(|| {
        regex::Regex::new(r"[\p{L}\p{N}\p{M}\p{Co}_./:-]+").expect("static query grammar")
    })
    .find_iter(query)
    .map(|word| (word.start(), word.as_str()))
    .collect()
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
            word.chars().any(char::is_alphanumeric)
                && (quoted.iter().any(|range| range.contains(at)) || !filler(word))
        })
        .map(|(_, word)| format!("\"{word}\""))
        .collect::<Vec<_>>();
    if kept.is_empty() {
        return fts_expr(query, " OR ");
    }
    kept.join(" OR ")
}
/// The folder below `projects_dir` that holds the transcript of a hit. It is
/// what the caller of `session_search_v1` opens, and not always the project.
fn transcript_folder(cfg: &Config, conn: &Connection, sid: &str, project: String) -> Result<String> {
    let cwd: Option<String> = conn
        .query_row("SELECT cwd FROM sessions WHERE session_id=?", [sid], |r| r.get(0))
        .optional()?
        .flatten();
    let folder = cwd.map(|cwd| config::checkout_slug(Path::new(&cwd)));
    let holds = |folder: &String| cfg.projects.join(folder).join(format!("{sid}.jsonl")).is_file();
    Ok(folder.filter(|folder| *folder != project && !holds(&project) && holds(folder)).unwrap_or(project))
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
                    let project = transcript_folder(cfg, &conn, &sid, project)?;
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
                let project = transcript_folder(cfg, &conn, &sid, project)?;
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
    /// What a search finds of the one transcript, and the live cursor's answer.
    fn live_texts(cfg: &Config, path: &Path) -> Vec<String> {
        let conn = store::connect(cfg).unwrap();
        index_live_fd(cfg, &conn, &open_regular(path).unwrap(), path).unwrap();
        let mut query = conn.prepare("SELECT content FROM msg ORDER BY rowid").unwrap();
        let rows = query.query_map([], |r| r.get(0)).unwrap();
        rows.collect::<std::result::Result<_, _>>().unwrap()
    }
    #[test]
    fn a_rewritten_transcript_is_not_taken_for_a_grown_one() {
        let (_temp, cfg) = fixture();
        let dir = cfg.projects.join("fixture");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("owned.jsonl");
        fs::write(&path, format!("{}{}", user("old one"), user("old two"))).unwrap();
        assert_eq!(live_texts(&cfg, &path), ["old one", "old two"]);
        // As many lines as before, then more of them.
        fs::write(&path, format!("{}{}", user("new one"), user("new two"))).unwrap();
        assert_eq!(live_texts(&cfg, &path), ["new one", "new two"]);
        fs::write(&path, [user("a"), user("b"), user("c")].concat()).unwrap();
        assert_eq!(live_texts(&cfg, &path), ["a", "b", "c"]);
        // A grown one still costs only its new lines.
        fs::write(&path, [user("a"), user("b"), user("c"), user("d")].concat()).unwrap();
        let conn = store::connect(&cfg).unwrap();
        let grown = index_live_fd(&cfg, &conn, &open_regular(&path).unwrap(), &path).unwrap();
        assert_eq!(grown, (1, 4));
        // An earlier version leaves a cursor without a checked prefix.
        conn.execute("DELETE FROM index_prefix", []).unwrap();
        fs::write(&path, [user("w"), user("x"), user("y"), user("z")].concat()).unwrap();
        assert_eq!(live_texts(&cfg, &path), ["w", "x", "y", "z"]);
    }
    #[test]
    fn a_live_session_is_judged_by_its_first_prompt_only() {
        let (_temp, cfg) = fixture();
        let dir = cfg.projects.join("fixture");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("owned.jsonl");
        let prompt = user("You are the background memory reviewer: what does this line do?");
        let events = |conn: &Connection| -> i64 {
            conn.query_row("SELECT count(*) FROM external_events", [], |r| r.get(0)).unwrap()
        };
        fs::write(&path, user("plain work")).unwrap();
        live_texts(&cfg, &path);
        let conn = store::connect(&cfg).unwrap();
        conn.execute("INSERT INTO external_events(session_id,project,kind,ts,writer,caller,payload,payload_sha256,appended_at) VALUES('owned','fixture','check','t','gate','terminal','{}','','t')", []).unwrap();
        // Someone quotes LORE's prompt later in the session.
        fs::write(&path, format!("{}{prompt}", user("plain work"))).unwrap();
        assert_eq!(live_texts(&cfg, &path).len(), 2);
        assert_eq!(events(&conn), 1);
        // And a reviewer's own session stays out, whatever follows its prompt.
        let own = dir.join("reviewer.jsonl");
        fs::write(&own, &prompt).unwrap();
        live_texts(&cfg, &own);
        fs::write(&own, format!("{prompt}{}", user("the answer"))).unwrap();
        assert_eq!(live_texts(&cfg, &own).len(), 2);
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
            ("Was hat der Kunde in Köln bestellt?", "hat der Kunde Köln bestellt"),
            // Marks belong to their letter, punctuation of any script does not.
            ("ist die Pru\u{308}fung „aus“?", "ist die Pru\u{308}fung aus"),
            ("где проверка—в Köln/src?", "где проверка в Köln/src"),
            // Nothing but filler: all of it counts.
            ("What was it that you did?", "What was it that you did"),
            ("a -- b", "a -- b"),
        ] {
            let quoted = words.split(' ').map(|word| format!("\"{word}\""));
            let expected = quoted.collect::<Vec<_>>().join(" OR ");
            assert_eq!(question_expr(question), expected, "{question}");
        }
        assert_eq!(question_expr("漢字?"), "\"漢字\"");
        assert_eq!(question_expr("—?"), "");
        assert_eq!(fts_expr("what is a/b, 3?", " "), "\"what\" \"is\" \"a/b\" \"3\"");
    }
    /// `text`, cut after the first byte of its last character `ü`.
    fn cut(text: &str) -> &[u8] {
        &text.as_bytes()[..=text.rfind('ü').unwrap()]
    }
    #[test]
    fn live_cursor_waits_for_a_cut_tail_and_passes_a_damaged_line() {
        let (_temp, cfg) = fixture();
        let dir = cfg.projects.join("fixture");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("owned.jsonl");
        let second = user("second entry für");
        let mut body = user("first entry").into_bytes();
        body.extend(cut(&second));
        fs::write(&path, &body).unwrap();
        let conn = store::connect(&cfg).unwrap();
        let live = || index_live_fd(&cfg, &conn, &open_regular(&path).unwrap(), &path).unwrap();
        let stamped = || -> bool {
            conn.query_row("SELECT stamp IS NOT NULL FROM files", [], |r| r.get(0)).unwrap()
        };
        // The tail ends inside a character: it is still being written.
        assert_eq!((live(), live(), stamped()), ((1, 1), (0, 1), false));
        // Complete now: read once, and only it.
        body = format!("{}{second}", user("first entry")).into_bytes();
        fs::write(&path, &body).unwrap();
        assert_eq!((live(), live(), stamped()), ((1, 2), (0, 2), true));
        // A damaged line that is complete stays damaged: the cursor passes it.
        body.extend(cut(&second));
        body.push(b'\n');
        fs::write(&path, &body).unwrap();
        assert_eq!((live(), stamped()), ((0, 3), true));
        body.extend(user("third entry").bytes());
        fs::write(&path, &body).unwrap();
        assert_eq!((live(), live()), ((1, 4), (0, 4)));
        assert_eq!(count(&conn), 3);
        // The full pass finds the same messages.
        assert_eq!(index(&cfg, &json!({"force":true})).unwrap()["indexed"], 1);
        assert_eq!(count(&conn), 3);
    }
    #[test]
    fn files_removed_or_truncated_during_a_run_do_not_stop_it() {
        let (_temp, cfg) = fixture();
        let dir = cfg.projects.join("fixture");
        fs::create_dir_all(&dir).unwrap();
        let names = ["a", "b", "c"].map(|name| dir.join(format!("{name}.jsonl")));
        for path in &names {
            fs::write(path, user("zeppelin")).unwrap();
        }
        // All are listed; the first one is open when all are deleted.
        let gone = names.clone();
        AFTER_FIRST_READ.set(Some(Box::new(move || gone.iter().for_each(|p| fs::remove_file(p).unwrap()))));
        let done = index(&cfg, &json!({})).unwrap();
        assert_eq!((&done["indexed"], &done["refused"]), (&json!(1), &json!(0)));
        // A transcript cut while it is read: what was indexed before stays.
        let path = &names[0];
        let long = user(&"word ".repeat(900)).repeat(40);
        fs::write(path, user("zeppelin before") + &long).unwrap();
        assert_eq!(index(&cfg, &json!({})).unwrap()["indexed"], 1);
        fs::write(path, user("replaced") + &long + &long).unwrap();
        let cut = path.clone();
        AFTER_FIRST_READ.set(Some(Box::new(move || fs::write(cut, user("short")).unwrap())));
        let done = index(&cfg, &json!({})).unwrap();
        assert_eq!((&done["indexed"], &done["refused"]), (&json!(0), &json!(1)));
        assert_eq!(done["refused_files"][0]["reason"], "changed");
        let found = |query: &str| {
            search(&cfg, &json!({"cwd":"/fixture","query":query})).unwrap().as_array().unwrap().len()
        };
        assert_eq!((found("zeppelin"), found("replaced"), found("short")), (1, 0, 0));
        assert_eq!(index(&cfg, &json!({})).unwrap()["indexed"], 1);
        assert_eq!((found("zeppelin"), found("short")), (0, 1));
    }
    #[test]
    fn an_error_of_the_database_ends_the_run_and_keeps_the_old_index() {
        let (_temp, cfg) = fixture();
        let dir = cfg.projects.join("fixture");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("a.jsonl"), user("zeppelin")).unwrap();
        index(&cfg, &json!({})).unwrap();
        let conn = store::connect(&cfg).unwrap();
        conn.execute_batch(
            "CREATE TRIGGER full BEFORE INSERT ON sessions WHEN new.session_id='b'
             BEGIN SELECT RAISE(FAIL,'database or disk is full'); END",
        )
        .unwrap();
        for name in ["a", "b", "c"] {
            fs::write(dir.join(format!("{name}.jsonl")), user("dirigible now")).unwrap();
        }
        assert_eq!(index(&cfg, &json!({})), Err(Error::Unavailable));
        let content: String = conn.query_row("SELECT content FROM msg", [], |r| r.get(0)).unwrap();
        assert_eq!(content, "zeppelin");
        conn.execute_batch("DROP TRIGGER full").unwrap();
        assert_eq!(index(&cfg, &json!({})).unwrap()["indexed"], 3);
    }
    #[test]
    fn a_file_is_written_whole_or_not_at_all() {
        let (_temp, cfg) = fixture();
        let conn = store::connect(&cfg).unwrap();
        conn.execute_batch("BEGIN IMMEDIATE").unwrap();
        let write = |sid: &str, end: Result<()>| {
            contained(&conn, || {
                mark_internal_reviewed(&conn, sid, "fixture")?;
                end
            })
        };
        assert_eq!(write("sound", Ok(())), Ok(Ok(())));
        assert_eq!(write("too large", Err(Error::TooLarge)), Ok(Err(Error::TooLarge)));
        assert_eq!(write("full disk", Err(Error::Unavailable)), Err(Error::Unavailable));
        assert_eq!(write("locked", Err(Error::Timeout)), Err(Error::Timeout));
        conn.execute_batch("ROLLBACK TO index_file; COMMIT").unwrap();
        let kept: String = conn
            .query_row("SELECT group_concat(session_id) FROM reviewed", [], |r| r.get(0))
            .unwrap();
        assert!(kept.contains("sound") && !kept.contains("too large"), "{kept}");
    }
    #[test]
    fn refused_content_is_judged_again_only_when_the_file_changes() {
        let (_temp, cfg) = fixture();
        let dir = cfg.projects.join("fixture");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("bad.jsonl");
        fs::write(&path, b"\xff\n").unwrap();
        let reasons = |force: bool| {
            let done = index(&cfg, &json!({"force":force})).unwrap();
            done["refused_files"][0]["reason"].as_str().map(str::to_owned)
        };
        assert_eq!(reasons(false).as_deref(), Some("bad_content"));
        // Only a pass that reads the file again would notice this.
        let conn = store::connect(&cfg).unwrap();
        conn.execute("UPDATE index_refused SET reason='as judged'", []).unwrap();
        assert_eq!(reasons(false).as_deref(), Some("as judged"));
        assert_eq!(reasons(true).as_deref(), Some("bad_content"));
        fs::write(&path, user("sound again")).unwrap();
        assert_eq!(reasons(false), None);
        assert_eq!(count(&conn), 1);
    }
    #[cfg(unix)]
    #[test]
    fn threads_of_a_folder_that_cannot_be_listed_stay_with_doxa() {
        use std::os::unix::fs::PermissionsExt;
        if unsafe { libc::geteuid() } == 0 {
            return;
        }
        let (_temp, cfg) = fixture();
        let dir = cfg.projects.join("fixture");
        fs::create_dir_all(&dir).unwrap();
        fs::create_dir_all(&cfg.codex_sessions).unwrap();
        fs::write(dir.join("doxa.codex.json"), json!({"thread_id":"owned"}).to_string()).unwrap();
        let meta = json!({"type":"session_meta","payload":{"id":"owned","cwd":"/w"}});
        let row = json!({"type":"response_item","timestamp":"now","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"said in DOXA"}]}});
        fs::write(cfg.codex_sessions.join("r.jsonl"), format!("{meta}\n{row}\n")).unwrap();
        assert_eq!(index(&cfg, &json!({})).unwrap()["indexed"], 0);
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o000)).unwrap();
        let done = index(&cfg, &json!({})).unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!((&done["indexed"], &done["refused"]), (&json!(0), &json!(1)));
        fs::remove_file(dir.join("doxa.codex.json")).unwrap();
        assert_eq!(index(&cfg, &json!({})).unwrap()["indexed"], 1);
    }
    #[test]
    fn a_damaged_antigravity_step_costs_only_itself_and_a_cut_one_waits() {
        let (temp, cfg) = fixture();
        let path = temp.path().join("transcript.jsonl");
        let step = |text: &str| {
            format!("{}\n", json!({"step_index":0,"type":"USER_INPUT","source":"USER_EXPLICIT","status":"DONE","created_at":"now","content":text}))
        };
        let read = |body: &[u8]| {
            fs::write(&path, body).unwrap();
            let done = index_antigravity(&cfg, &path, temp.path(), "sid");
            (done, count(&store::connect(&cfg).unwrap()))
        };
        let mut body = step("first").into_bytes();
        body.extend(b"\xc3\n\n");
        body.extend(step("second").bytes());
        assert_eq!(read(&body), (Ok(()), 2));
        body.extend(cut(&step("third für")));
        assert_eq!(read(&body), (Err(Error::Changed), 2));
        let reviewed = crate::review::Source::Antigravity.parse(&open_regular(&path).unwrap(), body.len() as u64);
        assert_eq!(reviewed.unwrap().len(), 2);
    }
    /// The signed operation is a little longer than its payload, so a session
    /// can fit the frame alone and not once it is signed.
    #[test]
    fn a_session_that_fits_a_sync_frame_only_unsigned_stays_indexed() {
        let (_temp, mut cfg) = fixture();
        cfg.sync.key = Some("owned-fixture-key".into());
        let dir = cfg.projects.join("fixture");
        fs::create_dir_all(&dir).unwrap();
        // Messages of exactly this many characters that nothing trims.
        let text = |n: usize| "word ".repeat(n / 5 + 1)[..n - 1].to_owned() + "s";
        let size = |lengths: &[usize]| {
            let rows: Vec<_> = lengths
                .iter()
                .map(|n| json!({"ts":"2026-09-27T00:00:00Z","role":"user","content":text(*n)}))
                .collect();
            serde_json::to_vec(&json!({"session_id":"edge","rows":rows})).unwrap().len()
        };
        let mut lengths = vec![3000];
        while crate::MAX_FRAME_BYTES - size(&lengths) > 3500 {
            lengths.push(3000);
        }
        for i in 0..4 {
            lengths[i] += (crate::MAX_FRAME_BYTES - size(&lengths)).min(900);
        }
        assert_eq!(size(&lengths), crate::MAX_FRAME_BYTES);
        let body: String = lengths.iter().map(|n| user(&text(*n))).collect();
        fs::write(dir.join("edge.jsonl"), body).unwrap();
        fs::write(dir.join("small.jsonl"), user("plain work message")).unwrap();
        let done = index(&cfg, &json!({"force":true})).unwrap();
        assert_eq!((&done["indexed"], &done["refused"]), (&json!(2), &json!(0)));
    }
    /// A repository with a subfolder and a linked worktree beside it.
    fn repository(base: &Path) -> (PathBuf, PathBuf, PathBuf) {
        let (repo, tree) = (base.join("repo"), base.join("tree"));
        let record = repo.join(".git/worktrees/tree");
        for dir in [&record, &repo.join("viz"), &tree] {
            fs::create_dir_all(dir).unwrap();
        }
        fs::write(repo.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
        fs::write(tree.join(".git"), format!("gitdir: {}\n", record.display())).unwrap();
        fs::write(record.join("gitdir"), format!("{}\n", tree.join(".git").display())).unwrap();
        (repo.clone(), repo.join("viz"), tree)
    }
    /// A transcript of `cwd` in `folder`: a prompt and a tool call.
    fn started(cfg: &Config, folder: &str, sid: &str, cwd: &Path, text: &str) -> PathBuf {
        let dir = cfg.projects.join(folder);
        fs::create_dir_all(&dir).unwrap();
        let row = |kind: &str, content: Value| {
            format!("{}\n", json!({"type":kind,"cwd":cwd,"timestamp":"2026-12-20T00:00:00Z","message":{"content":content}}))
        };
        let call = json!([{"type":"tool_use","id":format!("call-{sid}"),"name":"Bash","input":{"command":"make all"}}]);
        let path = dir.join(format!("{sid}.jsonl"));
        fs::write(&path, row("user", json!(text)) + &row("assistant", call)).unwrap();
        path
    }
    /// The project each session has, which its messages and calls must share.
    fn projects(conn: &Connection) -> BTreeMap<String, String> {
        let mut query = conn
            .prepare(
                "SELECT s.session_id,s.project,(SELECT group_concat(DISTINCT project) FROM msg WHERE session_id=s.session_id),
                 (SELECT group_concat(DISTINCT project) FROM tool_actions WHERE session_id=s.session_id) FROM sessions s",
            )
            .unwrap();
        let rows = query.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).unwrap();
        rows.map(|row| {
            let (sid, session, messages, calls): (String, String, String, String) = row.unwrap();
            assert_eq!((&messages, &calls), (&session, &session), "{sid}");
            (sid, session)
        })
        .collect()
    }
    #[test]
    fn a_session_belongs_to_the_project_it_was_started_in() {
        let (temp, cfg) = fixture();
        let (repo, viz, tree) = repository(&temp.path().canonicalize().unwrap());
        let slug = config::project_slug(&repo);
        let folder = |cwd: &Path| config::checkout_slug(cwd);
        started(&cfg, &folder(&repo), "root", &repo, "the deploy failed once");
        started(&cfg, &folder(&viz), "viz", &viz, "the gateway deploy needs flag seven");
        started(&cfg, &folder(&tree), "tree", &tree, "in a worktree");
        // DOXA names the folder after the project, wherever the session runs.
        let elsewhere = temp.path().join("gone/checkout");
        started(&cfg, "of-doxa", "doxa", &elsewhere, "a session of DOXA");
        index(&cfg, &json!({})).unwrap();
        let conn = store::connect(&cfg).unwrap();
        let expected = |doxa: &str| {
            let all = [("doxa", doxa), ("root", &slug), ("tree", &slug), ("viz", &slug)];
            all.map(|(sid, project)| (sid.to_owned(), project.to_owned())).into_iter().collect::<BTreeMap<_, _>>()
        };
        assert_eq!(projects(&conn), expected("of-doxa"));
        // The message with all the words comes before one with a single word.
        let request = json!({"cwd":repo,"query":"gateway deploy flag"});
        let found = crate::standalone_ops::search(&cfg, &request).unwrap();
        assert_eq!((&found[0]["session_id"], &found[0]["project"]), (&json!("viz"), &json!(slug)));
        // Who opens the transcript of a hit needs the folder it lies in.
        assert_eq!(search(&cfg, &request).unwrap()[0]["project"], json!(folder(&viz)));

        // Nothing but the store knows what a removed worktree belonged to.
        fs::remove_dir_all(&tree).unwrap();
        index(&cfg, &json!({"force":true})).unwrap();
        assert_eq!(projects(&conn), expected("of-doxa"));
        // The live pass files a new session and more of a known one alike.
        for (cwd, sid) in [(&viz, "viz"), (&viz, "live")] {
            let path = started(&cfg, &folder(cwd), sid, cwd, "first");
            let mut file = OpenOptions::new().append(true).open(&path).unwrap();
            index_live_fd(&cfg, &conn, &open_regular(&path).unwrap(), &path).unwrap();
            file.write_all(user("more of it").as_bytes()).unwrap();
            index_live_fd(&cfg, &conn, &open_regular(&path).unwrap(), &path).unwrap();
            assert_eq!(projects(&conn)[sid], slug);
        }
    }
    #[test]
    fn sessions_filed_by_an_earlier_build_are_corrected_once() {
        let (temp, cfg) = fixture();
        let (repo, viz, tree) = repository(&temp.path().canonicalize().unwrap());
        let slug = config::project_slug(&repo);
        for (sid, cwd) in [("viz", &viz), ("tree", &tree), ("moved", &temp.path().join("old/checkout"))] {
            started(&cfg, &config::checkout_slug(cwd), sid, cwd, &format!("zeppelin {sid}"));
        }
        index(&cfg, &json!({})).unwrap();
        let conn = store::connect(&cfg).unwrap();
        let file = |sid: &str, project: &str| {
            for table in ["sessions", "msg", "tool_actions"] {
                conn.execute(&format!("UPDATE {table} SET project=? WHERE session_id=?"), [project, sid]).unwrap();
            }
        };
        file("viz", &config::checkout_slug(&viz));
        file("tree", &config::checkout_slug(&tree));
        // `lore project move` put this one somewhere else.
        file("moved", "new-checkout");
        conn.execute("DELETE FROM index_state WHERE key='sessions_by_project'", []).unwrap();
        // No transcript is read for it.
        assert_eq!(index(&cfg, &json!({})).unwrap()["skipped"], 3);
        let corrected = [("moved", "new-checkout"), ("tree", &slug), ("viz", &slug)];
        let corrected: BTreeMap<_, _> = corrected.map(|(s, p)| (s.to_owned(), p.to_owned())).into_iter().collect();
        assert_eq!(projects(&conn), corrected);
        conn.execute("INSERT INTO msg(msg) VALUES('integrity-check')", []).unwrap();
        let of_project = "SELECT count(*) FROM msg WHERE msg MATCH 'zeppelin' AND project=?";
        assert_eq!(conn.query_row(of_project, [&slug], |r| r.get::<_, i64>(0)).unwrap(), 2);
        // Once: what is filed otherwise after that is somebody's decision.
        file("viz", &config::checkout_slug(&viz));
        index(&cfg, &json!({})).unwrap();
        assert_eq!(projects(&conn)["viz"], config::checkout_slug(&viz));
        // Reading a session again leaves a moved one where it was moved to.
        index(&cfg, &json!({"force":true})).unwrap();
        assert_eq!(projects(&conn), corrected);
    }
    #[test]
    fn a_live_transcript_is_read_before_the_store_is_locked() {
        let (_temp, cfg) = fixture();
        let dir = cfg.projects.join("fixture");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("owned.jsonl");
        fs::write(&path, user("zeppelin")).unwrap();
        let conn = store::connect(&cfg).unwrap();
        // Another process indexes the same transcript in the meantime.
        let (other, at) = (cfg.clone(), path.clone());
        AFTER_FIRST_READ.set(Some(Box::new(move || {
            let conn = store::connect(&other).unwrap();
            conn.busy_timeout(std::time::Duration::ZERO).unwrap();
            index_live_fd(&other, &conn, &open_regular(&at).unwrap(), &at).unwrap();
        })));
        assert_eq!(index_live_fd(&cfg, &conn, &open_regular(&path).unwrap(), &path), Ok((0, 1)));
        assert_eq!(count(&conn), 1);
    }
    #[test]
    fn a_batch_lets_others_write_before_it_is_through() {
        let (_temp, cfg) = fixture();
        let dir = cfg.projects.join("fixture");
        fs::create_dir_all(&dir).unwrap();
        let mut conn = store::connect(&cfg).unwrap();
        let mut batch = Batch {
            cfg: &cfg,
            force: false,
            files: VecDeque::new(),
            judged: Vec::new(),
            bytes: 0,
            locked: std::time::Duration::ZERO,
            since: std::time::Instant::now(),
            indexed: 0,
            skipped: 0,
        };
        for name in ["a", "b", "c"] {
            let path = dir.join(format!("{name}.jsonl"));
            fs::write(&path, user("zeppelin")).unwrap();
            let file = open_regular(&path).unwrap();
            let holds = Holds::Session(name.into(), "fixture".into(), parse_transcript_actions_fd(&file, false).unwrap());
            batch.files.push_back((path, file.metadata().unwrap(), None, holds));
        }
        batch.write_some(&mut conn, &mut Refused::default()).unwrap();
        assert_eq!((batch.files.len(), count(&conn), conn.is_autocommit()), (2, 1, true));
        batch.write(&mut conn, &mut Refused::default()).unwrap();
        assert_eq!((batch.indexed, count(&conn)), (3, 3));
    }
    #[test]
    fn other_writers_get_their_turn_while_transcripts_are_read() {
        let (_temp, mut cfg) = fixture();
        cfg.sync.enabled = false;
        const FILES: i64 = 60;
        let folder = cfg.projects.join("fixture");
        fs::create_dir_all(&folder).unwrap();
        for n in 0..FILES {
            fs::write(folder.join(format!("s{n:02}.jsonl")), user("a sentence ").repeat(400)).unwrap();
        }
        let last = folder.join("s59.jsonl").to_string_lossy().into_owned();
        store::connect(&cfg).unwrap();
        let halfway = std::thread::scope(|scope| {
            let indexing = scope.spawn(|| run(&cfg, false).unwrap());
            let mut conn = store::connect(&cfg).unwrap();
            conn.busy_timeout(std::time::Duration::ZERO).unwrap();
            let mut halfway = false;
            while !halfway && !indexing.is_finished() {
                let Ok(tx) = conn.transaction_with_behavior(TransactionBehavior::Immediate) else {
                    continue;
                };
                let done: i64 = tx.query_row("SELECT count(*) FROM files", [], |r| r.get(0)).unwrap();
                if done > 0 && done < FILES - 1 {
                    // As a session does that indexes itself meanwhile.
                    tx.execute("INSERT INTO files(path,stamp,lines_indexed) VALUES(?,'live',7)", [&last]).unwrap();
                    tx.commit().unwrap();
                    halfway = true;
                }
            }
            indexing.join().unwrap();
            halfway
        });
        assert!(halfway, "nothing else could write until the last file was read");
        let conn = store::connect(&cfg).unwrap();
        let newer: (String, i64) = conn
            .query_row("SELECT stamp,lines_indexed FROM files WHERE path=?", [&last], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .unwrap();
        assert_eq!(newer, ("live".into(), 7));
        assert_eq!(count(&conn), 59 * 400);
    }
}
