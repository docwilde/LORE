//! Ticket import: copy a Markdown file or a GitHub issue into a `[[spec]]`
//! stanza with its SHA-256.
//!
//! Nothing here touches the network except `gh issue view`, run once, by a
//! person, at import. No hook calls this module. Ticket text is untrusted
//! data: it is copied and hashed, never interpreted, and the commands in its
//! `keel` block run only after a human has read them in `keel review`.
use crate::contract::{self, Check, Contract};
use crate::state::{ApprovedStore, Paths};
use crate::{Error, Result};
use serde::Deserialize;
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub struct Ticket {
    /// `gh:OWNER/REPO#N` or `file:<path>`.
    pub reference: String,
    /// The copied text, line endings normalised, trailing whitespace trimmed.
    pub text: String,
    pub sha256: String,
    pub checks: Vec<Check>,
}

/// Normalise so the hash does not depend on the platform's line endings.
pub fn normalize(text: &str) -> String {
    text.replace("\r\n", "\n")
        .replace('\r', "\n")
        .trim_end()
        .to_string()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CheckBlock {
    #[serde(default)]
    check: Vec<Check>,
}

/// Checks from fenced blocks tagged `keel`:
///
/// ````text
/// ```keel
/// check = [{ run = "cargo test retry" }]
/// ```
/// ````
pub fn extract_checks(body: &str) -> Result<Vec<Check>> {
    let mut checks = Vec::new();
    let mut inside = false;
    let mut buf = String::new();
    for line in body.lines() {
        let t = line.trim();
        if !inside {
            if let Some(info) = t.strip_prefix("```") {
                if info.trim() == "keel" {
                    inside = true;
                    buf.clear();
                }
            }
        } else if t == "```" {
            inside = false;
            let block: CheckBlock = toml::from_str(&buf).map_err(|e| {
                Error(format!(
                    "the keel block in the ticket is not valid: {}",
                    e.message()
                ))
            })?;
            checks.extend(block.check);
        } else {
            buf.push_str(line);
            buf.push('\n');
        }
    }
    Ok(checks)
}

fn build(reference: String, raw: &str) -> Result<Ticket> {
    let text = normalize(raw);
    if text.is_empty() {
        return Err(Error("the ticket is empty".into()));
    }
    Ok(Ticket {
        checks: extract_checks(&text)?,
        sha256: contract::ticket_text_hash(&text),
        reference,
        text,
    })
}

/// Import a local Markdown file. The reference is the path relative to the
/// project root when it lies inside it.
pub fn from_file(root: &Path, path: &Path) -> Result<Ticket> {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()?.join(path)
    };
    let meta = std::fs::metadata(&abs)
        .map_err(|e| Error(format!("cannot read {}: {e}", abs.display())))?;
    if !meta.is_file() || meta.len() > 1024 * 1024 {
        return Err(Error(format!(
            "{} is not a regular file under 1 MiB",
            abs.display()
        )));
    }
    let raw = std::fs::read(&abs)?;
    let raw =
        String::from_utf8(raw).map_err(|_| Error("the ticket file is not valid UTF-8".into()))?;
    let shown = std::fs::canonicalize(&abs)
        .ok()
        .and_then(|a| {
            std::fs::canonicalize(root).ok().and_then(|r| {
                a.strip_prefix(&r)
                    .ok()
                    .map(|p| p.to_string_lossy().into_owned())
            })
        })
        .unwrap_or_else(|| abs.to_string_lossy().into_owned());
    build(format!("file:{shown}"), &raw)
}

#[derive(Debug, Clone, Deserialize)]
pub struct Issue {
    pub title: String,
    #[serde(default)]
    pub body: String,
    pub number: u64,
    #[serde(default)]
    pub url: String,
}

/// Fetches one issue. Injected so tests never reach a network.
pub trait IssueFetcher {
    fn fetch(&self, repo: &str, number: u64) -> Result<Issue>;
}

/// `gh issue view N --repo OWNER/REPO --json title,body,number,url`.
pub struct GhCli;

/// What a pipe carries, read in a thread of its own. No issue comes near the cap.
fn read_to_end(pipe: Option<impl Read + Send + 'static>) -> JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(pipe) = pipe {
            let _ = pipe.take(8 << 20).read_to_end(&mut bytes);
        }
        bytes
    })
}

impl IssueFetcher for GhCli {
    fn fetch(&self, repo: &str, number: u64) -> Result<Issue> {
        let mut child = Command::new("gh")
            .args([
                "issue",
                "view",
                &number.to_string(),
                "--repo",
                repo,
                "--json",
                "title,body,number,url",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| {
                Error(format!(
                    "cannot run `gh` ({e}); is the GitHub CLI installed and signed in?"
                ))
            })?;
        // Read while it runs: a pipe holds 64 KiB, and an issue can be longer.
        let out = read_to_end(child.stdout.take());
        let err = read_to_end(child.stderr.take());
        let start = Instant::now();
        let status = loop {
            match child.try_wait()? {
                Some(status) => break status,
                None if start.elapsed() > Duration::from_secs(30) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(Error("`gh issue view` timed out after 30 s".into()));
                }
                None => std::thread::sleep(Duration::from_millis(20)),
            }
        };
        let joined = |pipe: JoinHandle<Vec<u8>>| pipe.join().unwrap_or_default();
        let (out, err) = (joined(out), joined(err));
        if !status.success() {
            return Err(Error(format!(
                "`gh issue view` failed: {}",
                String::from_utf8_lossy(&err).trim()
            )));
        }
        serde_json::from_slice(&out)
            .map_err(|e| Error(format!("unexpected `gh issue view` output: {e}")))
    }
}

/// Split `gh:OWNER/REPO#N`.
pub fn parse_gh_ref(r: &str) -> Result<(String, u64)> {
    let bad = || Error(format!("{r:?} is not gh:OWNER/REPO#N"));
    let rest = r.strip_prefix("gh:").ok_or_else(bad)?;
    let (repo, num) = rest.split_once('#').ok_or_else(bad)?;
    let (owner, name) = repo.split_once('/').ok_or_else(bad)?;
    let ok = |s: &str| {
        !s.is_empty()
            && !s.starts_with('-')
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.' || b == b'-')
    };
    if !ok(owner) || !ok(name) {
        return Err(bad());
    }
    let n: u64 = num.parse().map_err(|_| bad())?;
    Ok((repo.to_string(), n))
}

pub fn from_gh(reference: &str, fetcher: &dyn IssueFetcher) -> Result<Ticket> {
    let (repo, number) = parse_gh_ref(reference)?;
    let issue = fetcher.fetch(&repo, number)?;
    if issue.number != number {
        return Err(Error(format!(
            "asked for issue {number} and got {}",
            issue.number
        )));
    }
    build(
        format!("gh:{repo}#{number}"),
        &format!("{}\n\n{}", issue.title.trim(), issue.body),
    )
}

fn toml_string(s: &str) -> String {
    toml::Value::String(s.to_string()).to_string()
}

fn inline_check(c: &Check) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(r) = &c.run {
        parts.push(format!("run = {}", toml_string(r)));
    }
    if let Some(e) = c.expect_exit {
        parts.push(format!("expect_exit = {e}"));
    }
    if let Some(t) = c.timeout_s {
        parts.push(format!("timeout_s = {t}"));
    }
    if let Some(f) = &c.files {
        parts.push(format!("files = {}", toml_string(f)));
    }
    format!("{{ {} }}", parts.join(", "))
}

/// The `[[spec]]` stanza for a ticket. The stanza is parsed back and the text
/// re-hashed before it is returned: what is written is what was hashed.
pub fn render_stanza(id: &str, objectives: &[String], t: &Ticket) -> Result<String> {
    let mut s = String::new();
    s.push_str("[[spec]]\n");
    s.push_str(&format!("id = {}\n", toml_string(id)));
    s.push_str("origin = \"ticket\"\n");
    if !objectives.is_empty() {
        let list: Vec<String> = objectives.iter().map(|o| toml_string(o)).collect();
        s.push_str(&format!("objective = [{}]\n", list.join(", ")));
    }
    s.push_str(&format!("ref = {}\n", toml_string(&t.reference)));
    s.push_str(&format!("ref_sha256 = {}\n", toml_string(&t.sha256)));
    s.push_str(&format!("text = {}\n", toml_string(&t.text)));
    if t.checks.is_empty() {
        s.push_str("check = []   # add checks before approval: check = [{ run = \"...\" }]\n");
    } else {
        s.push_str("check = [\n");
        for c in &t.checks {
            s.push_str(&format!("  {},\n", inline_check(c)));
        }
        s.push_str("]\n");
    }
    // Round trip.
    #[derive(Deserialize)]
    struct Doc {
        spec: Vec<contract::Spec>,
    }
    let doc: Doc = toml::from_str(&s)
        .map_err(|e| Error(format!("internal: stanza does not parse: {}", e.message())))?;
    let back = doc
        .spec
        .first()
        .ok_or_else(|| Error("internal: empty stanza".into()))?;
    if contract::ticket_text_hash(&back.text) != t.sha256 || back.check != t.checks {
        return Err(Error("internal: the stanza does not round-trip".into()));
    }
    Ok(s)
}

pub struct Imported {
    pub id: String,
    pub stanza: String,
    pub written: bool,
    pub missing_checks: bool,
}

fn next_spec_id(existing: &[String]) -> String {
    let max = existing
        .iter()
        .filter_map(|s| s.strip_prefix('S').and_then(|n| n.parse::<u32>().ok()))
        .max()
        .unwrap_or(0);
    format!("S{}", max + 1)
}

/// Add a ticket to `keel.toml` (or only print the stanza). Before approval
/// only: an approved contract is frozen, so a ticket added later is printed
/// for a human to paste and re-approve.
pub fn import(
    paths: &Paths,
    ticket: &Ticket,
    objectives: &[String],
    id: Option<&str>,
    print_only: bool,
) -> Result<Imported> {
    let current = std::fs::read(paths.contract()).ok();
    let existing_ids: Vec<String> = current
        .as_deref()
        .and_then(|b| Contract::parse(b).ok())
        .map(|c| c.spec_ids())
        .unwrap_or_default();
    let id = match id {
        Some(i) => {
            if existing_ids.iter().any(|e| e == i) {
                return Err(Error(format!("spec {i} already exists")));
            }
            i.to_string()
        }
        None => next_spec_id(&existing_ids),
    };
    let stanza = render_stanza(&id, objectives, ticket)?;
    let missing_checks = ticket.checks.is_empty();
    if print_only {
        return Ok(Imported {
            id,
            stanza,
            written: false,
            missing_checks,
        });
    }
    if let Some(store) = ApprovedStore::open_existing(paths, crate::gate::BUSY_MS)? {
        if store.latest()?.is_some() {
            return Err(Error(
                "an approved contract exists and is frozen; use `keel import --print`, paste the stanza into keel.toml and have a human re-approve".into(),
            ));
        }
    }
    let mut text = match current {
        Some(b) => {
            String::from_utf8(b).map_err(|_| Error("keel.toml is not valid UTF-8".into()))?
        }
        None => {
            return Err(Error("no keel.toml here: run `keel init` first".into()));
        }
    };
    if !text.ends_with('\n') {
        text.push('\n');
    }
    text.push('\n');
    text.push_str(&stanza);
    crate::approve::write_atomic(&paths.contract(), text.as_bytes())?;
    Ok(Imported {
        id,
        stanza,
        written: true,
        missing_checks,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const BODY: &str = "Retry failed pushes\n\nSome text with \"quotes\", a backslash \\ and a triple \"\"\" run.\n\n```keel\ncheck = [{ run = \"cargo test --test sync_client\" }, { files = \"exists:tests/sync_client.rs\" }]\n```\n";

    struct Fake(Issue);
    impl IssueFetcher for Fake {
        fn fetch(&self, repo: &str, number: u64) -> Result<Issue> {
            assert_eq!(repo, "o/r");
            assert_eq!(number, self.0.number);
            Ok(self.0.clone())
        }
    }

    #[test]
    fn extracts_checks_from_keel_fences_only() {
        let c = extract_checks(BODY).unwrap();
        assert_eq!(c.len(), 2);
        assert_eq!(c[0].run.as_deref(), Some("cargo test --test sync_client"));
        let other = "```sh\nrm -rf /\n```\n```toml\ncheck = [{ run = \"x\" }]\n```\n";
        assert!(extract_checks(other).unwrap().is_empty());
        assert!(extract_checks("```keel\nnot toml [\n```\n").is_err());
        assert!(extract_checks("```keel\nsurprise = 1\n```\n").is_err());
    }

    #[test]
    fn gh_ref_parsing_rejects_odd_input() {
        assert_eq!(parse_gh_ref("gh:o/r#12").unwrap(), ("o/r".to_string(), 12));
        for bad in [
            "o/r#1",
            "gh:o/r",
            "gh:o#1",
            "gh:-x/r#1",
            "gh:o/r#x",
            "gh:o/r#1; rm",
            "gh:o//r#1",
        ] {
            assert!(parse_gh_ref(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn text_with_quotes_backslashes_and_trailing_newline_round_trips() {
        let t = build("file:t.md".into(), BODY).unwrap();
        assert!(!t.text.ends_with('\n'));
        let stanza = render_stanza("S2", &["O1".to_string()], &t).unwrap();
        #[derive(Deserialize)]
        struct Doc {
            spec: Vec<contract::Spec>,
        }
        let d: Doc = toml::from_str(&stanza).unwrap();
        assert_eq!(d.spec[0].text, t.text);
        assert_eq!(contract::ticket_text_hash(&d.spec[0].text), t.sha256);
        assert_eq!(d.spec[0].ref_.as_deref(), Some("file:t.md"));
    }

    #[test]
    fn crlf_text_hashes_the_same_as_lf() {
        let a = build("file:a".into(), "Title\r\n\r\nBody\r\n").unwrap();
        let b = build("file:a".into(), "Title\n\nBody\n").unwrap();
        assert_eq!(a.sha256, b.sha256);
    }

    #[test]
    fn gh_import_uses_the_fetcher_and_records_the_hash() {
        let fake = Fake(Issue {
            title: "T".into(),
            body: BODY.into(),
            number: 12,
            url: "u".into(),
        });
        let t = from_gh("gh:o/r#12", &fake).unwrap();
        assert_eq!(t.reference, "gh:o/r#12");
        assert!(t.text.starts_with("T\n\nRetry failed pushes"));
        assert_eq!(t.sha256, contract::ticket_text_hash(&t.text));
        assert_eq!(t.checks.len(), 2);
    }

    #[test]
    fn a_ticket_without_a_keel_block_imports_with_no_checks() {
        let t = build("file:x".into(), "Just words\n").unwrap();
        assert!(t.checks.is_empty());
        let s = render_stanza("S1", &[], &t).unwrap();
        assert!(s.contains("check = []"));
    }

    #[test]
    fn next_id_follows_the_highest_number() {
        assert_eq!(next_spec_id(&[]), "S1");
        assert_eq!(next_spec_id(&["S1".into(), "S7".into(), "X".into()]), "S8");
    }

    #[test]
    fn file_import_records_a_relative_reference() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("tickets")).unwrap();
        std::fs::write(d.path().join("tickets/1.md"), "Hello\n").unwrap();
        let t = from_file(d.path(), &d.path().join("tickets/1.md")).unwrap();
        assert_eq!(t.reference, "file:tickets/1.md");
        assert!(from_file(d.path(), &d.path().join("missing.md")).is_err());
    }
}
