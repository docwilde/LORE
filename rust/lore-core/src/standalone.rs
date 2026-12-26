//! Standalone carrier. Command arguments contain data; runtime binds authority.
use crate::{
    config::{self, Config},
    gate::Authority,
    reviewer::{Reviewer, Role},
    Core, Error, Result,
};
use serde_json::{json, Value};
use std::{
    io::{self, BufRead, IsTerminal, Read, Write},
    net::TcpListener,
    path::{Path, PathBuf},
    time::Duration,
};
const HELP: &str = r#"LORE native
Usage: lore-rs COMMAND [SUBCOMMAND] [options]

Context: snapshot inject refresh status statusline motd provenance doctor
Memory: memory show|entries|usage|review|add|replace|remove|move
        filemap show|add|replace|remove
        replace/remove/move name one entry with --match SUBSTRING
Beliefs: belief list|search|show|review|decide|add|retract|edges|dedup-report
         evidence consult ask outcome stats audit crosscheck dream
Graph: graph stats|neighbours|path|communities|components|degree|context|html|backfill|derive|edge
Codegraph: codegraph file|imports|calls|modules PATH [--cwd WORKTREE]
           codegraph symbol NAME [--cwd WORKTREE]
           codegraph store --cwd WORKTREE --input FILE --expected-sha256 HASH --expected-revision N
           codegraph cleanup-plan|cleanup-apply --json REVIEWED_PLAN
Sessions: search session index history recent|prefix|metadata
Team: team draft FILE | team preview FILE | team publish FILE | team retract ID
      team pull | team search QUERY | team skill activate|deactivate|read ID
Review: review backfill pending list|page|show approve reject
        pending page [--cursor CURSOR] [--limit 1..50]
Skills: skills list|candidates|usage|evaluate PID --suite FILE
        skills evaluation SHA256
        skills artifact --kind candidate|trace|suite --sha256 SHA256
Diagnostics: trace capture --transcript FILE --session-id ID --engine claude|codex
             trace show SHA256
             trace retention-plan|retention-apply --json REVIEWED_PLAN
Administration: setup teardown reset project move config show|set|unset
Sync: sync status|health|whoami|push|pull|bootstrap|serve|export|import|classes|login|resign|seed
Tool evidence: tool-evidence list [--belief ID | --recipe NAME] [--before ID] [--limit N]
               tool-evidence link OBSERVATION_ID (--belief ID | --recipe NAME)
Events: events [--session ID] [--kind decision|action|result|check|amendment]...
               [--failed] [--since TIMESTAMP] [--limit N] [--before CURSOR]
               [--verify] [--json]
        events append --session ID --kind check|amendment --writer NAME
               [--ts TIMESTAMP] [--json]   (one JSON object on stdin)
Integration: mcp hook

Use --json '{...}' for structured arguments; --cwd defaults to this directory.
Approve/reject PID --expected '{"sha256":...,"inode":...}' uses the exact reviewed proposal.
Without --expected, approval requires an interactive terminal review: a terminal
with no agent marker, or one a Claude Code plugin hands to its child.
belief decide ID shows one belief and takes accept or reject at the same prompt.
Sync pulls configured sources; bootstrap requires one source (or --peer).
Review uses the CLI of the harness that wrote the session: claude, codex, agy or omp.
Set LORE_REVIEWER=claude|codex|antigravity|omp to use one CLI for everything.
"#;
pub fn authority() -> Authority {
    let marker = std::env::var("AI_AGENT").unwrap_or_default();
    let claude = std::env::var("CLAUDECODE").is_ok_and(|s| !s.is_empty())
        || marker.starts_with("claude-code");
    // Codex shell tools have non-terminal stdin. Bind them by session markers,
    // after the hook/harness check below; LORE_ENGINE alone is provenance.
    let codex = ["CODEX_THREAD_ID", "CODEX_SESSION_ID"]
        .iter()
        .any(|key| std::env::var(key).is_ok_and(|s| !s.is_empty()));
    // oh-my-pi names its session to every command its bash tool runs.
    let omp = std::env::var("PI_SESSION_ID").is_ok_and(|s| !s.is_empty());
    let engine = crate::config::var("LORE_ENGINE").unwrap_or_else(|_| {
        if claude {
            "claude"
        } else if codex {
            "codex"
        } else if omp {
            "omp"
        } else {
            "unknown"
        }
        .into()
    });
    let project = std::env::var("CLAUDE_PROJECT_DIR").is_ok_and(|s| !s.is_empty());
    let agent = "lore-cli".to_string();
    if marker.ends_with("_harness") || claude && project && !marker.ends_with("_agent") {
        return Authority::Model {
            agent,
            engine,
            session_id: String::new(),
        };
    }
    if marker.ends_with("_agent")
        || claude
        || codex
        || omp
        || crate::config::var("LORE_WRITE_GATE")
            .is_ok_and(|s| matches!(s.as_str(), "off" | "0" | "false"))
    {
        return Authority::Interactive { agent, engine };
    }
    if io::stdin().is_terminal() {
        Authority::HumanReview { agent, engine }
    } else {
        Authority::Model {
            agent,
            engine,
            session_id: String::new(),
        }
    }
}
/// A Claude Code plugin can hand its child the person's terminal. Claude Code
/// marks that child `claude-code_<version>_harness` and gives it none of the
/// markers an agent's shell, a hook or another agent carries. The prompt must be
/// on the process's own terminal. This widens who may answer LORE's own prompt
/// and nothing else: `authority()` still calls the same process a model.
fn handed_terminal() -> bool {
    let marker = std::env::var("AI_AGENT").unwrap_or_default();
    let is_plugin_child = marker
        .strip_prefix("claude-code_")
        .and_then(|rest| rest.strip_suffix("_harness"))
        .is_some_and(|version| {
            !version.is_empty()
                && version
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.')
        });
    is_plugin_child
        && ![
            "CLAUDECODE",
            "CLAUDE_PROJECT_DIR",
            "CODEX_THREAD_ID",
            "CODEX_SESSION_ID",
            "PI_SESSION_ID",
        ]
        .iter()
        .any(|key| std::env::var_os(key).is_some_and(|s| !s.is_empty()))
        && on_own_terminal()
}
/// Whether stdin and stderr are this process's controlling terminal, with this
/// process in front on it. A pseudo-terminal the caller merely opened is not.
#[cfg(unix)]
fn on_own_terminal() -> bool {
    // tcgetpgrp answers only for the caller's controlling terminal.
    unsafe {
        let group = libc::getpgrp();
        libc::tcgetpgrp(libc::STDIN_FILENO) == group
            && libc::tcgetpgrp(libc::STDERR_FILENO) == group
    }
}
#[cfg(not(unix))]
fn on_own_terminal() -> bool {
    false
}
/// Who answers the prompt: the person at a handed terminal, else the caller.
fn prompt_reviewer(caller: &Authority) -> (Authority, bool) {
    if handed_terminal() {
        let reviewer = Authority::HumanReview {
            agent: caller.agent().into(),
            engine: caller.engine().into(),
        };
        (reviewer, true)
    } else {
        (caller.clone(), false)
    }
}
/// Spells out what a terminal would act on or draw as nothing.
pub fn visible(text: &str) -> String {
    static HIDDEN: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    HIDDEN
        .get_or_init(|| {
            regex::Regex::new(
                r"[[\p{Cc}\p{Cf}\p{Zl}\p{Zp}\p{Default_Ignorable_Code_Point}]--[\n\t]]",
            )
            .expect("fixed pattern")
        })
        .replace_all(text, |found: &regex::Captures| {
            found[0].chars().map(|c| format!("\\u{{{:x}}}", c as u32)).collect::<String>()
        })
        .into_owned()
}
/// Stored text, indented so that none of it starts a line of its own.
fn quoted(text: &str) -> String {
    format!("  {}", visible(text).replace('\n', "\n  "))
}
/// One short line from the terminal. `fresh` is for a terminal that may carry
/// keys meant for something else: what was typed before the question was out is
/// dropped, and the answer must be a whole line.
fn answer(question: &str, fresh: bool) -> Result<String> {
    let mut stderr = io::stderr().lock();
    writeln!(stderr, "{question}")?;
    stderr.flush()?;
    drop(stderr);
    let mut line = Vec::new();
    if fresh {
        discard_typed()?;
        read_unbuffered(&mut line)?;
        if line.last() != Some(&b'\n') {
            return Err(Error::InvalidRequest);
        }
    } else {
        io::stdin().lock().take(17).read_until(b'\n', &mut line)?;
    }
    if line.len() > 16 {
        return Err(Error::InvalidRequest);
    }
    Ok(std::str::from_utf8(&line)
        .map_err(|_| Error::InvalidRequest)?
        .trim()
        .to_owned())
}
#[cfg(unix)]
fn discard_typed() -> Result<()> {
    unsafe {
        // The question has to be on screen before earlier keys are dropped.
        libc::tcdrain(libc::STDERR_FILENO);
        if libc::tcflush(libc::STDIN_FILENO, libc::TCIFLUSH) != 0 {
            return Err(Error::Unavailable);
        }
    }
    Ok(())
}
#[cfg(not(unix))]
fn discard_typed() -> Result<()> {
    Ok(())
}
/// Reads straight from the descriptor, so no key waits in a buffer that
/// `discard_typed` cannot reach.
#[cfg(unix)]
fn read_unbuffered(line: &mut Vec<u8>) -> Result<()> {
    use std::os::fd::FromRawFd;
    // SAFETY: stdin stays open; ManuallyDrop never closes it.
    let mut stdin = std::mem::ManuallyDrop::new(unsafe {
        std::fs::File::from_raw_fd(libc::STDIN_FILENO)
    });
    let mut byte = [0];
    while line.len() <= 16 && stdin.read(&mut byte)? == 1 {
        line.push(byte[0]);
        if byte[0] == b'\n' {
            break;
        }
    }
    Ok(())
}
#[cfg(not(unix))]
fn read_unbuffered(line: &mut Vec<u8>) -> Result<()> {
    io::stdin().lock().take(17).read_until(b'\n', line)?;
    Ok(())
}
/// A handed terminal goes back to the chat as this process ends, so a failure
/// stays on screen until it has been read.
fn hold_failure(outcome: &Result<Option<Value>>) {
    let message = match outcome {
        Err(error) => format!("not applied: {}", error.code()),
        Ok(Some(value)) if value["error"].is_string() => {
            let error = value["error"].as_str().unwrap_or_default();
            if value["may_have_applied"] == true || error == "may_have_applied" {
                format!("may have applied, check before retrying: {error}")
            } else if value["applied"] == true {
                format!("applied, but not finished: {error}")
            } else if error == "over_cap" {
                "not applied: over_cap, that memory is full. Free space first".into()
            } else {
                format!("not applied: {error}")
            }
        }
        _ => return,
    };
    let _ = answer(&format!("lore-rs: {message}. Press Enter to return."), true);
}
/// Shows one belief whole and takes the answer at the prompt. The change is
/// bound to the claim shown: a belief that moved meanwhile is refused.
fn belief_prompt(cfg: &Config, req: &Value, auth: &Authority) -> Result<Option<Value>> {
    auth.require_review()?;
    // Nobody can answer for a belief they were not shown.
    if !io::stderr().is_terminal() {
        return Err(Error::Untrusted);
    }
    let shown = crate::beliefs::review(cfg, req)?;
    let text = |key: &str| shown[key].as_str().unwrap_or_default();
    // The trail is paged oldest first; the prompt ends on the newest records.
    let mut trail = Vec::new();
    let mut more = true;
    // The evidence op stops at an offset of 10000.
    while more && trail.len() <= 9950 {
        let page = crate::beliefs::evidence(
            cfg,
            &json!({"cwd":req["cwd"],"belief_id":req["belief_id"],"offset":trail.len(),"limit":50}),
        )?;
        let rows = page.as_array().cloned().unwrap_or_default();
        more = rows.iter().any(|row| row["trail_truncated"] == true);
        trail.extend(rows);
    }
    let mut stderr = io::stderr().lock();
    let older = trail.len().saturating_sub(5);
    writeln!(stderr, "evidence: {} records, {older} older not shown", trail.len())?;
    if more {
        writeln!(stderr, "warning: there is more evidence; the newest records are not shown")?;
    }
    for row in &trail[older..] {
        let field = |key: &str| row[key].as_str().unwrap_or_default();
        writeln!(stderr, "  {}", visible(field("created")))?;
        writeln!(stderr, "{}", quoted(field("note")))?;
    }
    writeln!(stderr, "\nbelief {} · {}", shown["id"], visible(text("subject")))?;
    writeln!(stderr, "{}", quoted(text("claim")))?;
    // Named again under a claim long enough to push the first line away.
    writeln!(stderr, "(belief {} · {})\n", shown["id"], visible(text("subject")))?;
    drop(stderr);
    let question = "a = accept (record it as confirmed); r = reject (retract it); c = cancel";
    let (action, note) = match answer(question, true)?.as_str() {
        "a" => ("confirmed", "Accepted by user at the lore-rs prompt"),
        "r" => ("retract", "Rejected by user at the lore-rs prompt"),
        "c" | "" => return Ok(None),
        _ => return Err(Error::InvalidRequest),
    };
    let request = json!({"cwd":req["cwd"],"belief_id":req["belief_id"],"action":action,"note":note,
        "expected":{"uid":shown["uid"],"subject":shown["subject"],"claim_sha256":shown["claim_sha256"]}});
    crate::beliefs::action(cfg, &request, auth).map(Some)
}
fn output(value: Value) -> Result<()> {
    let mut bytes = if let Some(s) = value.as_str() {
        s.as_bytes().to_vec()
    } else {
        serde_json::to_vec_pretty(&value).map_err(|_| Error::Unavailable)?
    };
    if bytes.len() > crate::MAX_FRAME_BYTES {
        return Err(Error::TooLarge);
    }
    if !bytes.ends_with(b"\n") {
        bytes.push(b'\n')
    }
    io::stdout().lock().write_all(&bytes)?;
    Ok(())
}
fn scoped_belief_proposal(mut item: Value, subject: &str) -> Value {
    item["subject"] = json!(subject);
    if let Some(project) = subject.strip_prefix("project:") {
        item["project"] = json!(project);
    }
    item
}
fn parse(args: &[String]) -> Result<(Value, Vec<String>)> {
    let mut req = json!({"cwd":std::env::current_dir()?});
    let mut positional = Vec::new();
    let mut index = 0;
    while index < args.len() {
        let arg = &args[index];
        if arg == "--" {
            positional.extend_from_slice(&args[index + 1..]);
            break;
        }
        if let Some(key) = arg.strip_prefix("--") {
            if key == "json" && !args.get(index + 1).is_some_and(|s| s.starts_with('{')) {
                req["output_json"] = json!(true);
                index += 1;
                continue;
            }
            if key == "json" {
                let raw = args.get(index + 1).ok_or(Error::InvalidRequest)?;
                if raw.len() > crate::MAX_FRAME_BYTES {
                    return Err(Error::TooLarge);
                }
                let object: Value = serde_json::from_str(raw).map_err(|_| Error::InvalidRequest)?;
                for (k, v) in object.as_object().ok_or(Error::InvalidRequest)? {
                    req[k] = v.clone()
                }
                index += 2;
                continue;
            }
            let key = match key {
                "from" => "from_seq",
                "depth" => "hops",
                other => other,
            }
            .replace('-', "_");
            let value =
                if key == "live" && !args.get(index + 1).is_some_and(|s| !s.starts_with('-')) {
                    json!("")
                } else if matches!(
                    key.as_str(),
                    "force"
                        | "all"
                        | "dry_run"
                        | "browser"
                        | "merge"
                        | "index"
                        | "beliefs"
                        | "apply"
                        | "replace_foreign_key"
                        | "latest"
                        | "foreground"
                        | "full"
                        | "incremental"
                        | "list"
                        | "cluster"
                        | "include_dormant"
                        | "history"
                        | "asserted"
                        | "mermaid"
                        | "no_open"
                        | "actions"
                        | "failed"
                        | "verify"
                ) {
                    json!(true)
                } else {
                    index += 1;
                    let raw = args.get(index).ok_or(Error::InvalidRequest)?;
                    if matches!(key.as_str(), "expected" | "ids" | "exclude_ids" | "payload") {
                        serde_json::from_str(raw).map_err(|_| Error::InvalidRequest)?
                    } else if matches!(
                        key.as_str(),
                        "limit"
                            | "offset"
                            | "belief_id"
                            | "src"
                            | "dst"
                            | "hops"
                            | "cap"
                            | "confidence"
                            | "spawn_depth"
                            | "port"
                            | "from_seq"
                            | "sample"
                            | "threshold"
                            | "max_edges"
                            | "workers"
                            | "jobs"
                            | "context"
                            | "trunc"
                            | "max_hops"
                            | "belief"
                            | "dropped"
                            | "max_nodes"
                            | "max_clusters"
                    ) {
                        serde_json::from_str(raw).map_err(|_| Error::InvalidRequest)?
                    } else {
                        json!(raw)
                    }
                };
            if req.get(&key).is_some() && key != "cwd" {
                if matches!(key.as_str(), "project" | "subject" | "rel" | "kind") {
                    let old = req[&key].clone();
                    let mut values = if let Some(a) = old.as_array() {
                        a.clone()
                    } else {
                        vec![old]
                    };
                    values.push(value);
                    req[&key] = json!(values);
                    index += 1;
                    continue;
                }
                return Err(Error::InvalidRequest);
            }
            req[key] = value;
        } else {
            positional.push(arg.clone())
        }
        index += 1
    }
    Ok((req, positional))
}
fn validate_flags(group: &str, sub: &str, req: &Value) -> Result<()> {
    if group == "request" {
        return Ok(());
    }
    let extra = match (group,sub) {
        ("memory", "add"|"replace"|"remove") => "scope host match text",
        ("memory", "move") => "scope host match to to_scope to_machine",
        ("memory", _) => "scope host",
        ("filemap", "add"|"replace"|"remove") => "path purpose match action",
        ("filemap", _) => "",
        ("belief", "list"|"search") => "subject all include_dormant query limit",
        ("belief", "add"|"insert") => "subject confidence evidence claim",
        ("belief", "retract") => "belief_id reason",
        ("belief", "dedup-report")|("crosscheck", _) => "threshold",
        ("belief", _) | ("evidence",_) => "belief_id limit",
        ("graph", "derive") => "subject all max_edges model dry_run engine",
        ("graph", "context") => "prompt cap hops",
        ("graph", "edge") => "src dst rel source session_id note",
        ("graph",_) => "belief belief_id src dst hops max_hops rel history limit out mermaid no_open max_nodes max_clusters",
        ("search",_) => "query all limit actions",
        ("session",_) => "session_id grep context limit trunc offset actions call",
        ("index",_) => "force live",
        ("history",_) => "limit offset prefix session_id",
        ("review",_) => "transcript latest foreground dry_run workers full incremental engine session_id model expected_source provider_thread",
        ("backfill",_) => "project list jobs force dry_run",
        ("pending",_) => "pid all cluster limit cursor",
        ("approve"|"reject",_) => "pid expected",
        ("consult"|"ask"|"dialectic",_) => "query limit",
        ("outcome",_) => "belief_id event source note",
        ("skills",_) => "prompt limit pid suite sha256 kind",
        ("events", "append") => "session kind writer ts",
        ("events", _) => "session kind failed since limit before verify",
        ("tool-evidence", "hook") => "engine event",
        ("tool-evidence", "list") => "belief recipe before limit",
        ("tool-evidence", "link") => "belief recipe",
        ("trace",_) => "transcript session_id engine sha256 policy plan_sha256 plan",
        ("codegraph", "cleanup-plan"|"cleanup-apply") => "plan_sha256 plan reviewed_orphan_keys",
        ("dream",_) => "dry_run engine",
        ("audit",_) => "sample",
        ("project", "move") => "old new dry_run",
        ("reset",_) => "force index beliefs dry_run",
        ("setup"|"teardown",_) => "dry_run",
        ("motd",_) => "limit",
        ("config",_) => "var value",
        ("sync", "serve") => "bind port",
        ("sync",_) => "apply replace_foreign_key peer from_seq merge path",
        _ => "",
    };
    for key in req.as_object().ok_or(Error::InvalidRequest)?.keys() {
        if !matches!(key.as_str(), "cwd" | "output_json")
            && !extra.split_whitespace().any(|allowed| allowed == key)
        {
            eprintln!(
                "unsupported option --{} for {} {}",
                key.replace('_', "-"),
                group,
                sub
            );
            return Err(Error::InvalidRequest);
        }
    }
    Ok(())
}
fn pos(req: &mut Value, name: &str, p: &[String], join: bool) -> Result<()> {
    if req.get(name).is_none() {
        let value = if join {
            p.join(" ")
        } else {
            p.first().cloned().ok_or(Error::InvalidRequest)?
        };
        if value.is_empty() {
            return Err(Error::InvalidRequest);
        }
        req[name] = json!(value)
    }
    Ok(())
}
/// `pos` keeps a flag-supplied value and ignores positionals; refuse that
/// combination instead, since nothing would read the positionals.
fn no_positionals_beside(req: &Value, name: &str, p: &[String]) -> Result<()> {
    if req.get(name).is_some() && !p.is_empty() {
        return Err(Error::InvalidRequest);
    }
    Ok(())
}
fn id(req: &mut Value, p: &[String]) -> Result<()> {
    if req.get("belief_id").is_none() {
        req["belief_id"] = json!(p
            .first()
            .ok_or(Error::InvalidRequest)?
            .parse::<i64>()
            .map_err(|_| Error::InvalidRequest)?)
    }
    Ok(())
}
pub fn run(args: &[String]) -> Result<()> {
    if args.is_empty()
        || args
            .iter()
            .any(|s| matches!(s.as_str(), "--help" | "help" | "-h"))
    {
        return output(json!(HELP));
    }
    if matches!(args[0].as_str(), "--version" | "version") {
        return output(json!(env!("CARGO_PKG_VERSION")));
    }
    let timeout = if args[0] == "tool-evidence" && args.get(1).is_some_and(|arg| arg == "hook") {
        Duration::from_millis(600)
    } else {
        Duration::from_secs(3)
    };
    let cfg = Config::from_env(timeout)?;
    if args[0] == "hook" {
        return hook(&cfg, &args[1..]);
    }
    if args[0] == "mcp" {
        return mcp(&cfg, &args[1..]);
    }
    let group = args[0].as_str();
    let grouped = matches!(
        group,
        "memory"
            | "filemap"
            | "belief"
            | "graph"
            | "history"
            | "skills"
            | "sync"
            | "config"
            | "pending"
            | "project"
            | "trace"
            | "codegraph"
            | "tool-evidence"
            | "events"
    );
    let (sub, tail) = if grouped && args.get(1).is_some_and(|s| !s.starts_with('-')) {
        (args[1].as_str(), &args[2..])
    } else {
        ("", &args[1..])
    };
    let (mut req, p) = parse(tail)?;
    let auth = authority();
    validate_flags(group, sub, &req)?;
    if ((group == "config" && !matches!(sub, "" | "show"))
        || (group == "sync"
            && (matches!(sub, "login" | "classes") && !p.is_empty() || req["apply"] == true)))
        && !auth.may_write()
    {
        return Err(Error::Untrusted);
    }
    let personal = match (group, sub) {
        ("config", "set" | "unset") => req["var"].as_str().or_else(|| p.first().map(String::as_str)),
        ("sync", "login") => Some("LORE_SYNC_TOKEN"),
        _ => None,
    };
    if let Some(var) = personal.filter(|var| person_only(var)) {
        if auth.require_review().is_err() {
            eprintln!("lore-rs: only a person can change {var}: run this in your own terminal");
            return Err(Error::Untrusted);
        }
    }
    let mut core = Core::new(cfg.clone(), auth.clone());
    let value = match (group, sub) {
        ("tool-evidence", "hook") if p.is_empty() => {
            if crate::tool_evidence::enabled(&cfg) {
                let mut raw = Vec::new();
                io::stdin()
                    .lock()
                    .take(crate::MAX_FRAME_BYTES as u64 + 1)
                    .read_to_end(&mut raw)?;
                if raw.len() > crate::MAX_FRAME_BYTES {
                    return Err(Error::TooLarge);
                }
                let input = serde_json::from_slice(&raw).map_err(|_| Error::InvalidRequest)?;
                let engine = req["engine"].as_str().ok_or(Error::InvalidRequest)?;
                let event = req["event"].as_str().ok_or(Error::InvalidRequest)?;
                crate::tool_evidence::hook(&cfg, engine, event, &input)?;
            }
            json!({})
        }
        ("tool-evidence", "list") if p.is_empty() => crate::tool_evidence::list(&cfg, &req)?,
        ("tool-evidence", "link") if p.len() == 1 => {
            req["observation_id"] = json!(p[0].parse::<i64>().map_err(|_| Error::InvalidRequest)?);
            crate::tool_evidence::link(&cfg, &req, &auth)?
        }
        ("events", "") if p.is_empty() => crate::events::events(&cfg, &req)?,
        ("events", "append") if p.is_empty() => {
            // The payload is the one thing read from stdin, bounded before it
            // is parsed. It is not a human's review: the caller class is
            // recorded with the event, and nothing is staged.
            let mut raw = Vec::new();
            io::stdin()
                .lock()
                .take(crate::events::MAX_INPUT_BYTES as u64 + 1)
                .read_to_end(&mut raw)?;
            if raw.len() > crate::events::MAX_INPUT_BYTES {
                return Err(Error::TooLarge);
            }
            let payload: Value = serde_json::from_slice(&raw).map_err(|_| Error::InvalidRequest)?;
            let stored = crate::events::append(&cfg, &req, &auth, &payload)?;
            if req["output_json"] == true {
                stored
            } else {
                stored["id"].clone()
            }
        }
        ("trace", "retention-plan") => crate::retention::plan(&cfg, &req)?,
        ("trace", "retention-apply") => crate::retention::apply(&cfg, &req, &auth)?,
        ("codegraph", kind @ ("file" | "symbol" | "imports" | "calls" | "modules")) => {
            let [value] = p.as_slice() else {
                return Err(Error::InvalidRequest);
            };
            use doxa_codegraph::Query;
            let query = match kind {
                "file" => Query::File(value.clone()),
                "symbol" => Query::Symbol(value.clone()),
                "imports" => Query::Imports(value.clone()),
                "calls" => Query::Calls(value.clone()),
                _ => Query::Modules(value.clone()),
            };
            let answer = doxa_codegraph::query(crate::gate::cwd(&req)?, query).map_err(|message| {
                if let Ok(message) = crate::scrub::scrub(&message) {
                    eprintln!("lore-rs: codegraph: {message}");
                }
                Error::Unavailable
            })?;
            let value = serde_json::to_value(answer).map_err(|_| Error::Unavailable)?;
            crate::scrub::scrub_json_with_digests(&value, &[
                "sha256", "source_sha256", "requested_source_sha256", "scan_input_sha256",
                "python_scan_input_sha256", "target_sha256", "conditional_candidate_sha256",
                "structural_candidate_sha256",
            ])?
        }
        ("codegraph", "cleanup-plan") => crate::codegraph_snapshot::cleanup_plan(&cfg, &req)?,
        ("codegraph", "cleanup-apply") => crate::codegraph_snapshot::cleanup_apply(&cfg, &req, &auth)?,
        ("trace", "capture") => crate::diagnostics::capture(&cfg, &req)?,
        ("trace", "show") => {
            pos(&mut req, "sha256", &p, false)?;
            crate::diagnostics::show(&cfg, &req)?
        }
        ("snapshot" | "inject", _) => crate::context::snapshot(&cfg, &req)?,
        ("refresh", _) => crate::context::refresh(&cfg, &req)?,
        ("memory", "show" | "entries" | "list") => {
            if req.get("scope").is_some() {
                crate::memory::entries(&cfg, &req)?
            } else {
                let mut out = json!({});
                for scope in ["user", "project", "machine"] {
                    req["scope"] = json!(scope);
                    out[scope] = crate::memory::entries(&cfg, &req)?
                }
                out
            }
        }
        ("memory", "review") => crate::memory::review(&cfg, &req)?,
        ("memory", "usage") => crate::memory::usage(&cfg, &req)?,
        ("memory", action @ ("add" | "replace" | "remove" | "move")) => {
            req["action"] = json!(action);
            // The entry to change is named only by --match. Text stays
            // variadic as in bin/lore.py, so a positional is never the match:
            // refuse one where it can only be a misplaced match (or a text
            // already given as --text) instead of dropping it unread.
            if matches!(action, "add" | "replace") {
                no_positionals_beside(&req, "text", &p)?;
                pos(&mut req, "text", &p, true)?
            } else if !p.is_empty() {
                return Err(Error::InvalidRequest);
            }
            if let Some(to) = req.get("to_machine").cloned() {
                req["to_scope"] = json!("machine");
                req["to"] = to
            } else if action == "move" && req.get("to").is_some() {
                req["to_scope"] = json!("project");
                req["to"] = json!(crate::standalone_ops::resolve_destination(
                    &cfg,
                    req["to"].as_str().ok_or(Error::InvalidRequest)?
                )?);
            }
            crate::memory::direct_action(&cfg, &req, &auth)?
        }
        ("filemap", "show") => crate::filemap::show(&cfg, &req)?,
        ("filemap", action @ ("add" | "replace" | "remove")) => {
            req["action"] = json!(action);
            // As for memory: a positional on remove can only be a misplaced
            // --match, so it is refused rather than silently dropped.
            if action == "remove" && !p.is_empty() {
                return Err(Error::InvalidRequest);
            }
            if action != "remove" {
                no_positionals_beside(&req, "path", &p)?;
                pos(&mut req, "path", &p, false)?;
                pos(&mut req, "purpose", p.get(1..).unwrap_or(&[]), true)?
            }
            crate::filemap::action(&cfg, &req, &auth)?
        }
        ("belief", "list") => crate::standalone_ops::belief_list(&cfg, &req, false)?,
        ("belief", "search") => {
            pos(&mut req, "query", &p, true)?;
            crate::standalone_ops::belief_list(&cfg, &req, true)?
        }
        ("belief", "show" | "review") => {
            id(&mut req, &p)?;
            if sub == "review" {
                crate::beliefs::review(&cfg, &req)?
            } else {
                crate::standalone_ops::belief_show(&cfg, &req)?
            }
        }
        ("belief", "add" | "insert") => {
            pos(&mut req, "claim", &p, true)?;
            if req.get("subject").is_none() {
                req["subject"] = json!(format!(
                    "project:{}",
                    config::project_slug(crate::gate::cwd(&req)?)
                ))
            } else if req["subject"] == "project" {
                req["subject"] = json!(format!(
                    "project:{}",
                    config::project_slug(crate::gate::cwd(&req)?)
                ))
            }
            if req.get("confidence").is_none() {
                req["confidence"] = json!(0.8)
            }
            // The store and a proposal call it the note of the evidence record.
            if let Some(why) = req.as_object_mut().and_then(|fields| fields.remove("evidence")) {
                req["note"] = why;
            }
            if auth.may_write() {
                crate::beliefs::insert(&cfg, &req, &auth)?
            } else {
                let subject = req["subject"].as_str().ok_or(Error::InvalidRequest)?;
                let mut item = json!({"kind":"belief","claim":req["claim"],"confidence":req["confidence"],"cwd":req["cwd"]});
                if let Some(why) = req.get("note") {
                    item["note"] = why.clone();
                }
                let pid = crate::gate::stage(&cfg, &scoped_belief_proposal(item, subject), &auth)?;
                json!({"status":"staged","pid":pid})
            }
        }
        ("belief", "retract") => {
            id(&mut req, &p)?;
            if req.get("reason").is_none() {
                req["reason"] = json!("manually retracted")
            }
            if auth.may_write() {
                crate::beliefs::retract(&cfg, &req, &auth)?
            } else {
                let reviewed = crate::beliefs::review(&cfg, &req)?;
                let subject = reviewed["subject"].as_str().ok_or(Error::InvalidRequest)?;
                let pid = crate::gate::stage(
                    &cfg,
                    &scoped_belief_proposal(json!({"kind":"belief","action":"retract","id":req["belief_id"],"belief_uid":reviewed["uid"],"claim":reviewed["claim"],"reason":req["reason"],"cwd":req["cwd"]}), subject),
                    &auth,
                )?;
                json!({"status":"staged","pid":pid})
            }
        }
        ("belief", "edges") => {
            id(&mut req, &p)?;
            crate::standalone_graph::edges(&cfg, &req)?
        }
        ("evidence", _) => {
            id(&mut req, &p)?;
            crate::beliefs::evidence(&cfg, &req)?
        }
        (
            "graph",
            mode @ ("stats" | "neighbours" | "path" | "paths" | "communities" | "components"
            | "degree" | "html"),
        ) => {
            if mode == "neighbours" {
                id(&mut req, &p)?;
            }
            if mode == "html" && req.get("belief").is_some() {
                req["belief_id"] = req["belief"].clone();
            }
            if mode == "path" || mode == "paths" {
                for (field, position) in [("src", 0), ("dst", 1)] {
                    if req.get(field).is_none() {
                        req[field] = json!(p
                            .get(position)
                            .ok_or(Error::InvalidRequest)?
                            .parse::<i64>()
                            .map_err(|_| Error::InvalidRequest)?);
                    }
                }
            }
            crate::standalone_graph::view(&cfg, &req, mode)?
        }
        ("graph", "context") => crate::context::graph_context_op(&cfg, &req)?,
        ("graph", "backfill") => crate::graph::backfill(&cfg, &req, &auth)?,
        ("graph", "edge") => crate::graph::edge_insert(&cfg, &req, &auth)?,
        ("search", _) => {
            pos(&mut req, "query", &p, true)?;
            if req["actions"] == true {
                crate::tool_actions::search(&cfg, &req)?
            } else {
                crate::standalone_ops::search(&cfg, &req)?
            }
        }
        ("session", _) => {
            pos(&mut req, "session_id", &p, false)?;
            match (req["actions"] == true, req.get("call").is_some()) {
                (true, true) => return Err(Error::InvalidRequest),
                (true, false) => crate::tool_actions::session_actions(&cfg, &req)?,
                (false, true) => crate::tool_actions::call(&cfg, &req)?,
                (false, false) => crate::standalone_ops::session(&cfg, &req)?,
            }
        }
        ("index", _) => {
            if let Some(path) = req["live"].as_str() {
                crate::standalone_ops::live_index(&cfg, path)?
            } else {
                crate::index::index(&cfg, &req)?
            }
        }
        ("history", "recent" | "") => crate::history::recent(&cfg, &req)?,
        ("history", "prefix") => {
            pos(&mut req, "prefix", &p, false)?;
            crate::history::prefix(&cfg, &req)?
        }
        ("history", "metadata") => crate::history::metadata(&cfg, &req)?,
        ("pending", "" | "list") => crate::standalone_ops::pending_list(&cfg, &req)?,
        ("pending", "page") => crate::pending_page::list(&cfg, &req)?,
        ("pending", "show") => {
            pos(&mut req, "pid", &p, false)?;
            crate::pending::show(&cfg, &req)?
        }
        (decision @ ("approve" | "reject"), _) => {
            if p.len() > 1 {
                return Err(Error::InvalidRequest);
            }
            pos(&mut req, "pid", &p, false)?;
            req["decision"] = json!(decision);
            req["op"] = json!("resolve_reviewed_v1");
            if req.get("expected").is_some() {
                core.execute(&req)?
            } else {
                // LORE's own prompt: the one place a handed terminal counts.
                let (reviewer, handed) = prompt_reviewer(&auth);
                let decided = terminal_review(&cfg, &mut req, &reviewer, handed).and_then(|proceed| {
                    if !proceed {
                        return Ok(None);
                    }
                    Core::new(cfg.clone(), reviewer.clone())
                        .execute(&req)
                        .map(Some)
                });
                if handed {
                    hold_failure(&decided);
                }
                match decided? {
                    Some(value) => value,
                    None => return output(json!({"status":"cancelled"})),
                }
            }
        }
        ("belief", "decide") => {
            id(&mut req, &p)?;
            let (reviewer, handed) = prompt_reviewer(&auth);
            let decided = belief_prompt(&cfg, &req, &reviewer);
            if handed {
                hold_failure(&decided);
            }
            decided?.unwrap_or_else(|| json!({"status":"cancelled"}))
        }
        ("consult", _) => {
            pos(&mut req, "query", &p, true)?;
            crate::standalone_ops::consult(&cfg, &req, false)?
        }
        ("ask" | "dialectic", _) => {
            pos(&mut req, "query", &p, true)?;
            crate::standalone_ops::ask(&cfg, &req)?
        }
        ("outcome", _) => {
            id(&mut req, &p)?;
            if req.get("event").is_none() {
                req["event"] = json!(p.get(1).ok_or(Error::InvalidRequest)?);
            }
            if req.get("source").is_none() {
                req["source"] = json!("user")
            }
            crate::beliefs::outcome(&cfg, &req, &auth)?
        }
        ("skills", "list" | "") => {
            json!({"installed":crate::skills::installed(&cfg)?,"learned":crate::skills::learned(&cfg)?})
        }
        ("skills", "candidates") => {
            pos(&mut req, "prompt", &p, true)?;
            crate::skills::candidates_op(&cfg, &req)?
        }
        ("skills", "usage") => crate::skills::load_usage(&cfg)?,
        ("skills", "evaluate") => {
            pos(&mut req, "pid", &p, false)?;
            crate::skill_evaluation::evaluate(&cfg, &req, &auth)?
        }
        ("skills", "evaluation") => {
            pos(&mut req, "sha256", &p, false)?;
            crate::skill_evaluation::show(&cfg, &req)?
        }
        ("skills", "artifact") => crate::skill_evaluation::artifact(&cfg, &req)?,
        ("review", _) => {
            own_process_group()?;
            let outcome = crate::standalone_ops::review(&cfg, &req);
            crate::standalone_hooks::note_review(&cfg, req["session_id"].as_str(), &outcome);
            outcome?
        }
        ("backfill", _) => {
            own_process_group()?;
            crate::standalone_ops::backfill(&cfg, &req)?
        }
        ("dream", _) => dream(&cfg, &req)?,
        ("status", _) => status(&cfg, &req)?,
        ("stats", _) => crate::standalone_ops::calibration(&cfg)?,
        ("audit", _) => crate::standalone_ops::audit(&cfg, &req)?,
        ("crosscheck", _) => crate::standalone_ops::duplicates(&cfg, &req, true)?,
        ("belief", "dedup-report") => crate::standalone_ops::duplicates(&cfg, &req, false)?,
        ("graph", "derive") => {
            own_process_group()?;
            crate::standalone_ops::derive_graph(&cfg, &req)?
        }
        ("project", "move") => crate::standalone_ops::relocate(&cfg, &req, &p, &auth)?,
        ("provenance", _) => crate::standalone_ops::provenance(&cfg, &req)?,
        ("reset", _) => crate::standalone_ops::reset(&cfg, &req, &auth)?,
        ("motd", _) => crate::standalone_ops::motd(&cfg, &req)?,
        ("statusline", _) => crate::standalone_ops::statusline(&cfg)?,
        ("teardown", _) => crate::standalone_ops::teardown(&cfg, &req, &auth)?,
        ("doctor", _) => doctor(&cfg, &req)?,
        ("setup", _) => crate::standalone_ops::setup(&cfg, &req, &auth)?,
        ("config", _) => configuration(&cfg, sub, &req, &p)?,
        ("sync", _) => sync(&cfg, sub, &req, &p)?,
        ("request", _) => core.execute(&req)?,
        _ => return Err(Error::InvalidRequest),
    };
    let failed = value["partial"] == true
        || value["error"].is_string()
        || value["failed"].as_u64().unwrap_or(0) > 0
        || value["may_have_applied"].as_u64().unwrap_or(0) > 0
        || (group == "sync" && sub == "import" && value["unverified"].as_u64().unwrap_or(0) > 0);
    output(value)?;
    if failed {
        return Err(Error::MayHaveApplied);
    }
    Ok(())
}
fn terminal_review(
    cfg: &Config,
    req: &mut Value,
    auth: &Authority,
    handed: bool,
) -> Result<bool> {
    auth.require_review()?;
    let review = crate::pending::show(cfg, req)?;
    let withheld = review["withheld"] == true;
    if review["complete"] != true && !withheld {
        return Err(Error::Untrusted);
    }
    let item: Value = serde_json::from_str(review["raw"].as_str().ok_or(Error::InvalidRequest)?)
        .map_err(|_| Error::InvalidRequest)?;
    let mut display = json!({"review":review,"proposal_after":item});
    if item["kind"] == "memory" {
        let mut current = req.clone();
        current["scope"] = item["scope"].clone();
        if let Some(host) = item.get("host") {
            current["host"] = host.clone();
        }
        let scope =
            crate::memory::Scope::parse(item["scope"].as_str().ok_or(Error::InvalidRequest)?)?;
        let key = if scope == crate::memory::Scope::Machine {
            crate::memory::resolve_machine(cfg, item["host"].as_str())
        } else {
            item["project"]
                .as_str()
                .map(str::to_owned)
                .unwrap_or(config::project_slug(crate::gate::cwd(req)?))
        };
        let entries = crate::memory::read_entries(&scope.path(cfg, &key)?)?;
        display["memory_before"] = json!(entries
            .iter()
            .map(|text| crate::scrub::scrub(text))
            .collect::<Result<Vec<_>>>()?);
    } else if item["kind"] == "filemap" {
        display["filemap_before"] = crate::filemap::show(cfg, req)?;
    }
    let text = serde_json::to_string_pretty(&display).map_err(|_| Error::Unavailable)?;
    if text.len() > crate::MAX_FRAME_BYTES {
        return Err(Error::TooLarge);
    }
    let mut stderr = io::stderr().lock();
    writeln!(stderr, "{}", visible(&text))?;
    // The proposal again at the foot, where it is still on screen at the question.
    writeln!(stderr, "\nproposal {}", visible(req["pid"].as_str().unwrap_or_default()))?;
    // Everything that names what would happen; provenance stays above.
    for key in [
        "kind", "action", "scope", "host", "project", "to_scope", "to", "id", "subject",
        "belief_id", "match", "name", "description", "path", "purpose", "body", "reason",
        "text", "claim",
    ] {
        let value = match &item[key] {
            Value::String(value) if !value.is_empty() => value.clone(),
            Value::Number(value) => value.to_string(),
            _ => continue,
        };
        let head: String = value.chars().take(2000).collect();
        writeln!(stderr, "{key}:\n{}", quoted(&head))?;
        if head.len() < value.len() {
            writeln!(stderr, "  … cut here: read all of it before approving")?;
        }
        if matches!(key, "kind" | "action" | "scope") && !value.is_ascii() {
            writeln!(stderr, "warning: {key} is not plain ASCII, so it is not the word it looks like")?;
        }
    }
    drop(stderr);
    let question = if withheld {
        "This proposal holds text that looks like a secret, or is damaged. It can only be rejected.\nr = reject it; c = cancel"
    } else {
        "a = approve this exact proposal; r = reject it; c = cancel"
    };
    let answer = answer(question, handed)?;
    match answer.as_str() {
        "a" if !withheld => req["decision"] = json!("approve"),
        "r" => req["decision"] = json!("reject"),
        "c" | "" => return Ok(false),
        _ => return Err(Error::InvalidRequest),
    }
    req["expected"] = json!({"sha256":review["sha256"],"inode":review["inode"]});
    Ok(true)
}
fn own_process_group() -> Result<()> {
    #[cfg(unix)]
    {
        if unsafe { libc::getpgrp() } != unsafe { libc::getpid() }
            && unsafe { libc::setpgid(0, 0) } != 0
        {
            return Err(Error::Untrusted);
        }
        Ok(())
    }
    #[cfg(not(unix))]
    {
        Err(Error::Unsupported)
    }
}
fn dream(cfg: &Config, req: &Value) -> Result<Value> {
    let reviewer = Reviewer::for_engine(cfg, req["engine"].as_str())?;
    let authority = Authority::Derived {
        agent: "lore-dream".into(),
        engine: req["engine"].as_str().unwrap_or(reviewer.name()).into(),
    };
    let Some(job) = crate::dream::build(cfg, crate::gate::cwd(req)?, &authority)? else {
        return Ok(json!({"skipped":true}));
    };
    if req["dry_run"] == true {
        return Ok(json!(job.prompt()));
    }
    own_process_group()?;
    let output = reviewer.ask(
        cfg,
        Role::Dreamer,
        req["model"].as_str(),
        job.prompt(),
        std::time::Instant::now() + Duration::from_secs(150),
    )?;
    crate::dream::process(cfg, &job, &output)
}
fn status(cfg: &Config, req: &Value) -> Result<Value> {
    let conn = crate::store::connect(cfg)?;
    let mut counts = json!({});
    for (table, name) in [
        ("beliefs", "beliefs"),
        ("belief_evidence", "evidence"),
        ("sessions", "sessions"),
        ("msg", "messages"),
        ("sync_ops", "ops"),
    ] {
        let n = conn.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| {
            r.get::<_, i64>(0)
        })?;
        counts[name] = json!(n)
    }
    Ok(
        json!({"root":cfg.root,"version":env!("CARGO_PKG_VERSION"),"counts":counts,"memory":crate::memory::usage(cfg,req)?,"pending":crate::pending::ids(cfg)?.len(),"sync":crate::sync::state(cfg)?}),
    )
}
fn doctor(cfg: &Config, req: &Value) -> Result<Value> {
    let mut checks = json!({"native":true,"root_absolute":cfg.root.is_absolute(),"sync_key_configured":cfg.sync.key.is_some(),"version":env!("CARGO_PKG_VERSION"),"runtime":config::runtime(cfg),"transcripts_present":cfg.projects.is_dir(),"stream_index_enabled":cfg.disabled("LORE_STREAM_INDEX"),"mid_session_review_secs":cfg.var("LORE_REVIEW_SECS").ok().and_then(|s|s.parse::<u64>().ok()).filter(|n|*n>0),"refresh_on_change":!cfg.var("LORE_REFRESH_ON_CHANGE").is_ok_and(|v|v=="0")});
    let mut reviewers = json!({});
    for reviewer in Reviewer::ALL {
        reviewers[reviewer.name()] = json!(reviewer.installed(cfg));
    }
    checks["provider_available"] = json!(Reviewer::ALL.into_iter().any(|r| r.installed(cfg)));
    checks["reviewers"] = reviewers;
    checks["reviewer"] = match Reviewer::chosen(cfg) {
        Ok(chosen) => json!(chosen.map_or("auto", Reviewer::name)),
        Err(_) => json!("invalid"),
    };
    let mut reviewed = std::collections::BTreeSet::new();
    match crate::store::read_only(cfg) {
        Ok(conn) => {
            checks["store"] = json!(conn
                .query_row("PRAGMA quick_check", [], |r| r.get::<_, String>(0))
                .unwrap_or_else(|_| "unavailable".into()));
            // Null until `lore index` has kept its first list here.
            checks["index_refused"] = json!(crate::index::refused(&conn).ok());
            let waiting = crate::standalone_ops::synced_without_checkout(cfg, &conn).ok();
            checks["synced_without_checkout"] = json!(waiting);
            checks["synced_checkout_fix"] = json!("lore project move <slug> <path of the checkout>");
            let active = conn.query_row(
                "SELECT count(*) FROM beliefs WHERE status='active'",
                [],
                |r| r.get::<_, i64>(0),
            )?;
            let edges = conn.query_row("SELECT count(*) FROM belief_edges", [], |r| {
                r.get::<_, i64>(0)
            })?;
            let asserted = conn.query_row(
                "SELECT count(*) FROM belief_edges WHERE source='derived'",
                [],
                |r| r.get::<_, i64>(0),
            )?;
            let missing=conn.query_row("SELECT count(*) FROM beliefs b WHERE b.superseded_by IS NOT NULL AND NOT EXISTS(SELECT 1 FROM belief_edges e WHERE e.src=b.id AND e.dst=b.superseded_by AND e.rel='supersedes')",[],|r|r.get::<_,i64>(0))?;
            checks["graph"] = json!({"active":active,"edges":edges,"asserted":asserted,"missing_supersedes":missing,"structural_fix":"lore graph backfill","asserted_preview":"lore graph derive --dry-run"});
            let mut stmt = conn.prepare("SELECT session_id FROM reviewed LIMIT 100001")?;
            for row in stmt.query_map([], |r| r.get::<_, String>(0))? {
                if reviewed.len() >= 100000 {
                    return Err(Error::TooLarge);
                }
                reviewed.insert(row?);
            }
        }
        Err(error) => {
            checks["store"] = json!(error.code());
        }
    }
    let mut backlog = std::collections::BTreeMap::new();
    if cfg.projects.try_exists()? {
        for project in crate::files::directory_names(&cfg.projects, 10000)? {
            let path = cfg.projects.join(&project);
            if !path.is_dir() {
                continue;
            }
            let mut count = 0;
            let names = match crate::files::directory_names(&path, 10000) {
                // `lore index` names a folder it cannot list; the rest counts.
                Err(Error::Unavailable | Error::UnsafePath) => continue,
                names => names?,
            };
            for name in names {
                let Some(id) = Path::new(&name).file_stem().and_then(|n| n.to_str()) else {
                    continue;
                };
                if Path::new(&name).extension().is_some_and(|e| e == "jsonl")
                    && !reviewed.contains(id)
                {
                    count += 1;
                }
            }
            if count > 0 {
                backlog.insert(project.to_string_lossy().to_string(), count);
            }
        }
    }
    checks["unreviewed_backlog"] = json!(backlog);
    checks["background_review"] = crate::standalone_hooks::background_review(cfg);
    checks["misnamed_machine_files"] = json!(crate::memory::misnamed_machines(cfg).ok());
    checks["lore_on_path"] = lore_on_path()?;
    let path = settings()?;
    if path.try_exists()? {
        let data: Value =
            serde_json::from_slice(&crate::files::read_regular(&path, crate::MAX_FRAME_BYTES)?)
                .map_err(|_| Error::InvalidRequest)?;
        checks["auto_memory_enabled"] = data["autoMemoryEnabled"].clone();
        let allow = data["permissions"]["allow"].as_array().cloned().unwrap_or_default();
        let (rules, old) = crate::standalone_ops::permissions()?;
        checks["native_permission_configured"] = json!(rules.iter().all(|r| allow.contains(r)));
        // This one lets an agent run every subcommand; `lore setup` replaces it.
        checks["broad_permission"] = json!(old.iter().any(|rule| allow.contains(rule)));
    }
    let slug = config::project_slug(crate::gate::cwd(req)?);
    let auto = cfg.projects.join(slug).join("memory");
    let count = if auto.try_exists()? {
        crate::files::directory_names(&auto, 10000)?
            .into_iter()
            .filter(|n| {
                n.to_str()
                    .is_some_and(|n| n.ends_with(".md") && !n.starts_with("lore-export-"))
            })
            .count()
    } else {
        0
    };
    checks["auto_memory_source_files"] = json!(count);
    checks["migration_preview"] = json!("lore setup --dry-run");
    Ok(checks)
}

/// What a bare `lore` runs here, which the permission rules rely on. Nothing is
/// started to find out: the first `lore` is this program, a LORE launcher, or
/// something this check cannot vouch for.
fn lore_on_path() -> Result<Value> {
    use std::os::unix::fs::PermissionsExt;
    let version_in = |path: &Path| -> Option<String> {
        let raw = crate::files::read_regular(path, crate::MAX_FRAME_BYTES).ok()?;
        serde_json::from_slice::<Value>(&raw).ok()?["version"].as_str().map(str::to_owned)
    };
    let installed = claude_folder()?.join("plugins/installed_plugins.json");
    let plugin = crate::files::read_regular(&installed, crate::MAX_FRAME_BYTES)
        .ok()
        .and_then(|raw| serde_json::from_slice::<Value>(&raw).ok())
        .and_then(|data| {
            let (_, found) =
                data["plugins"].as_object()?.iter().find(|(id, _)| id.starts_with("lore@"))?;
            found[0]["version"].as_str().map(str::to_owned)
        });
    let path = std::env::var_os("PATH").unwrap_or_default();
    let first = std::env::split_paths(&path).map(|folder| folder.join("lore")).find(|file| {
        file.metadata().is_ok_and(|st| st.is_file() && st.permissions().mode() & 0o111 != 0)
    });
    let Some(first) = first else {
        return Ok(json!({"path":null,"plugin_version":plugin,"warning":null}));
    };
    let real = first.canonicalize()?;
    let root = real.parent().and_then(Path::parent).unwrap_or(Path::new("/"));
    let version = if root.join("rust/lore-core/MIN_CARRIER_VERSION").is_file() {
        version_in(&root.join(".claude-plugin/plugin.json"))
    } else if same_program(&real)? {
        Some(env!("CARGO_PKG_VERSION").to_owned())
    } else {
        None
    };
    let warning = match (&version, &plugin) {
        (None, _) => Some("the first `lore` on the PATH is not this LORE carrier or a LORE launcher"),
        (Some(found), Some(plugin)) if found != plugin => {
            Some("the first `lore` on the PATH has another version than the installed plugin")
        }
        _ => None,
    };
    Ok(json!({"path":first,"version":version,"plugin_version":plugin,"warning":warning}))
}
/// Whether a file is the program that is running, or a copy of it.
fn same_program(path: &Path) -> Result<bool> {
    let own = std::env::current_exe()?.canonicalize()?;
    if own == path {
        return Ok(true);
    }
    Ok(own.metadata()?.len() == path.metadata()?.len()
        && std::fs::read(&own)? == std::fs::read(path)?)
}
fn claude_folder() -> Result<PathBuf> {
    let home = std::env::var_os("HOME").ok_or(Error::Unavailable)?;
    Ok(std::env::var_os("CLAUDE_CONFIG_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(home).join(".claude")))
}
fn settings() -> Result<PathBuf> {
    Ok(claude_folder()?.join("settings.json"))
}
/// Settings that name a program LORE or its launcher starts, that open the
/// write gate, or that say who gets this machine's memory and whose operations
/// it applies. An agent must not change these, whatever it may run unasked.
fn person_only(var: &str) -> bool {
    var.ends_with("_BIN")
        || var.starts_with("LORE_TEAM_")
        || matches!(
            var,
            "LORE_RS" | "LORE_NATIVE_CACHE" | "LORE_WRITE_GATE" | "LORE_SYNC_URL"
                | "LORE_SYNC_AUTH" | "LORE_SYNC_TOKEN" | "LORE_SYNC_HMAC_KEY" | "LORE_SYNC_PEER"
                | "LORE_SYNC_PEER_SECRET" | "LORE_SYNC_PEER_AUTH" | "LORE_SYNC_PEER_ALLOW"
        )
}
fn configuration(cfg: &Config, sub: &str, req: &Value, p: &[String]) -> Result<Value> {
    if matches!(sub, "" | "show") {
        let settings = cfg.settings()?;
        let mut runtime = crate::config::runtime(cfg);
        runtime["caps"] = json!({"user":cfg.user_cap,"project":cfg.project_cap,"machine":cfg.machine_cap,"filemap":cfg.filemap_cap});
        runtime["models"] = json!({"deriver":settings.get("LORE_DERIVER_MODEL").unwrap_or_else(|_|"haiku".into()),"dreamer":settings.get("LORE_DREAMER_MODEL").unwrap_or_else(|_|"sonnet".into()),"dialectic":settings.get("LORE_DIALECTIC_MODEL").ok()});
        for reviewer in [Reviewer::Codex, Reviewer::Antigravity, Reviewer::Omp] {
            runtime["models"][reviewer.name()] = json!({"deriver":reviewer.model(cfg, Role::Deriver),"dreamer":reviewer.model(cfg, Role::Dreamer)});
        }
        runtime["sync"] = json!({"enabled":cfg.sync.enabled,"classes":cfg.sync.classes,"key_configured":cfg.sync.key.is_some(),"hub_configured":settings.get("LORE_SYNC_URL").is_ok_and(|v|!v.is_empty()),"peer_configured":settings.get("LORE_SYNC_PEER").is_ok_and(|v|!v.is_empty())});
        runtime["stream_index"] = json!(settings
            .get("LORE_STREAM_INDEX")
            .is_ok_and(|v| !matches!(v.as_str(), "" | "0")));
        runtime["short_answers"] = json!(crate::context::short_answers(cfg));
        runtime["review_secs"] = json!(settings
            .get("LORE_REVIEW_SECS")
            .ok()
            .and_then(|s| s.parse::<u64>().ok()));
        return Ok(runtime);
    }
    let var = req["var"]
        .as_str()
        .or_else(|| p.first().map(String::as_str))
        .filter(|s| {
            s.starts_with("LORE_")
                && s.bytes()
                    .all(|b| b.is_ascii_uppercase() || b == b'_' || b.is_ascii_digit())
        })
        .ok_or(Error::InvalidRequest)?;
    let path = settings()?;
    let _lock = crate::files::Locks::acquire(
        path.parent().ok_or(Error::UnsafePath)?,
        std::slice::from_ref(&path),
        cfg.timeout,
    )?;
    let mut settings = if path.try_exists()? {
        serde_json::from_slice::<Value>(&crate::files::read_regular(&path, crate::MAX_FRAME_BYTES)?)
            .map_err(|_| Error::InvalidRequest)?
    } else {
        json!({})
    };
    if !settings.is_object() {
        return Err(Error::InvalidRequest);
    }
    if settings.get("env").is_none() {
        settings["env"] = json!({})
    }
    let env = settings["env"]
        .as_object_mut()
        .ok_or(Error::InvalidRequest)?;
    match sub {
        "set" => {
            let value = req["value"]
                .as_str()
                .or_else(|| p.get(1).map(String::as_str))
                .ok_or(Error::InvalidRequest)?;
            if value.len() > 16384 || value.contains('\0') {
                return Err(Error::TooLarge);
            }
            env.insert(var.into(), json!(value));
        }
        "unset" => {
            env.remove(var);
        }
        _ => return Err(Error::InvalidRequest),
    }
    crate::files::atomic_write(
        &path,
        &serde_json::to_vec_pretty(&settings).map_err(|_| Error::Unavailable)?,
    )?;
    Ok(json!({"updated":var,"path":path}))
}
fn absolute(raw: &str) -> Result<PathBuf> {
    let p = PathBuf::from(raw);
    Ok(if p.is_absolute() {
        p
    } else {
        std::env::current_dir()?.join(p)
    })
}
fn sync(cfg: &Config, sub: &str, req: &Value, p: &[String]) -> Result<Value> {
    use crate::sync_network as n;
    match sub {
        "resign" => crate::sync_admin::resign(
            cfg,
            req["apply"] == true,
            req["replace_foreign_key"] == true,
        ),
        "seed" => crate::sync_admin::seed(cfg, req["apply"] == true),
        "status" => crate::sync::state(cfg),
        "bootstrap" => {
            let transport =
                n::bootstrap_target_with_settings(&cfg.settings()?, req["peer"].as_str())?;
            if req["merge"] == true {
                return n::pull(cfg, &transport);
            }
            let conn = crate::store::connect(cfg)?;
            let machine = crate::store::machine_id(&conn)?;
            let beliefs =
                conn.query_row("SELECT count(*) FROM beliefs", [], |r| r.get::<_, i64>(0))?;
            let own = conn.query_row(
                "SELECT count(*) FROM sync_ops WHERE machine_id=? AND applied!=2",
                [machine],
                |r| r.get::<_, i64>(0),
            )?;
            if beliefs > 0
                || own > 0
                || !crate::pending::ids(cfg)?.is_empty()
                || !crate::memory::read_entries(&cfg.root.join("USER.md"))?.is_empty()
            {
                return Err(Error::Changed);
            }
            let projects = cfg.root.join("projects");
            if projects.try_exists()? {
                for name in crate::files::directory_names(&projects, 10000)? {
                    if !crate::memory::read_entries(&projects.join(name).join("MEMORY.md"))?
                        .is_empty()
                    {
                        return Err(Error::Changed);
                    }
                }
            }
            n::pull_from(cfg, &transport, Some(0), false)
        }
        "classes" => {
            let known = [
                "memory",
                "filemap",
                "beliefs",
                "pending",
                "skills",
                "sessions",
                "transcripts",
                "tabsets",
                "worktrees",
                "skill_usage",
            ];
            let path = settings()?;
            let mut classes = cfg.sync.classes.clone();
            if path.try_exists()? {
                let data: Value = serde_json::from_slice(&crate::files::read_regular(
                    &path,
                    crate::MAX_FRAME_BYTES,
                )?)
                .map_err(|_| Error::InvalidRequest)?;
                if let Some(raw) = data["env"]["LORE_SYNC_CLASSES"].as_str() {
                    classes = raw
                        .split(',')
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned)
                        .collect();
                }
            }
            for change in p {
                let (action, name) = change.split_at_checked(1).ok_or(Error::InvalidRequest)?;
                if !known.contains(&name) {
                    return Err(Error::InvalidRequest);
                }
                match action {
                    "+" => {
                        classes.insert(name.into());
                    }
                    "-" => {
                        classes.remove(name);
                    }
                    _ => return Err(Error::InvalidRequest),
                };
            }
            let ordered = known
                .iter()
                .filter(|c| classes.contains(**c))
                .copied()
                .collect::<Vec<_>>();
            if !p.is_empty() {
                configuration(
                    cfg,
                    "set",
                    &json!({"var":"LORE_SYNC_CLASSES","value":ordered.join(",")}),
                    &[],
                )?;
            }
            Ok(json!({"classes":ordered,"enabled":cfg.sync.enabled}))
        }
        "login" => {
            let token = p.first().ok_or(Error::InvalidRequest)?;
            configuration(
                cfg,
                "set",
                &json!({"var":"LORE_SYNC_TOKEN","value":token}),
                &[],
            )
        }
        "health" | "whoami" => {
            let t = if let Some(peer) = req["peer"].as_str() {
                n::Transport::peer_with_settings(&cfg.settings()?, peer)?
            } else {
                n::Transport::hub_with_settings(&cfg.settings()?)?
            };
            t.request("GET", sub, &[], None).map_err(|e| {
                eprintln!("{e}");
                Error::Unavailable
            })
        }
        "push" => crate::sync::push(cfg, req["from_seq"].as_i64()),
        "pull" | "" => {
            let targets =
                n::configured_targets_with_settings(&cfg.settings()?, req["peer"].as_str())?;
            let report = n::exchange(cfg, &targets, sub.is_empty())?;
            if let Some(push) = report.get("push") {
                let _ = crate::sync::note_push(cfg, push["error"].as_str(), push["message"].as_str());
            }
            Ok(report)
        }
        "export" | "import" => {
            let path = absolute(
                req["path"]
                    .as_str()
                    .or_else(|| p.first().map(String::as_str))
                    .ok_or(Error::InvalidRequest)?,
            )?;
            if sub == "export" {
                n::export_bundle(cfg, &path)
            } else {
                n::import_bundle(cfg, &path)
            }
        }
        "serve" => {
            let bind = req["bind"].as_str().unwrap_or("127.0.0.1");
            let port = req["port"]
                .as_u64()
                .or_else(|| {
                    cfg.var("LORE_SYNC_PEER_PORT")
                        .ok()
                        .and_then(|p| p.parse().ok())
                })
                .unwrap_or(8765);
            if port > 65535 {
                return Err(Error::InvalidRequest);
            }
            let listener = TcpListener::bind((bind, port as u16))?;
            let address = listener.local_addr()?;
            let server = n::PeerServer::new(cfg.clone(), address.ip().is_loopback())?;
            eprintln!(
                "lore peer listening {address} auth={} secret={}",
                server.auth,
                server.secret.is_some()
            );
            server.serve(listener)?;
            Ok(json!({"stopped":true}))
        }
        _ => Err(Error::Unsupported),
    }
}
/// MCP stdio uses the same catalog, identity and model proposal gate as DOXA.
pub fn mcp(cfg: &Config, args: &[String]) -> Result<()> {
    let (req, p) = parse(args)?;
    if req
        .as_object()
        .ok_or(Error::InvalidRequest)?
        .keys()
        .any(|k| !matches!(k.as_str(), "cwd" | "engine" | "session_id" | "spawn_depth"))
    {
        return Err(Error::InvalidRequest);
    }
    if !p.is_empty() {
        return Err(Error::InvalidRequest);
    }
    let engine = req["engine"].as_str().unwrap_or("claude");
    let session = req["session_id"]
        .as_str()
        .map(str::to_owned)
        .or_else(|| std::env::var("CODEX_THREAD_ID").ok())
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    let identity = json!({"cwd":req["cwd"],"session_id":session,"source_engine":engine,"spawn_depth":req["spawn_depth"].as_u64().unwrap_or(0),"lore":true});
    let mut tools = crate::agents::AgentOperators::default();
    tools.execute(cfg, &json!({"op":"agent_catalog_v1","identity":identity}))?;
    let mut input = io::stdin().lock();
    let mut stdout = io::stdout().lock();
    loop {
        let mut raw = Vec::new();
        let len = input.by_ref().take(65537).read_until(b'\n', &mut raw)?;
        if len == 0 {
            return Ok(());
        }
        if len > 65536 || !raw.ends_with(b"\n") {
            return Err(Error::TooLarge);
        }
        let request: Value = serde_json::from_slice(&raw).map_err(|_| Error::InvalidRequest)?;
        if request["jsonrpc"] != "2.0" || !request.is_object() {
            return Err(Error::InvalidRequest);
        }
        if request.get("id").is_none() {
            continue;
        }
        let id = request["id"].clone();
        if !id.is_string() && !id.is_number() && !id.is_null() {
            return Err(Error::InvalidRequest);
        }
        let result = match request["method"].as_str() {
            Some("initialize") => Ok(
                json!({"protocolVersion":"2024-11-05","capabilities":{"tools":{"listChanged":false}},"serverInfo":{"name":"lore","version":env!("CARGO_PKG_VERSION")}}),
            ),
            Some("ping") => Ok(json!({})),
            Some("tools/list") => tools
                .execute(cfg, &json!({"op":"agent_catalog_v1","identity":identity}))
                .map(|catalog| json!({"tools":catalog})),
            Some("tools/call") => {
                let value=tools.execute(cfg,&json!({"op":"agent_tool_v1","identity":identity,"name":request["params"]["name"],"arguments":request["params"]["arguments"]})).unwrap_or_else(|e|json!({"error":e.code()}));
                let is_error = value["error"].is_string();
                Ok(
                    json!({"content":[{"type":"text","text":serde_json::to_string(&value).map_err(|_|Error::Unavailable)?}],"isError":is_error}),
                )
            }
            _ => Err(Error::Unsupported),
        };
        let reply = match result {
            Ok(value) => json!({"jsonrpc":"2.0","id":id,"result":value}),
            Err(e) => json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":e.code()}}),
        };
        let mut bytes = serde_json::to_vec(&reply).map_err(|_| Error::Unavailable)?;
        if bytes.len() > 65536 {
            return Err(Error::TooLarge);
        }
        bytes.push(b'\n');
        stdout.write_all(&bytes)?;
        stdout.flush()?;
    }
}

/// Provider hook adapter: bounded untrusted event data, no provider work on
/// injection or prompt paths. Review admits only canonical owned transcripts.
pub fn hook(cfg: &Config, args: &[String]) -> Result<()> {
    let (options, positional) = parse(args)?;
    if options
        .as_object()
        .ok_or(Error::InvalidRequest)?
        .keys()
        .any(|k| !matches!(k.as_str(), "cwd" | "engine" | "event" | "session_id"))
    {
        return Err(Error::InvalidRequest);
    }
    if !positional.is_empty() {
        return Err(Error::InvalidRequest);
    }
    let engine = options["engine"]
        .as_str()
        .filter(|s| matches!(*s, "claude" | "codex" | "antigravity" | "omp"))
        .ok_or(Error::InvalidRequest)?;
    let event = options["event"]
        .as_str()
        .filter(|s| match engine {
            "antigravity" => matches!(*s, "session-start" | "stop"),
            _ => matches!(*s, "session-start" | "prompt" | "pre-compact" | "session-end"),
        })
        .ok_or(Error::InvalidRequest)?;
    let mut raw = Vec::new();
    io::stdin()
        .lock()
        .take(crate::MAX_FRAME_BYTES as u64 + 1)
        .read_to_end(&mut raw)?;
    if raw.len() > crate::MAX_FRAME_BYTES {
        return Err(Error::TooLarge);
    }
    let input: Value = serde_json::from_slice(&raw).map_err(|_| Error::InvalidRequest)?;
    if !input.is_object() {
        return Err(Error::InvalidRequest);
    }
    if engine == "antigravity" {
        let noop = if event == "stop" {
            json!({"decision":"stop"})
        } else {
            json!({})
        };
        return output(match crate::standalone_hooks::antigravity(cfg, event, &input) {
            Ok(Some(response)) => response,
            Ok(None) => noop,
            Err(error) => {
                eprintln!("lore-rs: Antigravity {event}: {}", error.code());
                noop
            }
        });
    }
    if cfg.var("LORE_SKIP").is_ok_and(|s| !s.is_empty()) {
        return Ok(());
    }
    let cwd = input["cwd"]
        .as_str()
        .or_else(|| options["cwd"].as_str())
        .ok_or(Error::InvalidRequest)?;
    if !Path::new(cwd).is_absolute() || cwd.len() > 4096 {
        return Err(Error::InvalidRequest);
    }
    let session = input["session_id"]
        .as_str()
        .or_else(|| input["thread_id"].as_str())
        .or_else(|| options["session_id"].as_str());
    let mut req = json!({"cwd":cwd,"prompt":input["prompt"].as_str().unwrap_or("")});
    if let Some(session) = session {
        if !config::valid_id(session) {
            return Err(Error::InvalidRequest);
        }
        req["session_id"] = json!(session);
    }
    match event {
        "session-start" => {
            let _ = crate::standalone_hooks::record_project(cfg, Path::new(cwd));
            let _ = crate::standalone_hooks::pull_at_start(cfg, cwd);
            if cfg
                .var("LORE_DISABLE_INJECT")
                .is_ok_and(|s| !matches!(s.as_str(), "" | "0"))
            {
                return Ok(());
            }
            let mut snapshot = crate::context::snapshot_for_engine(cfg, &req, engine)?;
            if let (Some(session), Some(text), "claude") = (session, snapshot.as_str(), engine) {
                let _ = crate::context::started_with(cfg, session, text);
            }
            if engine != "claude" {
                if let Ok(Value::String(graph)) = crate::context::graph_context_op(cfg, &req) {
                    if !graph.is_empty() {
                        let text = snapshot.as_str().ok_or(Error::InvalidRequest)?;
                        snapshot = json!(format!("{text}\n\n{graph}"));
                    }
                }
            }
            output(
                json!({"hookSpecificOutput":{"hookEventName":"SessionStart","additionalContext":snapshot}}),
            )
        }
        "prompt" => {
            if engine != "claude" {
                if cfg.disabled("LORE_DISABLE_INJECT") {
                    return Ok(());
                }
                return match crate::context::graph_context_op(cfg, &req) {
                    Ok(Value::String(graph)) if !graph.is_empty() => output(json!({
                        "hookSpecificOutput": {
                            "hookEventName": "UserPromptSubmit",
                            "additionalContext": graph
                        }
                    })),
                    _ => Ok(()),
                };
            }
            let _ = crate::standalone_hooks::review_at_prompt(cfg, &input, cwd, session, engine);
            if engine == "claude"
                && ["LORE_LIVE_INDEX", "LORE_STREAM_INDEX"]
                    .iter()
                    .any(|name| std::env::var(name).is_ok_and(|s| s == "1"))
            {
                let _ = crate::index::live(cfg, &req);
            }
            req["engine"] = json!(engine);
            let frame = crate::context::refresh(cfg, &req)?;
            if frame.is_null() {
                Ok(())
            } else {
                output(frame)
            }
        }
        "pre-compact" | "session-end" => {
            let sid = session.ok_or(Error::InvalidRequest)?;
            let named = input["transcript_path"]
                .as_str()
                .or_else(|| input["transcript"].as_str())
                .map(PathBuf::from);
            let transcript = if engine == "omp" {
                // A session inside LORE's own folder is one of its reviewers.
                if crate::standalone_hooks::inside_root(cfg, Path::new(cwd)) {
                    return Ok(());
                }
                named.ok_or(Error::InvalidRequest)?
            } else {
                named.unwrap_or_else(|| {
                    cfg.projects
                        .join(config::project_slug(Path::new(cwd)))
                        .join(format!("{sid}.jsonl"))
                })
            };
            if engine == "claude" {
                if let Some(start) = crate::review::started_in(cfg, &transcript) {
                    req["cwd"] = json!(start);
                }
            }
            req["transcript"] = json!(transcript);
            if let Some(proof) = input.get("expected_source") {
                if !proof.is_object() {
                    return Err(Error::InvalidRequest);
                }
                req["expected_source"] = proof.clone();
            }
            if let Some(thread) = input["provider_thread"].as_str() {
                req["provider_thread"] = json!(thread);
            }
            if event == "pre-compact" && cfg.disabled("LORE_DISABLE_PRECOMPACT") {
                return Ok(());
            }
            req["engine"] = json!(engine);
            req["incremental"] = json!(true);
            crate::standalone_hooks::review_in_background(cfg, &req)
        }
        _ => Err(Error::InvalidRequest),
    }
}
