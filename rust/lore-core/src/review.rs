//! Reviewer jobs freeze caller identity and exact descriptor bytes. Model
//! output can propose data; it cannot select its authority or source session.
use crate::{
    config::{self, Config},
    gate::{self, Authority},
    index::{self, Message},
    memory::{self, Scope},
    pending, skills, Error, Result,
};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior};
use serde_json::{json, Value};
#[cfg(unix)]
use std::os::{
    fd::{AsRawFd, FromRawFd},
    unix::{
        ffi::OsStrExt,
        fs::{FileExt, MetadataExt},
    },
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::{BufRead, BufReader, Read},
    path::{Path, PathBuf},
};
include!("review_prompt.rs");
const SOURCE_CAP: usize = 256 * 1024 * 1024;
const LINE_CAP: usize = 8 * 1024 * 1024;
fn crop(text: &str, count: usize) -> String {
    text.chars().take(count).collect()
}

fn bound_env(name: &str, default: usize, max: usize) -> Result<usize> {
    std::env::var(name)
        .ok()
        .map_or(Some(default), |value| value.trim().parse().ok())
        .filter(|value| *value <= max)
        .ok_or(Error::InvalidRequest)
}
fn require_derived(authority: &Authority) -> Result<()> {
    if matches!(authority, Authority::Derived { .. }) {
        Ok(())
    } else {
        Err(Error::Untrusted)
    }
}
pub(crate) fn threshold() -> Result<f64> {
    std::env::var("LORE_DUP_CONTAINMENT")
        .ok()
        .filter(|value| !value.is_empty())
        .map_or(Some(0.60), |value| value.parse::<f64>().ok())
        .filter(|value| value.is_finite() && (0.0..=1.0).contains(value))
        .ok_or(Error::InvalidRequest)
}
fn scalar(value: &Value) -> String {
    value.as_str().map(str::to_owned).unwrap_or_else(|| {
        if value.is_null() {
            String::new()
        } else {
            value.to_string()
        }
    })
}
fn safe_line(value: &Value, cap: usize) -> Result<String> {
    Ok(crop(
        &gate::one_line(&crate::scrub::scrub(&scalar(value))?),
        cap,
    ))
}
#[derive(Debug)]
struct SourceProof {
    path: PathBuf,
    hash: String,
    inode: u64,
    device: u64,
    size: u64,
    ctime: i64,
    ctime_nsec: i64,
}
#[derive(Debug)]
pub struct ReviewJob {
    prompt: String,
    project: String,
    session_id: String,
    cwd: PathBuf,
    authority: Authority,
    source: SourceProof,
    /// The caller proved the whole transcript and relies on that proof, as DOXA
    /// does before it compacts. Otherwise the session may keep writing.
    exact_source: bool,
    diagnostic_trace: Option<String>,
    /// Time of the last message under review.
    observed: Option<String>,
}
impl ReviewJob {
    pub fn prompt(&self) -> &str {
        &self.prompt
    }
    pub fn session_id(&self) -> &str {
        &self.session_id
    }
    pub fn to_value(&self) -> Value {
        json!({"prompt":self.prompt,"project":self.project,"session_id":self.session_id,"cwd":self.cwd,"agent":self.authority.agent(),"source_engine":self.authority.engine(),"source":{"path":self.source.path,"sha256":self.source.hash,"inode":self.source.inode,"device":self.source.device,"size":self.source.size,"ctime":self.source.ctime,"ctime_nsec":self.source.ctime_nsec}})
    }
    /// Refuse a transcript whose reviewed bytes changed. A transcript only
    /// grows, so what a running session adds meanwhile is left to the next
    /// review: a review takes a minute or more, and discarding it for one new
    /// line would end every review of an active session.
    pub fn validate_source(&self) -> Result<()> {
        if !self.exact_source {
            return prefix_source(&self.source.path, &self.source).map(|_| ());
        }
        let (file, proof) = open_source(&self.source.path)?;
        let _ = file;
        if proof.hash != self.source.hash
            || proof.inode != self.source.inode
            || proof.device != self.source.device
            || proof.size != self.source.size
            || proof.ctime != self.source.ctime
            || proof.ctime_nsec != self.source.ctime_nsec
        {
            return Err(Error::Changed);
        }
        Ok(())
    }
}
/// The transcript at `path` if it still starts with the bytes in `reviewed`.
fn prefix_source(path: &Path, reviewed: &SourceProof) -> Result<File> {
    let (file, now) = open_source(path)?;
    let grown = now.inode == reviewed.inode
        && now.device == reviewed.device
        && now.size >= reviewed.size
        && (now.hash == reviewed.hash
            || crate::standalone_ops::prefix_hash(&file, reviewed.size)? == reviewed.hash);
    grown.then_some(file).ok_or(Error::Changed)
}

fn open_source(path: &Path) -> Result<(File, SourceProof)> {
    if !path.is_absolute() {
        return Err(Error::UnsafePath);
    }
    #[cfg(not(unix))]
    return Err(Error::Unsupported);
    #[cfg(unix)]
    {
        let mut parent = File::open("/")?;
        let names = path
            .components()
            .filter_map(|component| match component {
                std::path::Component::RootDir | std::path::Component::CurDir => None,
                std::path::Component::Normal(name) => Some(Ok(name)),
                _ => Some(Err(Error::UnsafePath)),
            })
            .collect::<Result<Vec<_>>>()?;
        for (index, name) in names.iter().enumerate() {
            let name = std::ffi::CString::new(name.as_bytes()).map_err(|_| Error::UnsafePath)?;
            let flags = libc::O_RDONLY
                | libc::O_NOFOLLOW
                | libc::O_CLOEXEC
                | if index + 1 == names.len() {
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
        let metadata = parent.metadata()?;
        if !metadata.is_file()
            || metadata.uid() != unsafe { libc::geteuid() }
            || metadata.nlink() != 1
        {
            return Err(Error::UnsafePath);
        }
        if metadata.len() > SOURCE_CAP as u64 {
            return Err(Error::TooLarge);
        }
        let mut hash = sha2::Sha256::new();
        let mut offset = 0;
        let mut buffer = [0u8; 65536];
        use sha2::Digest;
        while offset < metadata.len() {
            let count = (metadata.len() - offset).min(65536) as usize;
            let n = parent.read_at(&mut buffer[..count], offset)?;
            if n == 0 {
                return Err(Error::Changed);
            }
            hash.update(&buffer[..n]);
            offset += n as u64;
        }
        let after = parent.metadata()?;
        if after.ino() != metadata.ino()
            || after.len() != metadata.len()
            || after.ctime() != metadata.ctime()
            || after.ctime_nsec() != metadata.ctime_nsec()
        {
            return Err(Error::Changed);
        }
        Ok((
            parent,
            SourceProof {
                path: path.into(),
                hash: format!("{:x}", hash.finalize()),
                inode: metadata.ino(),
                device: metadata.dev(),
                size: metadata.len(),
                ctime: metadata.ctime(),
                ctime_nsec: metadata.ctime_nsec(),
            },
        ))
    }
}
/// Which transcript format a path holds. The path decides, never the caller:
/// a DOXA session of any engine is written in DOXA's own format.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Source {
    Project,
    Codex,
    Antigravity,
    Omp,
}
impl Source {
    pub(crate) fn of(cfg: &Config, path: &Path) -> Self {
        // Only a configured sessions root may admit its canonical archive sibling.
        let archive = cfg
            .codex_sessions
            .file_name()
            .filter(|name| *name == "sessions")
            .and_then(|_| cfg.codex_sessions.parent())
            .map(|root| root.join("archived_sessions"));
        if path.starts_with(&cfg.codex_sessions)
            || archive.is_some_and(|root| path.starts_with(root))
        {
            Self::Codex
        } else if crate::tool_actions::antigravity_transcript(path) {
            Self::Antigravity
        } else if crate::omp::transcript(cfg, path) {
            Self::Omp
        } else {
            Self::Project
        }
    }
    pub(crate) fn parse(self, file: &File, size: u64) -> Result<Vec<Message>> {
        match self {
            Self::Project => parse_review_fd(file, size, false),
            Self::Codex => parse_review_fd(file, size, true),
            Self::Antigravity => parse_antigravity_fd(file, size),
            Self::Omp => parse_omp_fd(file, size),
        }
    }
    /// What the transcript says about its session. An Antigravity transcript
    /// names none of it.
    pub(crate) fn meta(self, file: &File) -> Result<index::Metadata> {
        Ok(match self {
            Self::Omp => crate::omp::parse_fd(file, false)?.0,
            _ => index::parse_transcript_fd(file, self == Self::Codex)?.0,
        })
    }
}

/// The `T:` and `E:` rows of a call whose transcript record names it directly.
fn call_row(ts: &str, tool: &str, action: &str, id: &str) -> Result<Message> {
    Ok(Message {
        ts: ts.into(),
        role: "tool".into(),
        content: format!(
            "{}: {}{}",
            gate::one_line(&crate::scrub::scrub(tool)?),
            crop(action, 280),
            crate::tool_actions::digest_ref(tool, &json!(id))
        ),
    })
}
fn error_row(ts: &str, text: &str) -> Result<Option<Message>> {
    let content = crop(&gate::one_line(&crate::scrub::scrub(text)?), 280);
    Ok((!content.trim().is_empty()).then(|| Message {
        ts: ts.into(),
        role: "toolerr".into(),
        content,
    }))
}

fn parse_antigravity_fd(file: &File, size: u64) -> Result<Vec<Message>> {
    let mut rows = Vec::new();
    let mut found = crate::tool_actions::Extracted::default();
    let mut state = crate::tool_actions::AntigravityCalls::default();
    let mut failed = BTreeSet::new();
    let mut known = 0;
    index::lines(file, size, |line| {
        let Some((raw, row)) = line.record() else {
            return Ok(());
        };
        let ts = crate::scrub::scrub(row["created_at"].as_str().unwrap_or(""))?;
        if let Some((role, text)) = index::antigravity_message(&row) {
            rows.push(Message {
                ts: ts.clone(),
                role: role.into(),
                content: crop(&crate::scrub::scrub(text)?, 4000),
            });
        }
        crate::tool_actions::extract_antigravity(&mut found, &mut state, &row, raw, line.number, 0);
        let count = found.call_count();
        if count > known {
            known = count;
            if let Some((id, tool, action)) = found.calls().next_back() {
                rows.push(call_row(&ts, tool, action, id)?);
            }
        }
        if let Some((id, Some(true))) = found.last_result() {
            if failed.insert(id.to_owned()) {
                let text = crate::tool_actions::output_text(&row, id).unwrap_or_default();
                let text = if text.trim().is_empty() {
                    scalar(&row["error"])
                } else {
                    text
                };
                rows.extend(error_row(&ts, &text)?);
            }
        }
        if rows.len() > 20000 {
            return Err(Error::TooLarge);
        }
        Ok(())
    })?;
    Ok(rows)
}

/// An oh-my-pi session as the reviewer reads it: user and assistant text, each
/// tool call, and the output of each call that failed. Entries a rewind, edit
/// or retry copied from its parent were reviewed with the parent.
fn parse_omp_fd(file: &File, size: u64) -> Result<Vec<Message>> {
    let mut head = crate::omp::Header::default();
    let mut rows = Vec::new();
    let mut found = crate::tool_actions::Extracted::default();
    let mut failed = BTreeSet::new();
    let mut known = 0;
    index::lines(file, size, |line| {
        let Some((raw, value)) = line.record() else {
            return Ok(());
        };
        if head.read(&value) || head.internal {
            return Ok(());
        }
        let ts = crate::scrub::scrub(value["timestamp"].as_str().unwrap_or(""))?;
        if let Some((role, text)) = crate::omp::message(&value) {
            rows.push(Message {
                ts: ts.clone(),
                role: role.into(),
                content: crop(&crate::scrub::scrub(&text)?, 4000),
            });
        }
        crate::tool_actions::extract_omp(&mut found, &value, raw, line.number, 0);
        // One assistant message can hold several calls.
        let count = found.call_count();
        if count > known {
            let mut new: Vec<_> = found.calls().rev().take(count - known).collect();
            new.reverse();
            for (id, tool, action) in new {
                rows.push(call_row(&ts, tool, action, id)?);
            }
            known = count;
        }
        if let Some((id, Some(true))) = found.last_result() {
            if failed.insert(id.to_owned()) {
                let text = crate::tool_actions::output_text(&value, id).unwrap_or_default();
                rows.extend(error_row(&ts, &text)?);
            }
        }
        if head.ends_inheritance(&value) {
            rows.clear();
            found = crate::tool_actions::Extracted::default();
            failed.clear();
            known = 0;
        }
        if rows.len() > 20000 {
            return Err(Error::TooLarge);
        }
        Ok(())
    })?;
    if head.internal {
        rows.clear();
    }
    Ok(rows)
}

/// Complete reviewer tool channels; scrub raw inputs before 280/4000-char
/// cuts so credential fragments never survive a truncation boundary.
pub fn parse_review_fd(file: &File, size: u64, codex: bool) -> Result<Vec<Message>> {
    #[cfg(not(unix))]
    {
        let _ = (file, size, codex);
        return Err(Error::Unsupported);
    }
    #[cfg(unix)]
    {
        if size > SOURCE_CAP as u64 {
            return Err(Error::TooLarge);
        }
        let mut rows = Vec::new();
        // Codex can describe one command twice: in the model's call and in the
        // record of what ran. The digest keeps the record.
        let mut wrappers = crate::tool_actions::CodexWrappers::default();
        let mut requested: Vec<(String, usize)> = Vec::new();
        let mut recorded = BTreeSet::new();
        let mut offset = 0;
        let mut line = Vec::new();
        let mut buffer = [0u8; 65536];
        let mut record = |bytes: &[u8]| -> Result<()> {
            // Not UTF-8 is one more way not to be JSON: a damaged line costs a
            // Claude transcript only itself, and refuses a Codex one.
            let Ok(value) = serde_json::from_slice::<Value>(bytes) else {
                return if codex && !bytes.trim_ascii().is_empty() {
                    Err(Error::InvalidRequest)
                } else {
                    Ok(())
                };
            };
            if codex && !value.is_object() {
                return Err(Error::InvalidRequest);
            }
            let timestamp = value["timestamp"].as_str().unwrap_or("");
            let ts = crate::scrub::scrub(timestamp)?;
            if codex {
                wrappers.observe(&value);
                if let Some(item) = crate::tool_actions::codex_item(&value) {
                    let action = crate::tool_actions::action_line(&item.tool, &item.input)?;
                    rows.push(call_row(&ts, &item.tool, &action, item.id)?);
                    if item.is_error == Some(true) {
                        let code = value["payload"]["item"]["exit_code"].as_i64();
                        let text = item.output();
                        rows.extend(error_row(
                            &ts,
                            &code.map_or(text.clone(), |code| format!("Exit code {code}: {text}")),
                        )?);
                    }
                    recorded.insert(item.id.to_owned());
                    return Ok(());
                }
                let payload = &value["payload"];
                if value["type"] != "response_item" {
                    return Ok(());
                }
                match payload["type"].as_str() {
                    Some("message") => {
                        let Some(role) = payload["role"]
                            .as_str()
                            .filter(|role| matches!(*role, "user" | "assistant"))
                        else {
                            return Ok(());
                        };
                        let content = payload["content"].as_array().ok_or(Error::InvalidRequest)?;
                        let text = content
                            .iter()
                            .filter(|block| {
                                matches!(block["type"].as_str(), Some("input_text" | "output_text"))
                            })
                            .map(|block| block["text"].as_str().ok_or(Error::InvalidRequest))
                            .collect::<Result<Vec<_>>>()?
                            .join(" ");
                        if !text.trim().is_empty() {
                            rows.push(Message {
                                ts,
                                role: role.into(),
                                content: crop(&crate::scrub::scrub(text.trim())?, 4000),
                            });
                        }
                    }
                    Some(
                        kind @ ("function_call" | "custom_tool_call" | "local_shell_call"
                        | "tool_search_call" | "web_search_call"),
                    ) => {
                        let name = payload
                            .get("name")
                            .filter(|name| !name.is_null())
                            .map_or(Ok(kind), |name| name.as_str().ok_or(Error::InvalidRequest))?;
                        let raw = payload
                            .get("arguments")
                            .or_else(|| payload.get("input"))
                            .or_else(|| payload.get("action"))
                            .unwrap_or(&Value::Null);
                        let input = if kind == "function_call" {
                            let text = raw.as_str().ok_or(Error::InvalidRequest)?;
                            serde_json::from_str::<Value>(text)
                                .unwrap_or_else(|_| json!({"raw":text}))
                        } else {
                            raw.clone()
                        };
                        let detail = match name {
                            "Bash" => scalar(&input["command"]),
                            "Edit" | "Write" | "Read" | "NotebookEdit" => {
                                scalar(&input["file_path"])
                            }
                            "Skill" => scalar(
                                input
                                    .get("skill")
                                    .filter(|value| !value.is_null() && value.as_str() != Some(""))
                                    .unwrap_or(&input["name"]),
                            ),
                            _ => {
                                serde_json::to_string(&input).map_err(|_| Error::InvalidRequest)?
                            }
                        };
                        // Scrub complete arguments before canonical generic 160
                        // and tool-line 280 character cuts.
                        let detail = crate::scrub::scrub(&detail)?;
                        let detail = if matches!(
                            name,
                            "Bash" | "Edit" | "Write" | "Read" | "NotebookEdit" | "Skill"
                        ) {
                            detail
                        } else {
                            crop(&detail, 160)
                        };
                        let reference = crate::tool_actions::digest_ref(name, &payload["call_id"]);
                        let name = gate::one_line(&crate::scrub::scrub(name)?);
                        if let Some(id) = payload["call_id"].as_str() {
                            requested.push((id.to_owned(), rows.len()));
                        }
                        rows.push(Message {
                            ts,
                            role: "tool".into(),
                            content: format!(
                                "{name}: {}{reference}",
                                crop(&gate::one_line(&detail), 280)
                            ),
                        });
                    }
                    Some(
                        "function_call_output" | "custom_tool_call_output" | "tool_search_output",
                    ) => {
                        // Only provider-declared errors become canonical E
                        // rows. Ordinary outputs do not inflate user turns.
                        let reported = payload["call_id"]
                            .as_str()
                            .is_some_and(|id| recorded.contains(id));
                        if !reported
                            && (payload["is_error"] == true
                                || crate::tool_actions::codex_error(&payload["output"])
                                    == Some(true))
                        {
                            let raw = payload
                                .get("output")
                                .or_else(|| payload.get("tools"))
                                .unwrap_or(&Value::Null);
                            let text = if let Some(text) = raw.as_str() {
                                text.to_owned()
                            } else if let Some(blocks) = raw.as_array() {
                                blocks
                                    .iter()
                                    .filter(|part| {
                                        matches!(
                                            part["type"].as_str(),
                                            Some("text" | "input_text" | "output_text")
                                        )
                                    })
                                    .map(|part| part["text"].as_str().ok_or(Error::InvalidRequest))
                                    .collect::<Result<Vec<_>>>()?
                                    .join(" ")
                            } else {
                                return Err(Error::InvalidRequest);
                            };
                            if !text.trim().is_empty() {
                                rows.push(Message {
                                    ts,
                                    role: "toolerr".into(),
                                    content: crop(
                                        &gate::one_line(&crate::scrub::scrub(&text)?),
                                        280,
                                    ),
                                });
                            }
                        }
                    }
                    _ => {}
                }
            } else if let Some((kind, data)) = crate::tool_actions::doxa_record(&value) {
                let id = data["id"].as_str().unwrap_or("");
                if kind == "tool_call" {
                    let name = data["name"].as_str().unwrap_or("?");
                    let action = crate::tool_actions::action_line(name, &data["input"])?;
                    rows.push(call_row(&ts, name, &action, id)?);
                } else if kind == "tool_result" && data["is_error"] == true {
                    rows.extend(error_row(&ts, &scalar(&data["result_summary"]))?);
                }
            } else {
                let Some(role) = value["type"]
                    .as_str()
                    .filter(|role| matches!(*role, "user" | "assistant"))
                else {
                    return Ok(());
                };
                if value["isMeta"] == true {
                    return Ok(());
                }
                let content = &value["message"]["content"];
                let text = index::extract_text(content);
                if !text.is_empty() {
                    rows.push(Message {
                        ts: ts.clone(),
                        role: role.into(),
                        content: crop(&crate::scrub::scrub(&text)?, 4000),
                    });
                }
                for block in content.as_array().into_iter().flatten() {
                    if role == "assistant" && block["type"] == "tool_use" {
                        let name = block["name"].as_str().unwrap_or("?");
                        let input = &block["input"];
                        let detail = match name {
                            "Bash" => scalar(&input["command"]),
                            "Edit" | "Write" | "Read" | "NotebookEdit" => {
                                scalar(&input["file_path"])
                            }
                            "Skill" => scalar(
                                input
                                    .get("skill")
                                    .filter(|value| !value.is_null() && value.as_str() != Some(""))
                                    .unwrap_or(&input["name"]),
                            ),
                            // Scrub before the cut: half a token matches no pattern.
                            _ => crate::tool_actions::clean(
                                &serde_json::to_string(input).map_err(|_| Error::InvalidRequest)?,
                                160,
                            )?,
                        };
                        let detail = crop(&gate::one_line(&crate::scrub::scrub(&detail)?), 280);
                        let reference = crate::tool_actions::digest_ref(name, &block["id"]);
                        let name = gate::one_line(&crate::scrub::scrub(name)?);
                        rows.push(Message {
                            ts: ts.clone(),
                            role: "tool".into(),
                            content: format!("{name}: {detail}{reference}"),
                        });
                    }
                    if role == "user" && block["type"] == "tool_result" && block["is_error"] == true
                    {
                        let inner = &block["content"];
                        let text = if let Some(text) = inner.as_str() {
                            text.to_owned()
                        } else {
                            inner
                                .as_array()
                                .into_iter()
                                .flatten()
                                .filter(|part| part["type"] == "text")
                                .filter_map(|part| part["text"].as_str())
                                .collect::<Vec<_>>()
                                .join(" ")
                        };
                        if !text.trim().is_empty() {
                            rows.push(Message {
                                ts: ts.clone(),
                                role: "toolerr".into(),
                                content: crop(&gate::one_line(&crate::scrub::scrub(&text)?), 280),
                            });
                        }
                    }
                }
            }
            if rows.len() > 20000 {
                return Err(Error::TooLarge);
            }
            Ok(())
        };
        while offset < size {
            let n = file.read_at(&mut buffer[..(size - offset).min(65536) as usize], offset)?;
            if n == 0 {
                return Err(Error::Changed);
            }
            offset += n as u64;
            for byte in &buffer[..n] {
                line.push(*byte);
                if line.len() > LINE_CAP {
                    return Err(Error::TooLarge);
                }
                if *byte == b'\n' {
                    record(&line)?;
                    line.clear();
                }
            }
        }
        if !line.is_empty() {
            record(&line)?;
        }
        let repeated: BTreeSet<usize> = requested
            .iter()
            .filter(|(id, _)| wrappers.is_redundant(id) || recorded.contains(id))
            .map(|(_, row)| *row)
            .collect();
        let mut at = 0;
        rows.retain(|_| {
            at += 1;
            !repeated.contains(&(at - 1))
        });
        Ok(rows)
    }
}
pub fn build_digest(messages: &[Message]) -> Result<String> {
    let last = bound_env("LORE_DIGEST_LAST_N", 500, 20000)?;
    let cap = bound_env("LORE_DIGEST_TOTAL_CAP", 250000, 1000000)?;
    let mut lines = Vec::new();
    for message in messages.iter().skip(messages.len().saturating_sub(last)) {
        let tag = match message.role.as_str() {
            "user" => "U",
            "assistant" => "A",
            "tool" => "T",
            "toolerr" => "E",
            _ => "?",
        };
        lines.push(format!(
            "{tag}: {}",
            crop(
                &gate::one_line(&crate::scrub::scrub(&message.content)?),
                700
            )
        ));
    }
    let text = lines.join("\n");
    Ok(text
        .chars()
        .skip(text.chars().count().saturating_sub(cap))
        .collect())
}
pub fn pending_items(cfg: &Config, slug: &str) -> Result<Vec<Value>> {
    let mut rows = Vec::new();
    for id in pending::ids(cfg)? {
        let path = cfg.root.join("pending").join(format!("{id}.json"));
        let Ok(snapshot) = pending::snapshot(&path) else {
            continue;
        };
        if snapshot.item["scope"] == "project" && snapshot.item["project"] != slug {
            continue;
        }
        rows.push(snapshot.item);
    }
    Ok(rows)
}
fn resolve_project(cfg: &Config, raw: &Value, slug: &str) -> Result<(String, Value)> {
    let raw = scalar(raw).trim().to_owned();
    if raw.is_empty() {
        return Ok((slug.into(), json!({})));
    }
    let mut known = BTreeSet::new();
    for root in [cfg.root.join("projects"), cfg.projects.clone()] {
        if !root.try_exists()? {
            continue;
        }
        for (index, entry) in fs::read_dir(root)?.take(4097).enumerate() {
            if index >= 4096 {
                return Err(Error::TooLarge);
            }
            let entry = entry?;
            if entry.file_type()?.is_dir() {
                if let Some(name) = entry
                    .file_name()
                    .to_str()
                    .filter(|name| config::valid_slug(name))
                {
                    known.insert(name.to_owned());
                }
            }
        }
    }
    let looks_path =
        raw.contains('/') || matches!(raw.as_str(), "." | "..") || raw.starts_with('~');
    let target = if looks_path {
        let expanded = if let Some(rest) = raw.strip_prefix("~/") {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .map(|home| home.join(rest))
        } else {
            Some(PathBuf::from(&raw))
        };
        expanded
            .filter(|path| path.is_dir())
            .map(|path| config::project_slug(&path))
    } else if known.contains(&raw) {
        Some(raw.clone())
    } else {
        let suffix = known
            .iter()
            .filter(|name| name.ends_with(&raw))
            .collect::<Vec<_>>();
        if suffix.len() == 1 {
            Some(suffix[0].clone())
        } else {
            let matches = known
                .iter()
                .filter(|name| name.contains(&raw))
                .collect::<Vec<_>>();
            if matches.len() == 1 {
                Some(matches[0].clone())
            } else {
                None
            }
        }
    };
    Ok(match target {
        Some(target) if target != slug => (target, json!({"origin_project":slug})),
        Some(target) => (target, json!({})),
        None => (
            slug.into(),
            json!({"subject_unresolved":crop(&crate::scrub::scrub(&raw)?,4096)}),
        ),
    })
}
fn template(memcap: usize, skills_on: bool, beliefs_on: bool) -> String {
    let mut parts = vec![_REVIEW_INTRO
        .replace("{memcap}", &memcap.to_string())
        .replace(
            "{quota}",
            if skills_on {
                " and at most 1 reusable skill"
            } else {
                ""
            },
        )];
    if skills_on {
        parts.push(_REVIEW_SKILLS_SIGNAL.into());
    }
    parts.extend([_REVIEW_MEMORY_RULES.into(), _REVIEW_FILEMAP.into()]);
    if skills_on {
        parts.push(_REVIEW_SKILLS_RECIPE.into());
    }
    if beliefs_on {
        parts.extend([_REVIEW_CONCLUSIONS.into(), _REVIEW_RELATES.into()]);
    }
    parts.push(_REVIEW_CONTEXT.into());
    if skills_on {
        parts.push(_REVIEW_CONTEXT_SKILLS.into());
    }
    let mut fields = vec![_SCHEMA_MEMORY, _SCHEMA_FILEMAP];
    let mut empty = vec!["\"memory\":[]"];
    if skills_on {
        fields.push(_SCHEMA_SKILLS);
        empty.push("\"skills\":[],\"skill_outcomes\":[]");
    }
    if beliefs_on {
        fields.push(_SCHEMA_CONCLUSIONS);
        empty.push("\"conclusions\":[]");
    }
    parts.push(format!("Output ONLY minified JSON, no prose, no code fences:\n{{{{{}}}}}\nIf nothing qualifies output {{{{{}}}}}\n\nSESSION DIGEST (project {{slug}}):\n{{digest}}\n",fields.join(","),empty.join(",")));
    parts.join("")
}
fn format_template(template: &str, values: &BTreeMap<&str, String>) -> Result<String> {
    let mut result = String::new();
    let chars = template.chars().collect::<Vec<_>>();
    let mut at = 0;
    while at < chars.len() {
        match chars[at] {
            '{' if chars.get(at + 1) == Some(&'{') => {
                result.push('{');
                at += 2;
            }
            '}' if chars.get(at + 1) == Some(&'}') => {
                result.push('}');
                at += 2;
            }
            '{' => {
                let end = (at + 1..chars.len())
                    .find(|index| chars[*index] == '}')
                    .ok_or(Error::InvalidRequest)?;
                let key = chars[at + 1..end].iter().collect::<String>();
                result.push_str(values.get(key.as_str()).ok_or(Error::InvalidRequest)?);
                at = end + 1;
            }
            other => {
                result.push(other);
                at += 1;
            }
        }
    }
    Ok(result)
}
/// The active beliefs whose words the session uses most, rare words first. The
/// deriver can confirm or correct only what it is shown.
fn neighbourhood(cfg: &Config, slug: &str, messages: &[Message]) -> Result<String> {
    let session = skills::overlap_tokens(&build_digest(messages)?);
    let conn = crate::store::connect(cfg)?;
    let mut query = conn.prepare("SELECT id,claim FROM beliefs WHERE status='active' AND subject IN ('user','user-model',?) ORDER BY id DESC LIMIT 10000")?;
    let mut cursor = query.query([format!("project:{slug}")])?;
    let mut beliefs = Vec::new();
    let mut uses = BTreeMap::<String, f64>::new();
    while let Some(row) = cursor.next()? {
        // Only the 30 chosen ones reach the prompt and its size limit.
        let claim = crate::graph::db_text(row, 1, 65536, &mut 65536)?;
        let tokens = skills::overlap_tokens(&claim);
        for token in &tokens {
            *uses.entry(token.clone()).or_default() += 1.;
        }
        beliefs.push((row.get::<_, i64>(0)?, claim, tokens));
    }
    let total = beliefs.len() as f64;
    let weight = |token: &String| (1. + total / uses[token]).ln();
    let mut found = beliefs
        .iter()
        .filter_map(|(id, claim, tokens)| {
            let shared = tokens.intersection(&session).map(weight).sum::<f64>();
            let all = tokens.iter().map(weight).sum::<f64>();
            (shared > 0.).then(|| (shared / all, *id, claim))
        })
        .collect::<Vec<_>>();
    found.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
    found.truncate(30);
    found.sort_by_key(|(_, id, _)| *id);
    let mut rows = Vec::new();
    for (_, id, claim) in found {
        rows.push(format!("- [{id}] {}", crate::scrub::scrub(claim)?));
    }
    Ok(rows.join("\n"))
}
/// Pin and hash owned source bytes for standalone incremental review.
pub(crate) fn snapshot_source(path: &Path) -> Result<(File, Value)> {
    let (file, source) = open_source(path)?;
    let proof = json!({"sha256":source.hash,"inode":source.inode,"device":source.device,"size":source.size,"ctime":source.ctime,"ctime_nsec":source.ctime_nsec});
    Ok((file, proof))
}
pub(crate) fn claude_hook_transcript(cfg: &Config, cwd: &Path, sid: &str, path: &Path) -> bool {
    config::valid_id(sid)
        && path == cfg.projects.join(config::checkout_slug(cwd)).join(format!("{sid}.jsonl"))
}
/// The folder a Claude Code session was started in. Its transcript stays in the
/// folder named after that one, while a hook sends the folder the session is in
/// now. Several paths share a name, so the transcript has to say which it was.
pub(crate) fn started_in(cfg: &Config, path: &Path) -> Option<PathBuf> {
    let folder = path.parent()?;
    if folder.parent()? != cfg.projects {
        return None;
    }
    let file = crate::files::open_regular(path, SOURCE_CAP).ok()?;
    let mut rows = BufReader::new(file.take(LINE_CAP as u64));
    let mut row = Vec::new();
    while rows.read_until(b'\n', &mut row).ok()? > 0 {
        let record: Value = serde_json::from_slice(&row).unwrap_or_default();
        if let Some(cwd) = record["cwd"].as_str().map(Path::new) {
            if cwd.is_absolute() && folder.ends_with(config::checkout_slug(cwd)) {
                return Some(cwd.into());
            }
        }
        row.clear();
    }
    None
}

/// An Antigravity transcript names no project. Its `Stop` hook recorded which
/// one it belongs to when it indexed the conversation, so only an indexed
/// conversation of this project can be reviewed.
fn indexed_antigravity(cfg: &Config, sid: &str, slug: &str, path: &Path) -> Result<bool> {
    if !path.iter().any(|part| part == sid) {
        return Ok(false);
    }
    let project: Option<String> = crate::store::connect(cfg)?
        .query_row(
            "SELECT project FROM sessions WHERE session_id=? AND engine='antigravity'",
            [sid],
            |row| row.get(0),
        )
        .optional()?
        .flatten();
    Ok(project.as_deref() == Some(slug))
}

pub fn build_review_job(
    cfg: &Config,
    req: &Value,
    authority: &Authority,
) -> Result<Option<ReviewJob>> {
    require_derived(authority)?;
    if cfg.disabled("LORE_DISABLE_REVIEW")
        || cfg.var("LORE_SKIP").is_ok_and(|value| !value.is_empty())
    {
        return Ok(None);
    }
    let cwd = gate::cwd(req)?;
    let slug = config::project_slug(cwd);
    let sid = req["session_id"]
        .as_str()
        .filter(|id| config::valid_id(id))
        .ok_or(Error::InvalidRequest)?;
    let path = Path::new(
        req["transcript"]
            .as_str()
            .filter(|path| path.len() <= 4096)
            .ok_or(Error::InvalidRequest)?,
    );
    let format = Source::of(cfg, path);
    let codex = format == Source::Codex;
    let omp = format == Source::Omp;
    let antigravity = format == Source::Antigravity
        && authority.engine() == "antigravity"
        && indexed_antigravity(cfg, sid, &slug, path)?;
    let is_doxa = path == cfg.projects.join(&slug).join(format!("{sid}.jsonl"));
    let is_claude = authority.engine() == "claude" && claude_hook_transcript(cfg, cwd, sid, path);
    if !is_doxa && !codex && !is_claude && !antigravity && !omp {
        return Err(Error::UnsafePath);
    }
    if (codex || antigravity || omp)
        && !path
            .components()
            .all(|component| !matches!(component, std::path::Component::ParentDir))
    {
        return Err(Error::UnsafePath);
    }
    let provider_thread = req
        .get("provider_thread")
        .map(|value| {
            value
                .as_str()
                .filter(|id| config::valid_id(id))
                .ok_or(Error::InvalidRequest)
        })
        .transpose()?;
    if provider_thread.is_some() && (!codex || authority.engine() != "codex") {
        return Err(Error::Untrusted);
    }
    let (mut file, mut source) = open_source(path)?;
    if source.size == 0 {
        return Err(Error::Changed);
    }
    // A caller may carry a previously verified source proof. It may not cause
    // provider work for bytes which changed between that proof and this process.
    let mut exact_source = false;
    match (req.get("reviewed_prefix"), req.get("expected_source")) {
        // `review` counted the messages of this prefix; review exactly those.
        (Some(prefix), None) if provider_thread.is_none() => {
            let number = |key: &str| prefix[key].as_u64().ok_or(Error::InvalidRequest);
            let reviewed = SourceProof {
                path: source.path.clone(),
                hash: prefix["sha256"].as_str().ok_or(Error::InvalidRequest)?.into(),
                inode: number("inode")?,
                device: number("device")?,
                size: number("size")?,
                ctime: source.ctime,
                ctime_nsec: source.ctime_nsec,
            };
            file = prefix_source(path, &reviewed)?;
            source = reviewed;
        }
        (None, Some(proof)) if proof.is_object() => {
            if proof["sha256"].as_str() != Some(source.hash.as_str())
                || proof["inode"].as_u64() != Some(source.inode)
                || proof["device"].as_u64() != Some(source.device)
                || proof["size"].as_u64() != Some(source.size)
                || proof["ctime"].as_i64() != Some(source.ctime)
                || proof["ctime_nsec"].as_i64() != Some(source.ctime_nsec)
            {
                return Err(Error::Changed);
            }
            exact_source = true;
        }
        (None, None) if provider_thread.is_none() => {}
        _ => return Err(Error::InvalidRequest),
    }
    let messages = format.parse(&file, source.size)?;
    let meta = format.meta(&file)?;
    if meta.internal {
        return Ok(None);
    }
    if is_claude && !is_doxa && started_in(cfg, path).as_deref() != Some(cwd) {
        return Err(Error::Untrusted);
    }
    // An oh-my-pi session names itself and its folder in its header.
    if omp
        && (meta.session_id.as_deref() != Some(sid)
            || !meta
                .cwd
                .as_deref()
                .is_some_and(|actual| config::project_slug(Path::new(actual)) == slug))
    {
        return Err(Error::Untrusted);
    }
    if codex
        && (meta.session_id.as_deref() != Some(provider_thread.unwrap_or(sid))
            || !meta
                .cwd
                .as_deref()
                .is_some_and(|actual| config::project_slug(Path::new(actual)) == slug))
    {
        return Err(Error::Untrusted);
    }

    if messages.iter().take(50).any(|message| {
        index::INTERNAL_PROMPT_MARKERS
            .iter()
            .any(|marker| message.content.contains(marker))
    }) {
        return Ok(None);
    }
    if messages
        .iter()
        .filter(|message| message.role == "user")
        .count()
        < bound_env("LORE_REVIEW_MIN_MESSAGES", 3, 20000)?
    {
        return Ok(None);
    }
    let span = match req.get("span") {
        None | Some(Value::Null) => None,
        Some(Value::Array(bounds)) if bounds.len() == 2 => {
            let lo = bounds[0].as_u64().ok_or(Error::InvalidRequest)? as usize;
            let hi = bounds[1].as_u64().ok_or(Error::InvalidRequest)? as usize;
            if lo > hi || hi > messages.len() {
                return Err(Error::InvalidRequest);
            }
            Some(lo..hi)
        }
        _ => return Err(Error::InvalidRequest),
    };
    if span.as_ref().is_some_and(|span| span.is_empty()) {
        return Ok(None);
    }
    // `review` counts skill uses itself, over the messages that are new to it.
    let record_usage = span.is_none() && req["dry_run"] != true;
    // The windows of one long session would each capture all of it.
    let trace = req.get("part").is_none_or(Value::is_null)
        && req["dry_run"] != true
        && !antigravity
        && !omp
        && cfg.var("LORE_DIAGNOSTIC_TRACES").is_ok_and(|v| v == "1");
    let chosen = span.map_or(messages.as_slice(), |span| &messages[span]);
    let pending = pending_items(cfg, &slug)?;
    let pending_text = pending
        .iter()
        .filter_map(|item| {
            item["text"]
                .as_str()
                .filter(|text| !text.is_empty())
                .or_else(|| item["name"].as_str())
        })
        .map(|text| crate::scrub::scrub(text).map(|text| format!("- {text}")))
        .collect::<Result<Vec<_>>>()?
        .join("\n");
    let learned = skills::learned(cfg)?;
    let usage = skills::load_usage(cfg)?;
    let learned = learned
        .into_iter()
        .map(|(name, desc)| format!("- {name} ({}): {desc}", skills::record_line(&usage[&name])))
        .collect::<Vec<_>>()
        .join("\n");
    let render = |scope: Scope| -> Result<String> {
        let text = memory::render_entries(&memory::read_entries(&scope.path(cfg, &slug)?)?);
        Ok(if text.is_empty() {
            "(empty)".into()
        } else {
            crate::scrub::scrub(&text)?
        })
    };
    let mut values = BTreeMap::new();
    values.insert(
        "learned",
        if learned.is_empty() {
            "(none)".into()
        } else {
            learned
        },
    );
    values.insert("user_entries", render(Scope::User)?);
    values.insert("proj_entries", render(Scope::Project)?);
    values.insert(
        "pending",
        if pending_text.is_empty() {
            "(none)".into()
        } else {
            pending_text
        },
    );
    let installed = skills::installed(cfg)?.join(", ");
    values.insert(
        "skills",
        if installed.is_empty() {
            "(none)".into()
        } else {
            installed
        },
    );
    values.insert("slug", slug.clone());
    values.insert("digest", build_digest(chosen)?);
    let mut prompt = format_template(
        &template(
            bound_env("LORE_MEMORY_PROPOSAL_CAP", 3, 50)?,
            !cfg.disabled("LORE_DISABLE_SKILLS"),
            !cfg.disabled("LORE_DISABLE_BELIEFS"),
        ),
        &values,
    )?;
    let maps = crate::filemap::entries_for(cfg, &slug)?;
    if !maps.is_empty() {
        prompt.push_str("\nCurrent file map (do not re-propose these paths):\n");
        for (path, purpose) in maps {
            prompt.push_str(&format!(
                "- {} — {}\n",
                crate::scrub::scrub(&path)?,
                crate::scrub::scrub(&purpose)?
            ));
        }
    }
    if !cfg.disabled("LORE_DISABLE_BELIEFS") {
        let beliefs = neighbourhood(cfg, &slug, chosen)?;
        if !beliefs.is_empty() {
            prompt.push_str(&format!("\nExisting beliefs that may already state your conclusion below -- cite the id in \"evidence_for\" instead of restating:\n{beliefs}\n"));
        }
    }
    if req
        .get("older")
        .map_or(Some(false), Value::as_bool)
        .ok_or(Error::InvalidRequest)?
    {
        prompt.push_str(RECENCY_NOTE);
    }
    if prompt.len() > crate::MAX_FRAME_BYTES - 512 {
        return Err(Error::TooLarge);
    }
    let part = req
        .get("part")
        .filter(|part| !part.is_null())
        .map(|part| {
            part.as_str()
                .filter(|part| config::valid_id(part))
                .ok_or(Error::InvalidRequest)
        })
        .transpose()?;
    let session_id = part.map_or(sid.to_owned(), |part| format!("{sid}-{part}"));
    if session_id.len() > 128 {
        return Err(Error::InvalidRequest);
    }
    let diagnostic_trace = if trace {
        let engine = if codex { "codex" } else { "claude" };
        match crate::diagnostics::capture_reviewed(cfg, (&file, &source.hash, source.size), sid, engine) {
            Ok(trace) => trace["sha256"].as_str().map(str::to_owned),
            // Such as a damaged line, which the review itself leaves out.
            Err(error) => {
                eprintln!("lore-rs: review without a diagnostic trace: {}", error.code());
                None
            }
        }
    } else { None };
    let job = ReviewJob {
        prompt,
        project: slug,
        session_id,
        cwd: cwd.into(),
        authority: authority.clone(),
        source,
        exact_source,
        diagnostic_trace,
        observed: chosen
            .iter()
            .rev()
            .map(|message| message.ts.clone())
            .find(|ts| !ts.is_empty()),
    };
    job.validate_source()?;
    if record_usage {
        skills::record_usage(cfg, &messages, authority)?;
    }
    Ok(Some(job))
}
fn validate_channels(data: &Value) -> Result<()> {
    if !data.is_object() {
        return Err(Error::InvalidRequest);
    }
    for key in [
        "memory",
        "filemap",
        "skills",
        "skill_outcomes",
        "conclusions",
    ] {
        match data.get(key) {
            None | Some(Value::Null) => {}
            Some(Value::Array(rows)) if rows.len() <= 1000 => {}
            _ => return Err(Error::InvalidRequest),
        }
    }
    Ok(())
}
pub fn stage_proposals(
    cfg: &Config,
    data: &Value,
    slug: &str,
    sid: &str,
    authority: &Authority,
) -> Result<Value> {
    stage_proposals_with_trace(cfg, data, slug, sid, authority, None)
}
fn stage_proposals_with_trace(
    cfg: &Config, data: &Value, slug: &str, sid: &str,
    authority: &Authority, diagnostic_trace: Option<&str>,
) -> Result<Value> {
    require_derived(authority)?;
    validate_channels(data)?;
    if !config::valid_slug(slug) || !config::valid_id(sid) || !data.is_object() {
        return Err(Error::InvalidRequest);
    }
    let mut pending = pending_items(cfg, slug)?;
    let mut exact = BTreeSet::new();
    for item in &pending {
        if let Some(text) = item["text"]
            .as_str()
            .filter(|text| !text.is_empty())
            .or_else(|| item["name"].as_str())
        {
            exact.insert(plain(text));
        }
    }
    for (scope, key) in [
        (Scope::User, slug.to_owned()),
        (Scope::Project, slug.to_owned()),
        (Scope::Machine, memory::this_machine()),
    ] {
        exact.extend(
            memory::read_entries(&scope.path(cfg, &key)?)?
                .into_iter()
                .map(|text| plain(&text)),
        );
    }
    let cap = bound_env("LORE_MEMORY_PROPOSAL_CAP", 3, 50)?;
    let proposals = data["memory"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    let mut acct = json!({"extracted":proposals.len(),"staged":0,"over_cap":proposals.len().saturating_sub(cap),"duplicate_exact":0,"already_covered":0,"malformed":0});
    let mut staged = 0usize;
    let increment = |stats: &mut Value, key: &str| {
        stats[key] = json!(stats[key].as_u64().unwrap_or(0) + 1);
    };
    let mut put = |mut item: Value| -> Result<()> {
        item["project"] = item.get("project").cloned().unwrap_or_else(|| json!(slug));
        item["source_project"] = json!(slug);
        item["session_id"] = json!(sid);
        let id = gate::stage(cfg, &item, authority)?;
        let actual = pending::snapshot(&cfg.root.join("pending").join(format!("{id}.json")))?.item;
        pending.push(actual);
        staged += 1;
        Ok(())
    };
    for proposal in proposals.iter().take(cap) {
        let scope = proposal["scope"]
            .as_str()
            .and_then(|scope| Scope::parse(scope).ok());
        let action = proposal["action"].as_str().unwrap_or("add");
        if action == "remove" {
            // A removal names exactly one current entry and carries the evidence
            // the human reviews; applying it stays behind the pending gate.
            let reason = safe_line(&proposal["reason"], 300)?;
            let needle = crate::scrub::scrub(&scalar(&proposal["match"]))?;
            let Some(scope) = scope.filter(|_| !reason.is_empty() && !needle.is_empty()) else {
                increment(&mut acct, "malformed");
                continue;
            };
            let (target, extra) = if scope == Scope::Project {
                resolve_project(cfg, &proposal["project"], slug)?
            } else {
                (slug.into(), json!({}))
            };
            let key = if scope == Scope::Machine {
                memory::this_machine()
            } else {
                target.clone()
            };
            let pool = memory::read_entries(&scope.path(cfg, &key)?)?;
            if memory::match_entries(&pool, &needle).len() != 1 {
                increment(&mut acct, "malformed");
                continue;
            }
            let mut item = json!({"kind":"memory","scope":scope.name(),"action":"remove","match":needle,"reason":reason,"project":target});
            if scope == Scope::Machine {
                item["host"] = json!(key);
            }
            for (key, value) in extra.as_object().unwrap() {
                item[key] = value.clone();
            }
            put(item)?;
            increment(&mut acct, "staged");
            continue;
        }
        let text = safe_line(&proposal["text"], 300)?;
        let Some(scope) = scope.filter(|_| matches!(action, "add" | "replace") && !text.is_empty())
        else {
            increment(&mut acct, "malformed");
            continue;
        };
        // One word, its place or its case can be what changed.
        let same = plain(&text);
        if exact.contains(&same) {
            increment(&mut acct, "duplicate_exact");
            continue;
        }
        let (target, extra) = if scope == Scope::Project {
            resolve_project(cfg, &proposal["project"], slug)?
        } else {
            (slug.into(), json!({}))
        };
        let key = if scope == Scope::Machine {
            memory::this_machine()
        } else {
            target.clone()
        };
        let pool = memory::read_entries(&scope.path(cfg, &key)?)?;
        let needle = crate::scrub::scrub(&scalar(&proposal["match"]))?;
        let superseding = action == "replace"
            && !needle.is_empty()
            && !memory::match_entries(&pool, &needle).is_empty();
        if !superseding {
            if pool.iter().any(|entry| plain(entry) == same) {
                increment(&mut acct, "already_covered");
                continue;
            }
        }
        let mut item = json!({"kind":"memory","scope":scope.name(),"action":action,"match":needle,"text":text,"project":target});
        if scope == Scope::Machine {
            item["host"] = json!(key);
        }
        for (key, value) in extra.as_object().unwrap() {
            item[key] = value.clone();
        }
        exact.insert(same);
        put(item)?;
        increment(&mut acct, "staged");
    }
    // Release the capturing writer before deriving dedupe maps from its updated pending pile.
    drop(put);
    let mut mapped = crate::filemap::entries_for(cfg, slug)?
        .into_iter()
        .map(|(path, _)| path.to_lowercase())
        .collect::<BTreeSet<_>>();
    for item in &pending {
        if item["kind"] == "filemap" && item["project"] == slug {
            mapped.insert(scalar(&item["path"]).to_lowercase());
        }
    }
    for proposal in data["filemap"].as_array().into_iter().flatten().take(5) {
        let path = safe_line(&proposal["path"], 200)?;
        let purpose = safe_line(&proposal["purpose"], 200)?;
        if path.is_empty() || purpose.is_empty() || !mapped.insert(path.to_lowercase()) {
            continue;
        }
        gate::stage(
            cfg,
            &json!({"kind":"filemap","project":slug,"source_project":slug,"session_id":sid,"path":path,"purpose":purpose}),
            authority,
        )?;
        staged += 1;
    }
    if !cfg.disabled("LORE_DISABLE_SKILLS") {
        let learned = skills::learned(cfg)?;
        let usage = skills::load_usage(cfg)?;
        for proposal in data["skills"].as_array().into_iter().flatten().take(1) {
            let name = scalar(&proposal["name"]).trim().to_lowercase();
            if !config::valid_skill_name(&name) {
                continue;
            }
            let action = proposal["action"]
                .as_str()
                .filter(|action| {
                    matches!(*action, "update" | "retire") && learned.contains_key(&name)
                })
                .unwrap_or("add");
            if action != "add" && !skills::update_admitted(action, &usage[&name]) {
                continue;
            }
            let body = crate::scrub::scrub(&scalar(&proposal["body"]))?
                .trim()
                .to_owned();
            if body.is_empty() && action != "retire" {
                continue;
            }
            gate::stage(
                cfg,
                &json!({"kind":"skill","project":slug,"source_project":slug,"session_id":sid,"name":name,"action":action,"description":safe_line(&proposal["description"],300)?,"body":body,"diagnostic_trace_sha256":diagnostic_trace}),
                authority,
            )?;
            staged += 1;
        }
    }
    acct["suppressed"] = json!(proposals
        .len()
        .saturating_sub(acct["staged"].as_u64().unwrap_or(0) as usize));
    Ok(json!({"staged":staged,"memory":acct}))
}
/// A memory entry without the marks LORE adds and the final period.
fn plain(entry: &str) -> String {
    let mut text = entry.trim();
    while let Some((before, _)) = text
        .strip_suffix(']')
        .and_then(|inner| inner.rsplit_once(" [source: "))
    {
        text = before.trim_end();
    }
    let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
    words.trim_end_matches('.').to_owned()
}
fn cover(conn: &Connection, subject: &str, claim: &str, threshold: f64) -> Result<Option<i64>> {
    let tokens = skills::overlap_tokens(claim);
    let mut query = conn.prepare(
        "SELECT id,claim FROM beliefs WHERE subject=? AND status='active' ORDER BY id LIMIT 10001",
    )?;
    let mut cursor = query.query([subject])?;
    let mut best = None;
    let mut score = threshold;
    let mut count = 0;
    while let Some(row) = cursor.next()? {
        if count >= 10000 {
            return Err(Error::TooLarge);
        }
        count += 1;
        let id = row.get::<_, i64>(0)?;
        let claim = crate::graph::db_text(row, 1, 65536, &mut 65536)?;
        let overlap = skills::containment(&tokens, &skills::overlap_tokens(&claim));
        if overlap >= score && (best.is_none() || overlap > score) {
            best = Some(id);
            score = overlap;
        }
    }
    Ok(best)
}
fn cited_subject(conn: &Connection, id: i64) -> Result<Option<(String, String)>> {
    let mut query = conn.prepare("SELECT subject,status FROM beliefs WHERE id=?")?;
    let mut cursor = query.query([id])?;
    let mut budget = 2048;
    let Some(row) = cursor.next()? else {
        return Ok(None);
    };
    Ok(Some((
        crate::graph::db_text(row, 0, 1024, &mut budget)?,
        crate::graph::db_text(row, 1, 32, &mut budget)?,
    )))
}
pub fn derive_conclusions(
    cfg: &Config,
    data: &Value,
    slug: &str,
    sid: &str,
    authority: &Authority,
) -> Result<Value> {
    derive_conclusions_at(cfg, data, slug, sid, None, authority)
}
/// `observed` is the time of the last reviewed message. Without it the review
/// itself counts as the time, as for a session that has just ended.
fn derive_conclusions_at(
    cfg: &Config,
    data: &Value,
    slug: &str,
    sid: &str,
    observed: Option<&str>,
    authority: &Authority,
) -> Result<Value> {
    require_derived(authority)?;
    validate_channels(data)?;
    if !config::valid_slug(slug) || !config::valid_id(sid) || !data.is_object() {
        return Err(Error::InvalidRequest);
    }
    let mut acct = json!({"extracted":0,"derived":0,"cross_subject":0,"folded":0,"retracted_cited":0,"malformed":0,"relates":0,"relates_dropped":0,"calls_cited":0});
    if cfg.disabled("LORE_DISABLE_BELIEFS") {
        return Ok(acct);
    }
    let threshold = threshold()?;
    let mut conn = crate::store::connect(cfg)?;
    // Resolve cross-project subjects before starting the write transaction: resolution reads a separate connection.
    let conclusions = data["conclusions"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let mut resolved = Vec::new();
    for proposal in conclusions.iter().take(10) {
        resolved.push(if proposal["scope"] == "project" {
            resolve_project(cfg, &proposal["project"], slug)?.0
        } else {
            slug.to_owned()
        });
    }
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let increment = |stats: &mut Value, key: &str| {
        stats[key] = json!(stats[key].as_u64().unwrap_or(0) + 1);
    };
    acct["extracted"] = json!(conclusions.len().min(10));
    for (proposal, target) in conclusions.iter().take(10).zip(resolved) {
        let claim = safe_line(&proposal["claim"], 300)?;
        let Some(scope) = proposal["scope"].as_str().filter(|scope| {
            matches!(*scope, "user" | "project" | "user-model") && !claim.is_empty()
        }) else {
            increment(&mut acct, "malformed");
            continue;
        };
        let subject = if scope == "project" {
            format!("project:{target}")
        } else {
            scope.into()
        };
        if scope == "user-model" && cover(&tx, "user", &claim, threshold)?.is_some() {
            increment(&mut acct, "cross_subject");
            continue;
        }
        let confidence = proposal["confidence"]
            .as_f64()
            .filter(|value| value.is_finite() && *value != 0.0)
            .unwrap_or(0.6)
            .clamp(0.0, 1.0);
        let evidence = crate::scrub::scrub(&scalar(&proposal["evidence"]))?;
        // Only the model can say that other words state the same fact: "branch
        // is main" and "branch is release" differ in one word as well. Without
        // its word a similar claim becomes its own belief, and the dreamer
        // merges the two or replaces the older one.
        let mut fold = None;
        let contradicted = |id: i64| {
            proposal["relates"].as_array().into_iter().flatten().any(|relation| {
                relation["rel"] == "contradicts" && relation["to"].as_i64() == Some(id)
            })
        };
        if let Some(id) = proposal["evidence_for"]
            .as_i64()
            .filter(|id| *id > 0 && !contradicted(*id))
        {
            if let Some((other, status)) = cited_subject(&tx, id)? {
                if other == subject {
                    if status == "active" {
                        fold = Some(id);
                    } else {
                        increment(&mut acct, "retracted_cited");
                    }
                }
            }
        }
        let req = json!({"subject":subject,"claim":claim,"confidence":confidence,"session_id":sid,"project":target,"observed":observed,"note":if evidence.is_empty(){claim.as_str()}else{evidence.as_str()}});
        let bid = if let Some(id) = fold {
            crate::beliefs::reinforce_in_transaction(cfg, &tx, id, confidence, &req, authority)?;
            increment(&mut acct, "folded");
            id
        } else {
            let (id, new) = crate::beliefs::insert_in_transaction(cfg, &tx, &req, authority)?;
            increment(&mut acct, if new { "derived" } else { "folded" });
            id
        };
        // Calls whose output backs the claim keep an excerpt with the belief.
        let cited = if scope == "user-model" {
            0
        } else {
            crate::tool_actions::cite_calls(cfg, &tx, bid, sid, &proposal["calls"])?
        };
        acct["calls_cited"] = json!(acct["calls_cited"].as_u64().unwrap_or(0) + cited as u64);
        for relation in proposal["relates"].as_array().into_iter().flatten().take(2) {
            let rel = relation["rel"]
                .as_str()
                .filter(|rel| crate::graph::ASSERTED.contains(rel));
            let dst = relation["to"].as_i64().filter(|id| *id > 0);
            let Some((rel, dst)) = rel.zip(dst) else {
                increment(&mut acct, "relates_dropped");
                continue;
            };
            let active = tx
                .query_row(
                    "SELECT status='active' FROM beliefs WHERE id=?",
                    [dst],
                    |row| row.get::<_, bool>(0),
                )
                .optional()?
                .unwrap_or(false);
            if !active {
                increment(&mut acct, "relates_dropped");
                continue;
            }
            if crate::graph::edge_insert_in_transaction(
                cfg,
                &tx,
                bid,
                dst,
                rel,
                "derived",
                Some(sid),
                Some(&format!(
                    "{rel} asserted with the conclusion that became [{bid}]"
                )),
                authority,
            )? {
                increment(&mut acct, "relates");
            }
        }
    }
    tx.commit().map_err(|_| Error::MayHaveApplied)?;
    Ok(acct)
}
fn parse_model_json(text: &str) -> Result<Value> {
    let mut escaped = String::new();
    let (mut quoted, mut slash) = (false, false);
    for c in text.chars() {
        if quoted && !slash {
            match c {
                '\n' => {
                    escaped.push_str("\\n");
                    continue;
                }
                '\r' => {
                    escaped.push_str("\\r");
                    continue;
                }
                '\t' => {
                    escaped.push_str("\\t");
                    continue;
                }
                c if c.is_control() => return Err(Error::InvalidRequest),
                _ => {}
            }
        }
        escaped.push(c);
        if slash {
            slash = false;
        } else if quoted && c == '\\' {
            slash = true;
        } else if c == '"' {
            quoted = !quoted;
        }
    }
    serde_json::from_str(&escaped).map_err(|_| Error::InvalidRequest)
}
pub fn extract_json(output: &str) -> Result<Value> {
    if output.len() > crate::MAX_FRAME_BYTES {
        return Err(Error::TooLarge);
    }
    let clean = output.trim();
    if let Ok(value) = parse_model_json(clean) {
        if value.is_object() {
            return Ok(value);
        }
    }
    // Parse balanced candidate objects, respecting JSON escapes and quoted braces.
    let mut start = None;
    let mut depth = 0usize;
    let mut quoted = false;
    let mut escaped = false;
    for (index, byte) in clean.bytes().enumerate() {
        if let Some(begin) = start {
            if quoted {
                if escaped {
                    escaped = false;
                } else if byte == b'\\' {
                    escaped = true;
                } else if byte == b'"' {
                    quoted = false;
                }
                continue;
            }
            match byte {
                b'"' => quoted = true,
                b'{' => {
                    depth += 1;
                    if depth > 128 {
                        return Err(Error::TooLarge);
                    }
                }
                b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        if let Ok(value) = parse_model_json(&clean[begin..=index]) {
                            if value.is_object() {
                                return Ok(value);
                            }
                        }
                        start = None;
                    }
                }
                _ => {}
            }
        } else if byte == b'{' {
            start = Some(index);
            depth = 1;
        }
    }
    Err(Error::InvalidRequest)
}
pub fn process_result(cfg: &Config, job: &ReviewJob, output: &str) -> Result<Value> {
    require_derived(&job.authority)?;
    job.validate_source()?;
    let data = extract_json(output)?;
    validate_channels(&data)?;
    let staged = stage_proposals_with_trace(cfg, &data, &job.project, &job.session_id, &job.authority, job.diagnostic_trace.as_deref())
        .map_err(|_| Error::MayHaveApplied)?;
    let derived = derive_conclusions_at(cfg, &data, &job.project, &job.session_id, job.observed.as_deref(), &job.authority)
        .map_err(|_| Error::MayHaveApplied)?;
    let outcomes = skills::record_outcomes(cfg, &data, &job.cwd, &job.authority)
        .map_err(|_| Error::MayHaveApplied)?;
    Ok(
        json!({"staged":staged["staged"],"memory":staged["memory"],"beliefs":derived,"skill_outcomes":outcomes,"diagnostic_trace_sha256":job.diagnostic_trace}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files;
    fn auth() -> Authority {
        Authority::Derived {
            agent: "fixture-reviewer".into(),
            engine: "codex".into(),
        }
    }
    #[test]
    fn static_segmented_prompt_matches_python_all_channel_combinations() {
        let golden: Value =
            serde_json::from_str(include_str!("review_template_golden.json")).unwrap();
        let values = BTreeMap::from([
            ("learned", "(none)".into()),
            ("user_entries", "(empty)".into()),
            ("proj_entries", "(empty)".into()),
            ("pending", "(none)".into()),
            ("skills", "(none)".into()),
            ("slug", "fixture".into()),
            ("digest", "U: fixture".into()),
        ]);
        for skills in [false, true] {
            for beliefs in [false, true] {
                let key = format!("{}{}", usize::from(skills), usize::from(beliefs));
                assert_eq!(
                    format_template(&template(3, skills, beliefs), &values).unwrap(),
                    golden[&key].as_str().unwrap()
                );
            }
        }
    }
    #[test]
    fn reviewer_parser_preserves_tool_recipe_errors_and_scrubs_before_cut() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("fixture.jsonl");
        let rows = [
            json!({"type":"assistant","message":{"content":[{"type":"tool_use","name":"Skill","input":{"skill":"fixture"}},{"type":"tool_use","name":"Bash","input":{"command":"echo working"}}]}}),
            json!({"type":"user","message":{"content":[{"type":"tool_result","is_error":true,"content":"exit code 1"}]}}),
        ];
        let bytes = rows
            .iter()
            .map(|row| format!("{row}\n"))
            .collect::<String>();
        files::atomic_write(&path, bytes.as_bytes()).unwrap();
        let (file, proof) = open_source(&path).unwrap();
        let messages = parse_review_fd(&file, proof.size, false).unwrap();
        assert_eq!(
            messages
                .iter()
                .map(|message| message.role.as_str())
                .collect::<Vec<_>>(),
            ["tool", "tool", "toolerr"]
        );
        assert_eq!(messages[0].content, "Skill: fixture");
        let digest = build_digest(&messages).unwrap();
        assert!(digest.contains("T: Bash: echo working") && digest.contains("E: exit code 1"));
    }
    #[test]
    fn a_token_across_the_argument_cut_never_reaches_the_digest() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("fixture.jsonl");
        // `{"url":"` and the padding put the cut inside the token.
        let url = format!("https://owned.test/{}?t=ghp_{}", "p".repeat(105), "A1b2".repeat(10));
        let row = json!({"type":"assistant","message":{"content":[
            {"type":"tool_use","id":"toolu_1","name":"WebFetch","input":{"url":url}}]}});
        files::atomic_write(&path, format!("{row}\n").as_bytes()).unwrap();
        let (file, proof) = open_source(&path).unwrap();
        let messages = parse_review_fd(&file, proof.size, false).unwrap();
        assert!(messages[0].content.starts_with("WebFetch: "));
        assert!(!messages[0].content.contains("ghp_"), "{}", messages[0].content);
    }
    #[test]
    fn changed_transcript_cannot_stage_and_model_cannot_build_reviewer_job() {
        let temp = tempfile::tempdir().unwrap();
        let cfg = Config::for_root(temp.path().join("lore"));
        let cwd = temp.path().join("repo");
        let slug = config::project_slug(&cwd);
        let path = cfg.projects.join(slug).join("fixture.jsonl");
        let rows = (0..3)
            .map(|i| {
                format!(
                    "{}\n",
                    json!({"type":"user","message":{"content":format!("fixture {i}")}})
                )
            })
            .collect::<String>();
        files::atomic_write(&path, rows.as_bytes()).unwrap();
        let req = json!({"cwd":cwd,"session_id":"fixture","transcript":path});
        let model = Authority::Model {
            agent: "m".into(),
            engine: "claude".into(),
            session_id: "s".into(),
        };
        assert!(matches!(
            build_review_job(&cfg, &req, &model),
            Err(Error::Untrusted)
        ));
        let job = build_review_job(&cfg, &req, &auth()).unwrap().unwrap();
        assert_eq!(job.to_value()["source_engine"], "codex");
        assert!(job.prompt().contains("U: fixture 2"));
        files::atomic_write(&path, b"changed source").unwrap();
        assert_eq!(
            process_result(
                &cfg,
                &job,
                "{\"memory\":[{\"scope\":\"user\",\"text\":\"new fact\"}]}"
            ),
            Err(Error::Changed)
        );
        assert!(pending::ids(&cfg).unwrap().is_empty());
    }
    #[test]
    fn codex_review_keeps_calls_errors_and_excludes_reasoning_and_binary_content() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("rollout.jsonl");
        let items = [
            json!({"type":"message","role":"user","content":[{"type":"input_text","text":"request"},{"type":"input_image","image_url":"BINARY"}]}),
            json!({"type":"function_call","name":"exec_command","arguments":"{\"cmd\":\"echo working\"}"}),
            json!({"type":"custom_tool_call","name":"apply_patch","input":"patch detail"}),
            json!({"type":"function_call_output","is_error":true,"output":[{"type":"output_text","text":"exit code 1"},{"type":"input_image","image_url":"BINARY"}]}),
            json!({"type":"function_call_output","output":"ordinary result"}),
            json!({"type":"reasoning","encrypted_content":"ENCRYPTED"}),
        ];
        let bytes = items
            .iter()
            .map(|item| format!("{}\n", json!({"type":"response_item","payload":item})))
            .collect::<String>();
        files::atomic_write(&path, bytes.as_bytes()).unwrap();
        let (file, proof) = open_source(&path).unwrap();
        let rows = parse_review_fd(&file, proof.size, true).unwrap();
        assert_eq!(
            rows.iter().map(|row| row.role.as_str()).collect::<Vec<_>>(),
            ["user", "tool", "tool", "toolerr"]
        );
        let digest = build_digest(&rows).unwrap();
        assert!(
            digest.contains("exec_command:")
                && digest.contains("echo working")
                && digest.contains("apply_patch:")
                && digest.contains("patch detail")
                && digest.contains("E: exit code 1")
        );
        for hidden in ["BINARY", "ENCRYPTED", "ordinary result"] {
            assert!(!digest.contains(hidden));
        }
    }
    fn digest_of(rows: &[Value], codex: bool) -> String {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("rows.jsonl");
        let bytes = rows.iter().map(|row| format!("{row}\n")).collect::<String>();
        files::atomic_write(&path, bytes.as_bytes()).unwrap();
        let (file, proof) = open_source(&path).unwrap();
        build_digest(&parse_review_fd(&file, proof.size, codex).unwrap()).unwrap()
    }
    #[test]
    fn codex_digest_shows_each_command_once_with_its_failure() {
        let digest = digest_of(
            &[
                json!({"type":"response_item","payload":{"type":"custom_tool_call","name":"exec","call_id":"call_a","input":"text(await tools.exec_command({cmd:'cargo test'}))"}}),
                json!({"type":"event_msg","payload":{"type":"item_completed","item":{"type":"CommandExecution","id":"exec-1","command":["/bin/bash","-lc","cargo test"],"exit_code":101,"aggregated_output":"1 failed"}}}),
                json!({"type":"response_item","payload":{"type":"custom_tool_call_output","call_id":"call_a","output":[{"type":"input_text","text":"Script completed"}]}}),
                json!({"type":"response_item","payload":{"type":"function_call","name":"exec_command","call_id":"call_b","arguments":"{\"cmd\":\"false\"}"}}),
                json!({"type":"event_msg","payload":{"type":"item_completed","item":{"type":"CommandExecution","id":"call_b","command":["/bin/bash","-lc","false"],"exit_code":1,"aggregated_output":""}}}),
                json!({"type":"response_item","payload":{"type":"function_call_output","call_id":"call_b","output":"Chunk ID: 1\nProcess exited with code 1\nOutput:\n"}}),
            ],
            true,
        );
        let tag = |id: &str| format!("[#{}]", crate::tool_actions::call_ref(id));
        assert_eq!(
            digest.lines().map(str::trim_end).collect::<Vec<_>>(),
            [
                format!("T: Bash: cargo test {}", tag("exec-1")),
                "E: Exit code 101: 1 failed".into(),
                format!("T: Bash: false {}", tag("call_b")),
                "E: Exit code 1:".into(),
            ]
        );
    }
    #[test]
    fn doxa_digest_shows_codex_calls_and_failures() {
        let digest = digest_of(
            &[
                json!({"type":"user","message":{"content":"run it"}}),
                json!({"type":"tool_call","data":{"id":"exec-1","name":"command_execution","input":{"command":"make test"}}}),
                json!({"type":"tool_result","data":{"id":"exec-1","is_error":true,"result_summary":"exit 2"}}),
                json!({"type":"tool_result_detail","data":{"id":"exec-1","text":"exit 2"}}),
            ],
            false,
        );
        assert_eq!(
            digest,
            format!(
                "U: run it\nT: command_execution: make test [#{}]\nE: exit 2",
                crate::tool_actions::call_ref("exec-1")
            )
        );
    }
    #[test]
    fn codex_review_refuses_malformed_records_and_scrubs_before_generic_argument_cut() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("rollout.jsonl");
        let secret = "ghp_abcdefghijklmnopqrstuvwxyz0123456789";
        let prefix = "x".repeat(140);
        let row = json!({"type":"response_item","payload":{"type":"custom_tool_call","name":"apply_patch","input":format!("{prefix} {secret}")}});
        files::atomic_write(&path, format!("{row}\n").as_bytes()).unwrap();
        let (file, proof) = open_source(&path).unwrap();
        let rows = parse_review_fd(&file, proof.size, true).unwrap();
        assert!(!rows[0].content.contains("ghp_"));
        for invalid in ["{broken JSON\n", "[]\n"] {
            files::atomic_write(&path, invalid.as_bytes()).unwrap();
            let (file, proof) = open_source(&path).unwrap();
            assert!(matches!(
                parse_review_fd(&file, proof.size, true),
                Err(Error::InvalidRequest)
            ));
        }
    }
    #[test]
    fn a_damaged_line_costs_a_claude_review_only_itself() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("session.jsonl");
        let said = |text: &str| format!("{}\n", json!({"type":"user","message":{"content":text}}));
        let mut body = said("before").into_bytes();
        body.extend(b"{\"type\":\"user\",\"message\":{\"content\":\"f\xc3\n");
        body.extend(said("after").bytes());
        files::atomic_write(&path, &body).unwrap();
        let (file, proof) = open_source(&path).unwrap();
        let rows = parse_review_fd(&file, proof.size, false).unwrap();
        assert_eq!(rows.iter().map(|r| r.content.as_str()).collect::<Vec<_>>(), ["before", "after"]);
        assert!(matches!(parse_review_fd(&file, proof.size, true), Err(Error::InvalidRequest)));
    }
    #[test]
    fn codex_compact_requires_exact_original_proof_and_provider_identity_before_job() {
        let temp = tempfile::tempdir().unwrap();
        let mut cfg = Config::for_root(temp.path().join("lore"));
        cfg.codex_sessions = temp.path().join("codex/sessions");
        let cwd = temp.path().join("repo");
        for folder in ["sessions", "archived_sessions"] {
            let path = temp.path().join("codex").join(folder).join("rollout.jsonl");
            let mut bytes = format!(
                "{}\n",
                json!({"type":"session_meta","payload":{"id":"provider-thread","cwd":cwd}})
            );
            for i in 0..3 {
                bytes.push_str(&format!("{}\n",json!({"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":format!("fixture {i}")}]}})));
            }
            files::atomic_write(&path, bytes.as_bytes()).unwrap();
            let (_, proof) = open_source(&path).unwrap();
            let mut req = json!({"cwd":cwd,"session_id":"doxa-session","provider_thread":"provider-thread","transcript":path,"older":true,"expected_source":{"sha256":proof.hash,"inode":proof.inode,"device":proof.device,"size":proof.size,"ctime":proof.ctime,"ctime_nsec":proof.ctime_nsec}});
            let mut bad = req.clone();
            bad["expected_source"]["sha256"] = json!("0".repeat(64));
            assert!(matches!(
                build_review_job(&cfg, &bad, &auth()),
                Err(Error::Changed)
            ));
            bad = req.clone();
            bad.as_object_mut().unwrap().remove("expected_source");
            assert!(matches!(
                build_review_job(&cfg, &bad, &auth()),
                Err(Error::InvalidRequest)
            ));
            bad = req.clone();
            bad["provider_thread"] = json!("different");
            assert!(matches!(
                build_review_job(&cfg, &bad, &auth()),
                Err(Error::Untrusted)
            ));
            bad = req.clone();
            bad["cwd"] = json!(temp.path().join("other"));
            assert!(matches!(
                build_review_job(&cfg, &bad, &auth()),
                Err(Error::Untrusted)
            ));
            let job = build_review_job(&cfg, &req, &auth()).unwrap().unwrap();
            assert_eq!(job.session_id(), "doxa-session");
            assert!(job.prompt().contains(RECENCY_NOTE));
            // Naming the provider's thread keeps the whole transcript exact,
            // also when LORE takes the proof itself.
            bad = req.clone();
            let proof = bad.as_object_mut().unwrap().remove("expected_source");
            bad["dry_run"] = json!(true);
            assert!(crate::standalone_ops::review(&cfg, &bad).unwrap()["prompt"].is_string());
            bad["reviewed_prefix"] = proof.unwrap();
            assert!(matches!(
                build_review_job(&cfg, &bad, &auth()),
                Err(Error::InvalidRequest)
            ));
            // One more line is a change here.
            fs::OpenOptions::new()
                .append(true)
                .open(&path)
                .and_then(|mut file| std::io::Write::write_all(&mut file, b"{}\n"))
                .unwrap();
            assert_eq!(job.validate_source(), Err(Error::Changed));
            files::atomic_write(&path, b"changed transcript").unwrap();
            assert_eq!(
                process_result(&cfg, &job, "{\"memory\":[]}"),
                Err(Error::Changed)
            );
            assert!(matches!(
                build_review_job(&cfg, &req, &auth()),
                Err(Error::Changed)
            ));
            req["transcript"] = json!(temp.path().join("arbitrary.jsonl"));
            assert!(matches!(
                build_review_job(&cfg, &req, &auth()),
                Err(Error::UnsafePath)
            ));
        }
        assert!(pending::ids(&cfg).unwrap().is_empty());
    }
    #[test]
    fn staging_keeps_superseding_proposals_and_rejects_skill_traversal() {
        let temp = tempfile::tempdir().unwrap();
        let cfg = Config::for_root(temp.path().join("lore"));
        memory::write_entries(
            &cfg.root.join("USER.md"),
            &["reviewer requires complete verified evidence".into()],
            1000,
        )
        .unwrap();
        let data = json!({"memory":[{"scope":"user","action":"replace","match":"verified evidence","text":"reviewer requires complete verified evidence and code"},{"scope":"user","text":"requires complete verified evidence"},{"scope":"user","text":"reviewer requires complete verified evidence."}],"skills":[{"name":"../escape","body":"unsafe"}]});
        let result = stage_proposals(&cfg, &data, "fixture", "session", &auth()).unwrap();
        // A part of an entry can contradict it: "Never use mocks" holds "use mocks".
        assert_eq!(result["staged"], 2);
        assert_eq!(result["memory"]["duplicate_exact"], 1);
        assert_eq!(pending::ids(&cfg).unwrap().len(), 2);
        let staged = pending::snapshot(&cfg.root.join("pending").join(format!("{}.json", pending::ids(&cfg).unwrap()[0]))).unwrap();
        assert_eq!(staged.item["source_project"], "fixture");
        assert_eq!(staged.item["session_id"], "session");
        assert_eq!(
            memory::read_entries(&cfg.root.join("USER.md")).unwrap(),
            ["reviewer requires complete verified evidence"]
        );
    }
    #[test]
    fn staging_keeps_an_evidenced_removal_of_exactly_one_entry_for_review() {
        let temp = tempfile::tempdir().unwrap();
        let cfg = Config::for_root(temp.path().join("lore"));
        let entries = [
            "Hyprland 0.56 reads Lua config from ~/.config/hypr".to_string(),
            "jj colocated repos need git fetch first".to_string(),
            "jj workspaces share one store".to_string(),
        ];
        memory::write_entries(&cfg.root.join("USER.md"), &entries, 1000).unwrap();
        let data = json!({"memory":[
            {"scope":"user","action":"remove","match":"Hyprland 0.56","reason":"T: hyprctl version printed Hyprland 0.57.2"},
            {"scope":"user","action":"remove","match":"Hyprland 0.56"},
            {"scope":"user","action":"remove","match":"jj","reason":"matches two entries"}
        ]});
        let result = stage_proposals(&cfg, &data, "fixture", "session", &auth()).unwrap();
        // Only the removal that names one entry and carries its evidence is staged.
        assert_eq!(result["staged"], 1);
        assert_eq!(result["memory"]["malformed"], 2);
        let unmatched = json!({"memory":[{"scope":"user","action":"remove","match":"no such entry","reason":"nothing to remove"}]});
        let result = stage_proposals(&cfg, &unmatched, "fixture", "session", &auth()).unwrap();
        assert_eq!(result["staged"], 0);
        assert_eq!(result["memory"]["malformed"], 1);
        let ids = pending::ids(&cfg).unwrap();
        let staged = pending::snapshot(&cfg.root.join("pending").join(format!("{}.json", ids[0]))).unwrap();
        assert_eq!(staged.item["action"], "remove");
        assert_eq!(staged.item["match"], "Hyprland 0.56");
        assert_eq!(staged.item["reason"], "T: hyprctl version printed Hyprland 0.57.2");
        // Staging never touches curated memory; the removal waits for the human.
        assert_eq!(memory::read_entries(&cfg.root.join("USER.md")).unwrap(), entries);
    }
    #[test]
    fn derivation_folds_only_active_same_subject_and_user_facts_override_inference() {
        let temp = tempfile::tempdir().unwrap();
        let cfg = Config::for_root(temp.path().join("lore"));
        let first = json!({"conclusions":[{"scope":"user","claim":"reviewer requires complete verified evidence","confidence":0.8}]});
        assert_eq!(
            derive_conclusions(&cfg, &first, "fixture", "s1", &auth()).unwrap()["derived"],
            1
        );
        let conn = crate::store::connect(&cfg).unwrap();
        let bid: i64 = conn
            .query_row("SELECT id FROM beliefs LIMIT 1", [], |row| row.get(0))
            .unwrap();
        drop(conn);
        let data = json!({"conclusions":[{"scope":"user-model","claim":"reviewer requires complete verified evidence"},{"scope":"user","claim":"reviewer demands complete verified evidence","evidence_for":bid}]});
        let result = derive_conclusions(&cfg, &data, "fixture", "s2", &auth()).unwrap();
        assert_eq!(result["cross_subject"], 1);
        assert_eq!(result["folded"], 1);
        assert_eq!(result["derived"], 0);
    }
    #[test]
    fn a_changed_fact_is_kept_beside_the_old_one() {
        let temp = tempfile::tempdir().unwrap();
        let cfg = Config::for_root(temp.path().join("lore"));
        let derive = |session: &str, mut conclusion: Value| {
            conclusion["scope"] = json!("project");
            let data = json!({"conclusions":[conclusion]});
            let stats = derive_conclusions(&cfg, &data, "fixture", session, &auth()).unwrap();
            (stats["derived"].as_u64().unwrap(), stats["folded"].as_u64().unwrap())
        };
        for (old, new) in [
            ("The deploy branch is main", "The deploy branch is release"),
            ("The API runs on port 80", "The API runs on port 81"),
            ("Never use mocks in the payment tests", "Always use mocks in the payment tests"),
            ("Copy the data from staging to production", "Copy the data from production to staging"),
        ] {
            assert_eq!(derive("s1", json!({"claim":old})), (1, 0));
            assert_eq!(derive("s2", json!({"claim":new})), (1, 0), "{new}");
            assert_eq!(derive("s3", json!({"claim":new})), (0, 1), "the same words confirm it");
        }
        // Both fields name belief 1: the contradiction counts, and is saved.
        let changed = json!({"claim":"Deployments start from trunk now","evidence_for":1,"relates":[{"to":1,"rel":"contradicts"}]});
        let conn = crate::store::connect(&cfg).unwrap();
        conn.execute("INSERT INTO dream_reviewed(a,b) VALUES(1,9)", []).unwrap();
        assert_eq!(derive("s4", changed), (1, 0));
        let count = |sql: &str| conn.query_row(sql, [], |row| row.get::<_, i64>(0)).unwrap();
        assert_eq!(count("SELECT count(*) FROM belief_edges WHERE rel='contradicts' AND src=1"), 1);
        assert_eq!(count("SELECT count(*) FROM belief_evidence WHERE belief_id=1"), 1);
        assert_eq!(count("SELECT count(*) FROM dream_reviewed"), 0, "the dreamer looks again");
    }
    #[test]
    fn evidence_has_the_time_of_the_reviewed_messages() {
        let temp = tempfile::tempdir().unwrap();
        let cfg = Config::for_root(temp.path().join("lore"));
        let data = |claim: &str| json!({"conclusions":[{"scope":"project","claim":claim}]});
        // A long session is reviewed newest part first.
        for (part, at, claim) in [("s-w001", "2026-02-02T10:00:00.5Z", "Deploys start from trunk"), ("s-w000", "2026-02-02T08:00:00Z", "Deploys start from main"), ("s2", "2999-01-01T00:00:00Z", "Deploys need a tag"), ("s3", "no time", "Deploys need a tag")] {
            derive_conclusions_at(&cfg, &data(claim), "fixture", part, Some(at), &auth()).unwrap();
        }
        let conn = crate::store::connect(&cfg).unwrap();
        let created = |id: i64| conn.query_row("SELECT max(created) FROM belief_evidence WHERE belief_id=?", [id], |row| row.get::<_, String>(0)).unwrap();
        assert_eq!((created(1).as_str(), created(2).as_str()), ("2026-02-02T10:00:00Z", "2026-02-02T08:00:00Z"));
        let last = created(3);
        assert!(last.as_str() > "2026-02-03" && last <= crate::utcnow(), "{last}");
    }
    #[test]
    fn the_deriver_sees_the_beliefs_the_session_is_about() {
        let temp = tempfile::tempdir().unwrap();
        let cfg = Config::for_root(temp.path().join("lore"));
        let mut claims = (0..40).map(|n| format!("100 files of module{n} need 200 checks")).collect::<Vec<_>>();
        claims.push("Deployments start from the main branch".into());
        for claim in &claims {
            crate::beliefs::insert(&cfg, &json!({"subject":"project:fixture","claim":claim,"confidence":0.8}), &auth()).unwrap();
        }
        let messages = [Message { ts: String::new(), role: "user".into(), content: "100 200: we moved deployments to another branch".into() }];
        let shown = neighbourhood(&cfg, "fixture", &messages).unwrap();
        assert!(shown.contains("Deployments start from the main branch"), "{shown}");
        assert_eq!(shown.lines().count(), 30);
    }
    #[test]
    fn model_json_accepts_literal_multiline_body_and_quoted_braces_without_eval() {
        let output = "prose ```json\n{\"skills\":[{\"body\":\"line one\nline {two}\"}]}\n```";
        let parsed = extract_json(output).unwrap();
        assert_eq!(parsed["skills"][0]["body"], "line one\nline {two}");
        assert_eq!(extract_json("{\"memory\":[]}"), Ok(json!({"memory":[]})));
        assert!(extract_json("not JSON").is_err());
    }
}
