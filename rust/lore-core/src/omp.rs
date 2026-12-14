//! oh-my-pi (`omp`) session files.
//!
//! omp writes each session to `<sessions>/<cwd bucket>/<time>_<id>.jsonl`. A
//! Task subagent's session lies one folder deeper, inside its parent's, next
//! to the parent's artifacts. A file may begin with a fixed-width title slot
//! that omp rewrites in place; the `session` header follows with the session
//! id and working directory. Every later line is an entry, and `message`
//! entries hold the conversation: user and assistant text, the assistant's
//! `toolCall` blocks, and one `toolResult` message per call.
use crate::{
    config::{self, Config},
    index::{self, Message, Metadata},
    scrub,
    tool_actions::{self, Extracted},
    Error, Result,
};
use serde_json::Value;
use std::{
    fs::{self, File},
    io::{BufRead, BufReader, Read},
    path::{Component, Path, PathBuf},
};

const MAX_MESSAGES: usize = 20000;
const HEADER_LINES: usize = 4;
const HEADER_BYTES: u64 = 64 * 1024;

/// A session as its first lines describe it.
#[derive(Debug, Default)]
pub(crate) struct Header {
    pub id: Option<String>,
    pub cwd: Option<String>,
    pub title: Option<String>,
    pub timestamp: Option<String>,
    /// A Task subagent, a `/tan` background copy or a collab guest's replica:
    /// sessions that are not the user's own conversation.
    pub internal: bool,
    /// The last entry a rewind, edit or retry kept from its parent session.
    /// Those entries are the parent's and were indexed and reviewed there.
    pub inherited_until: Option<String>,
    seen: bool,
}

impl Header {
    /// Read a title slot or the session header. Returns whether `v` was one.
    pub(crate) fn read(&mut self, v: &Value) -> bool {
        match v["type"].as_str() {
            Some("title") => {
                if let Some(title) = text(&v["title"], 4096) {
                    self.title = Some(title);
                }
                true
            }
            Some("session") if !self.seen => {
                self.seen = true;
                self.id = text(&v["id"], 128);
                self.cwd = text(&v["cwd"], 4096);
                self.timestamp = text(&v["timestamp"], 128);
                if self.title.is_none() {
                    self.title = text(&v["title"], 4096);
                }
                self.internal =
                    matches!(v["forkTrigger"].as_str(), Some("task" | "tan" | "collab"));
                self.inherited_until = text(&v["forkedAt"], 128);
                true
            }
            Some("session") => true,
            _ => false,
        }
    }
    /// Whether `v` is the last inherited entry: everything up to here is the
    /// parent's.
    pub(crate) fn ends_inheritance(&self, v: &Value) -> bool {
        self.inherited_until
            .as_deref()
            .is_some_and(|id| v["id"].as_str() == Some(id))
    }
}

fn text(v: &Value, cap: usize) -> Option<String> {
    v.as_str()
        .filter(|s| !s.is_empty() && s.len() <= cap && !s.contains('\0'))
        .map(str::to_owned)
}

/// The user or assistant text of one `message` entry. Messages omp injected
/// itself (`synthetic`, or started by the agent) are not the user's words.
/// LORE's own snapshot is a `custom_message` entry and never matches.
pub(crate) fn message(v: &Value) -> Option<(&'static str, String)> {
    if v["type"] != "message" {
        return None;
    }
    let m = &v["message"];
    let role = match m["role"].as_str()? {
        "user" if m["synthetic"] != true && m["attribution"] != "agent" => "user",
        "assistant" => "assistant",
        _ => return None,
    };
    let text = index::extract_text(&m["content"]);
    (!text.is_empty()).then_some((role, text))
}

/// Whether `path` is a main session file below the configured sessions root:
/// `<root>/<bucket>/<name>.jsonl`, nothing deeper.
pub(crate) fn transcript(cfg: &Config, path: &Path) -> bool {
    let Ok(rest) = path.strip_prefix(&cfg.omp_sessions) else {
        return false;
    };
    let parts: Vec<_> = rest.components().collect();
    path.is_absolute()
        && parts.len() == 2
        && parts.iter().all(|c| matches!(c, Component::Normal(_)))
        && rest
            .file_name()
            .and_then(|s| s.to_str())
            .is_some_and(|name| name.ends_with(".jsonl"))
}

/// Every main session file. A symlinked root or bucket is left out rather than
/// followed somewhere else.
pub(crate) fn session_files(cfg: &Config) -> Result<Vec<PathBuf>> {
    let root = &cfg.omp_sessions;
    let mut found = Vec::new();
    match fs::symlink_metadata(root) {
        Ok(st) if st.is_dir() => {}
        _ => return Ok(found),
    }
    for bucket in fs::read_dir(root)? {
        let bucket = bucket?;
        if !bucket.file_type()?.is_dir() {
            continue;
        }
        for entry in fs::read_dir(bucket.path())? {
            let entry = entry?;
            if entry.file_type()?.is_file()
                && entry.file_name().to_string_lossy().ends_with(".jsonl")
            {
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

/// The header of one session file, from its first lines only.
pub(crate) fn header(path: &Path) -> Result<Header> {
    let file = crate::files::open_regular(path, 256 * 1024 * 1024)?;
    let mut header = Header::default();
    for line in BufReader::new(file.take(HEADER_BYTES))
        .lines()
        .take(HEADER_LINES)
    {
        let Ok(line) = line else { break };
        if let Ok(v) = serde_json::from_str::<Value>(&line) {
            header.read(&v);
        }
        if header.seen {
            break;
        }
    }
    Ok(header)
}

/// The working directory and path of every session a review may read: main
/// sessions with a header, not internal ones.
pub(crate) fn sessions(cfg: &Config) -> Result<Vec<(PathBuf, PathBuf)>> {
    let mut found = Vec::new();
    for path in session_files(cfg)? {
        let Ok(header) = header(&path) else { continue };
        if let (Some(id), Some(cwd), false) = (&header.id, &header.cwd, header.internal) {
            if config::valid_id(id) && Path::new(cwd).is_absolute() {
                found.push((PathBuf::from(cwd), path));
            }
        }
    }
    Ok(found)
}

/// Messages for the index, and each tool call with the place of its result.
/// A line that is not JSON, such as the last one while omp writes it, is
/// skipped. A rewind, edit or retry starts with entries copied from its
/// parent; those are left to the parent's index.
pub(crate) fn parse_fd(
    file: &File,
    want_actions: bool,
) -> Result<(Metadata, Vec<Message>, Extracted)> {
    let size = file.metadata()?.len();
    let mut head = Header::default();
    let mut rows: Vec<Message> = Vec::new();
    let mut actions = Extracted::default();
    let mut offset = 0u64;
    let mut users = 0usize;
    index::lines(file, size, |number, raw, _| {
        let at = offset;
        offset += raw.len() as u64;
        let Ok(v) = serde_json::from_str::<Value>(raw) else {
            return Ok(());
        };
        if head.read(&v) || head.internal {
            return Ok(());
        }
        if let Some((role, text)) = message(&v) {
            if role == "user" {
                if users == 0 && index::internal_prompt(&text) {
                    head.internal = true;
                    rows.clear();
                    actions = Extracted::default();
                    return Ok(());
                }
                users += 1;
            }
            rows.push(Message {
                ts: scrub::scrub(&text_or_empty(&v["timestamp"]))?,
                role: role.into(),
                content: crate::beliefs::crop(&scrub::scrub(&text)?, 4000),
            });
            if rows.len() > MAX_MESSAGES {
                return Err(Error::TooLarge);
            }
        }
        if want_actions {
            tool_actions::extract_omp(&mut actions, &v, raw, number, at);
        }
        if head.ends_inheritance(&v) {
            rows.clear();
            actions = Extracted::default();
        }
        Ok(())
    })?;
    let meta = Metadata {
        cwd: head.cwd.as_deref().map(scrub::scrub).transpose()?,
        title: head.title.as_deref().map(scrub::scrub).transpose()?,
        first_ts: rows.first().map(|m| m.ts.clone()).or(head
            .timestamp
            .as_deref()
            .map(scrub::scrub)
            .transpose()?),
        last_ts: rows.last().map(|m| m.ts.clone()),
        session_id: head.id.clone(),
        internal: head.internal,
        engine: "omp".into(),
    };
    if meta.internal {
        rows.clear();
        actions = Extracted::default();
    }
    Ok((meta, rows, actions))
}

fn text_or_empty(v: &Value) -> String {
    text(v, 128).unwrap_or_default()
}

/// The hash of a session file's first `size` bytes, without a leading title
/// slot. omp rewrites the slot in place when the title changes; the rest of
/// the file only grows. A review watermark compares this hash, so a new
/// title does not make the whole session new again.
pub(crate) fn body_hash(file: &File, size: u64) -> Result<String> {
    use sha2::Digest;
    use std::os::unix::fs::FileExt;
    let mut first = vec![0u8; 4096.min(size as usize)];
    let n = file.read_at(&mut first, 0)?;
    first.truncate(n);
    let skip = first
        .iter()
        .position(|b| *b == b'\n')
        .filter(|end| {
            serde_json::from_slice::<Value>(&first[..*end]).is_ok_and(|v| v["type"] == "title")
        })
        .map_or(0, |end| end as u64 + 1);
    let mut digest = sha2::Sha256::new();
    digest.update(b"omp-body:");
    let mut offset = skip;
    let mut buffer = [0u8; 32768];
    while offset < size {
        let limit = ((size - offset) as usize).min(buffer.len());
        let n = file.read_at(&mut buffer[..limit], offset)?;
        if n == 0 {
            return Err(Error::Changed);
        }
        digest.update(&buffer[..n]);
        offset += n as u64;
    }
    Ok(format!("{:x}", digest.finalize()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::Write;

    const ID: &str = "01a27236-9248-7470-8f49-8a1a04f62f81";

    fn entry(id: &str, message: Value) -> Value {
        json!({"type":"message","id":id,"parentId":null,"timestamp":format!("2026-12-14T01:00:0{}Z", id.len()),"message":message})
    }
    fn user(id: &str, text: &str) -> Value {
        entry(
            id,
            json!({"role":"user","content":[{"type":"text","text":text}],"attribution":"user"}),
        )
    }
    fn write(dir: &Path, rows: &[Value]) -> File {
        let path = dir.join("session.jsonl");
        let raw = rows
            .iter()
            .map(|row| format!("{row}\n"))
            .collect::<String>();
        fs::write(&path, raw).unwrap();
        File::open(path).unwrap()
    }
    fn header(extra: Value) -> Value {
        let mut header = json!({"type":"session","version":3,"id":ID,"timestamp":"2026-12-14T01:00:00Z","cwd":"/owned/project"});
        header
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        header
    }

    /// Entry shapes as omp 19.6.0 writes them.
    #[test]
    fn a_session_indexes_the_user_s_words_and_the_answers_only() {
        let dir = tempfile::tempdir().unwrap();
        let file = write(
            dir.path(),
            &[
                json!({"type":"title","v":1,"title":"Owned title","updatedAt":"t","pad":"  "}),
                header(json!({})),
                json!({"type":"model_change","id":"m","parentId":null,"timestamp":"t","model":"fake/fake-model"}),
                json!({"type":"custom_message","customType":"lore","content":"LORE MEMORY snapshot","display":false,"id":"c","parentId":null,"timestamp":"t"}),
                user("u1", "the first prompt"),
                entry(
                    "s1",
                    json!({"role":"user","synthetic":true,"content":"Continue."}),
                ),
                entry(
                    "g1",
                    json!({"role":"user","attribution":"agent","content":[{"type":"text","text":"a reminder omp queued"}]}),
                ),
                entry(
                    "a1",
                    json!({"role":"assistant","content":[{"type":"thinking","thinking":"hidden"},{"type":"text","text":"the answer"}]}),
                ),
                json!("not an entry"),
            ],
        );
        let (meta, rows, _) = parse_fd(&file, true).unwrap();
        assert_eq!(meta.session_id.as_deref(), Some(ID));
        assert_eq!(meta.cwd.as_deref(), Some("/owned/project"));
        assert_eq!(meta.title.as_deref(), Some("Owned title"));
        assert_eq!(meta.engine, "omp");
        assert!(!meta.internal);
        let rows: Vec<_> = rows
            .iter()
            .map(|m| (m.role.as_str(), m.content.as_str()))
            .collect();
        assert_eq!(
            rows,
            [("user", "the first prompt"), ("assistant", "the answer")]
        );
    }

    #[test]
    fn a_rewind_leaves_the_parent_s_entries_to_the_parent() {
        let dir = tempfile::tempdir().unwrap();
        let file = write(
            dir.path(),
            &[
                header(
                    json!({"parentSession":"/owned/parent.jsonl","forkTrigger":"rewind","forkedAt":"u2"}),
                ),
                user("u1", "inherited one"),
                user("u2", "inherited two"),
                user("u3", "the new prompt"),
            ],
        );
        let (_, rows, _) = parse_fd(&file, true).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].content, "the new prompt");
    }

    #[test]
    fn subagent_and_background_copies_are_internal() {
        let dir = tempfile::tempdir().unwrap();
        for trigger in ["task", "tan", "collab"] {
            let file = write(
                dir.path(),
                &[
                    header(json!({"forkTrigger":trigger})),
                    user("u1", "a subagent's prompt"),
                ],
            );
            let (meta, rows, actions) = parse_fd(&file, true).unwrap();
            assert!(
                meta.internal && rows.is_empty() && actions.calls().next().is_none(),
                "{trigger}"
            );
        }
    }

    #[test]
    fn a_new_title_leaves_the_body_hash_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("session.jsonl");
        let slot = |title: &str| {
            let line = json!({"type":"title","v":1,"title":title,"pad":""}).to_string();
            line.replace(
                "\"pad\":\"\"",
                &format!("\"pad\":\"{}\"", " ".repeat(120 - line.len())),
            )
        };
        let body = format!("{}\n{}\n", header(json!({})), user("u1", "prompt"));
        fs::write(&path, format!("{}\n{body}", slot(""))).unwrap();
        let size = fs::metadata(&path).unwrap().len();
        let before = body_hash(&File::open(&path).unwrap(), size).unwrap();
        fs::write(&path, format!("{}\n{body}", slot("Renamed"))).unwrap();
        assert_eq!(fs::metadata(&path).unwrap().len(), size);
        assert_eq!(
            body_hash(&File::open(&path).unwrap(), size).unwrap(),
            before
        );
        let mut file = fs::OpenOptions::new().append(true).open(&path).unwrap();
        writeln!(file, "{}", user("u2", "more")).unwrap();
        assert_eq!(
            body_hash(&File::open(&path).unwrap(), size).unwrap(),
            before
        );
        fs::write(
            &path,
            format!("{}\n{}", slot(""), body.replace("prompt", "PROMPT")),
        )
        .unwrap();
        assert_ne!(
            body_hash(&File::open(&path).unwrap(), size).unwrap(),
            before
        );
    }

    #[test]
    fn only_main_sessions_below_the_root_are_transcripts() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = Config::for_root(dir.path().join("lore"));
        cfg.omp_sessions = dir.path().join("sessions");
        let main = cfg
            .omp_sessions
            .join("--owned--")
            .join(format!("2026-12-14T01-00-00-000Z_{ID}.jsonl"));
        assert!(transcript(&cfg, &main));
        for path in [
            main.with_extension("").join("0-Task.jsonl"),
            cfg.omp_sessions.join("loose.jsonl"),
            cfg.omp_sessions.join("--owned--/../--other--/x.jsonl"),
            cfg.omp_sessions.join("--owned--/notes.md"),
            dir.path().join("elsewhere/--owned--/x.jsonl"),
        ] {
            assert!(!transcript(&cfg, &path), "{path:?}");
        }
    }
}
