//! Hook payload handling: `keel stop`, `keel event`, `keel context`.
//!
//! Each function takes the raw stdin text and returns the stdout text. The
//! binary prints it and exits 0 whatever happens: a hook that fails must
//! never block or break a session. Garbage input, missing fields, an absent
//! or corrupt database all produce empty output.
use crate::checks::CheckRunner;
use crate::gate::{self, GateCtx, StopInput, Verdict};
use crate::scope;
use crate::state::{self, ApprovedStore, Db, EventRow, Paths};
use crate::util::{cut_chars, scrub_text, Clock};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Busy timeout for the per-call recorder: well inside the hook's 2 s.
pub const EVENT_BUSY_MS: u64 = 1000;
/// Characters of a command or path stored per event.
pub const TARGET_CHARS: usize = 300;
/// Characters of the context injected into the agent (the host allows 10,000).
pub const CONTEXT_CHARS: usize = 1500;

pub struct Runtime<'a> {
    /// The process's working directory, used when the payload has no `cwd`.
    pub cwd: PathBuf,
    pub state_base: Option<PathBuf>,
    /// `KEEL=0`.
    pub disabled: bool,
    pub clock: &'a dyn Clock,
    pub runner: &'a dyn CheckRunner,
    pub eval_budget: Duration,
}

fn parse(stdin: &str) -> Option<Value> {
    let v: Value = serde_json::from_str(stdin.trim()).ok()?;
    v.is_object().then_some(v)
}

fn str_field<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str)
}

fn payload_cwd(rt: &Runtime, v: &Value) -> PathBuf {
    str_field(v, "cwd")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| rt.cwd.clone())
}

fn project(rt: &Runtime, cwd: &Path) -> Option<Paths> {
    let base = rt.state_base.as_ref()?;
    let root = state::find_root(cwd, base)?;
    Some(Paths::new(root, base.clone()))
}

/// Is a value that stands for "something still running" non-empty?
fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Array(a)) => !a.is_empty(),
        Some(Value::Object(o)) => !o.is_empty(),
        Some(Value::Number(n)) => n.as_f64().is_some_and(|x| x != 0.0),
        Some(Value::String(s)) => !s.is_empty(),
    }
}

/// `keel stop`: returns the block JSON, or an empty string to allow.
pub fn stop(rt: &Runtime, stdin: &str) -> String {
    let Some(v) = parse(stdin) else {
        return String::new();
    };
    let Some(paths) = project(rt, &payload_cwd(rt, &v)) else {
        return String::new();
    };
    let input = StopInput {
        last_message: str_field(&v, "last_assistant_message").map(str::to_string),
        background_tasks: truthy(v.get("background_tasks")),
        session_id: str_field(&v, "session_id").unwrap_or("").to_string(),
    };
    let ctx = GateCtx {
        paths: &paths,
        disabled: rt.disabled,
        clock: rt.clock,
        runner: rt.runner,
        eval_budget: rt.eval_budget,
    };
    let decision = gate::decide(&ctx, &input);
    if decision.verdict == Verdict::Error {
        eprintln!(
            "keel: internal error, allowing the stop: {}",
            decision.detail
        );
    }
    match decision.reason {
        Some(reason) if decision.verdict.blocks() => {
            serde_json::json!({"decision": "block", "reason": reason}).to_string()
        }
        _ => String::new(),
    }
}

// ----------------------------------------------------------------- events

fn target_of(input: &Value) -> String {
    for key in [
        "file_path",
        "notebook_path",
        "command",
        "path",
        "pattern",
        "url",
        "query",
        "description",
    ] {
        if let Some(s) = input.get(key).and_then(Value::as_str) {
            // Cap before scrubbing so a huge command is not scrubbed whole,
            // then scrub, then cut: never cut a secret in half first.
            let capped: String = s.chars().take(4096).collect();
            return cut_chars(&scrub_text(&capped), TARGET_CHARS);
        }
    }
    String::new()
}

/// Tools whose `file_path` is a file the agent wrote.
const WRITE_TOOLS: [&str; 4] = ["Write", "Edit", "MultiEdit", "NotebookEdit"];

/// Build the row for a PostToolUse / PostToolUseFailure payload. `place` is
/// the project root and the payload's working directory; with it, the path
/// of a file-writing tool is resolved (before scrubbing) for scope checks.
pub fn event_row(v: &Value, now: i64, place: Option<(&Path, &Path)>) -> Option<EventRow> {
    let tool = str_field(v, "tool_name")?.to_string();
    let failure = str_field(v, "hook_event_name") == Some("PostToolUseFailure")
        || (v.get("error").is_some() && v.get("tool_response").is_none());
    let interrupt = v
        .get("is_interrupt")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let error_raw = str_field(v, "error").unwrap_or("");
    let denied = failure && !interrupt && gate::is_denial(error_raw);
    let error = if failure {
        let capped: String = error_raw.chars().take(4096).collect();
        cut_chars(&scrub_text(&capped), TARGET_CHARS)
    } else {
        String::new()
    };
    let mut scope_path = String::new();
    let mut outside = false;
    if !failure && WRITE_TOOLS.contains(&tool.as_str()) {
        let raw = v
            .get("tool_input")
            .and_then(|i| i.get("file_path").or_else(|| i.get("notebook_path")))
            .and_then(Value::as_str);
        if let (Some(raw), Some((root, cwd))) = (raw, place) {
            let at = scope::locate(root, cwd, raw);
            scope_path = at.abs;
            outside = at.outside;
        }
    }
    Some(EventRow {
        ts: now,
        session_id: cut_chars(str_field(v, "session_id").unwrap_or(""), 80),
        tool: cut_chars(&tool, 80),
        target: v.get("tool_input").map(target_of).unwrap_or_default(),
        outcome: if !failure {
            "ok"
        } else if interrupt {
            "interrupt"
        } else {
            "fail"
        }
        .to_string(),
        denied,
        error,
        scope_path,
        outside,
    })
}

/// `keel event`: record one scrubbed row. Creates nothing for a project that
/// is not gated. Returns nothing to print.
pub fn event(rt: &Runtime, stdin: &str) {
    if rt.disabled {
        return;
    }
    let Some(v) = parse(stdin) else { return };
    let cwd = payload_cwd(rt, &v);
    let Some(paths) = project(rt, &cwd) else {
        return;
    };
    let Some(row) = event_row(&v, rt.clock.now(), Some((&paths.root, &cwd))) else {
        return;
    };
    let Ok(Some(db)) = Db::open_existing(&paths, EVENT_BUSY_MS) else {
        return;
    };
    if let Ok(Some(store)) = ApprovedStore::open_existing(&paths, EVENT_BUSY_MS) {
        if store.is_off().unwrap_or(false) {
            return;
        }
    }
    let Ok(Some(run)) = db.current_run() else {
        return;
    };
    if run.status == "done" {
        return;
    }
    let _ = db.insert_event(&row, run.iteration);
}

// ---------------------------------------------------------------- context

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ContextHook {
    Prompt,
    SessionStart,
}

impl ContextHook {
    pub fn event_name(self) -> &'static str {
        match self {
            ContextHook::Prompt => "UserPromptSubmit",
            ContextHook::SessionStart => "SessionStart",
        }
    }
}

/// The text injected into the agent's context. `None` when inactive.
pub fn context_text(paths: &Paths) -> Option<String> {
    use crate::checks::uncovered_specs;
    use crate::plan::step_state;
    let store = ApprovedStore::open_existing(paths, EVENT_BUSY_MS).ok()??;
    let approval = store.latest().ok()??;
    if store.is_off().ok()? {
        return None;
    }
    let db = Db::open_existing(paths, EVENT_BUSY_MS).ok()??;
    let run = db.current_run().ok()??;
    if run.status == "done" || run.approval_id != approval.id {
        return None;
    }
    let contract = state::parse_approved(&approval).ok()?;
    let samples = db.last_samples(run.id).unwrap_or_default();
    let steps = db.steps().unwrap_or_default();
    let latest = db.latest_spec_status(run.id).unwrap_or_default();

    let mut out = String::new();
    out.push_str(
        "Keel gates this project. The objectives, KPIs, specs and scope below are frozen; \
a human approved them. Plan steps with `keel plan add --title T --spec S1`. \
Your work is checked at every stop.\n",
    );
    for o in &contract.objective {
        out.push_str(&format!("{} {}\n", o.id, cut_chars(&o.text, 100)));
        for k in &o.kpi {
            let last = match samples.get(&k.id) {
                Some(crate::state::LastSample { value: Some(v), .. }) => crate::util::fmt_num(*v),
                _ => "not measured".to_string(),
            };
            out.push_str(&format!(
                "  {} {}: {} (target {} {})\n",
                k.id,
                cut_chars(&k.text, 40),
                last,
                k.target.op,
                crate::util::fmt_num(k.target.value)
            ));
        }
    }
    let uncovered = uncovered_specs(&contract, &steps);
    out.push_str(&format!(
        "Specs: {}{}\n",
        contract.spec_ids().join(", "),
        if uncovered.is_empty() {
            String::new()
        } else {
            format!(" (no step yet: {})", uncovered.join(", "))
        }
    ));
    let open: Vec<_> = steps
        .iter()
        .filter(|s| step_state(s, &latest) == "open")
        .collect();
    if open.is_empty() {
        out.push_str("Open steps: none\n");
    } else {
        out.push_str("Open steps:\n");
        for s in open {
            out.push_str(&format!(
                "  {} {} [{}]\n",
                s.id,
                cut_chars(&s.title, 60),
                s.specs.join(",")
            ));
        }
    }
    if let Ok(crate::gate::Integrity::Mismatch(_)) = gate::verify_contract(paths, &approval) {
        out.push_str("keel.toml differs from the approved contract: run `keel restore`.\n");
    }
    Some(cut_chars(out.trim_end(), CONTEXT_CHARS))
}

/// `keel context --hook prompt|session-start`: the `hookSpecificOutput` JSON,
/// or an empty string when Keel is inactive.
pub fn context(rt: &Runtime, stdin: &str, hook: ContextHook) -> String {
    if rt.disabled {
        return String::new();
    }
    let cwd = parse(stdin)
        .map(|v| payload_cwd(rt, &v))
        .unwrap_or_else(|| rt.cwd.clone());
    let Some(paths) = project(rt, &cwd) else {
        return String::new();
    };
    match context_text(&paths) {
        Some(text) => serde_json::json!({
            "hookSpecificOutput": {
                "hookEventName": hook.event_name(),
                "additionalContext": text
            }
        })
        .to_string(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn background_tasks_truthiness() {
        assert!(!truthy(None));
        assert!(!truthy(Some(&json!([]))));
        assert!(truthy(Some(&json!([{"id": "a"}]))));
        assert!(!truthy(Some(&json!({}))));
        assert!(truthy(Some(&json!(true))));
        assert!(!truthy(Some(&json!(0))));
    }

    #[test]
    fn event_rows_for_success_failure_and_denial() {
        let ok = event_row(
            &json!({"hook_event_name":"PostToolUse","tool_name":"Edit","tool_input":{"file_path":"src/a.rs"},"tool_response":{}}),
            7,
            None,
        )
        .unwrap();
        assert_eq!(
            (
                ok.tool.as_str(),
                ok.target.as_str(),
                ok.outcome.as_str(),
                ok.denied
            ),
            ("Edit", "src/a.rs", "ok", false)
        );

        let denied = event_row(
            &json!({"hook_event_name":"PostToolUseFailure","tool_name":"Bash","tool_input":{"command":"rm x"},"error":"Permission to use Bash has been denied.","is_interrupt":false}),
            7,
            None,
        )
        .unwrap();
        assert!(denied.denied && denied.outcome == "fail");

        let interrupted = event_row(
            &json!({"hook_event_name":"PostToolUseFailure","tool_name":"Bash","tool_input":{"command":"sleep 9"},"error":"denied by user interrupt","is_interrupt":true}),
            7,
            None,
        )
        .unwrap();
        assert!(!interrupted.denied && interrupted.outcome == "interrupt");

        let plain = event_row(
            &json!({"hook_event_name":"PostToolUseFailure","tool_name":"Bash","tool_input":{"command":"false"},"error":"exit status 1"}),
            7,
            None,
        )
        .unwrap();
        assert!(!plain.denied);
        assert!(event_row(&json!({"no_tool": 1}), 1, None).is_none());
    }

    #[test]
    fn long_commands_are_cut_to_300_characters_after_scrubbing() {
        let cmd = format!("echo {}", "\u{e4}".repeat(1000));
        let r = event_row(
            &json!({"tool_name":"Bash","tool_input":{"command": cmd},"tool_response":{}}),
            1,
            None,
        )
        .unwrap();
        assert_eq!(r.target.chars().count(), TARGET_CHARS);
    }

    #[test]
    fn a_secret_in_a_command_or_error_is_scrubbed() {
        let r = event_row(
            &json!({"hook_event_name":"PostToolUseFailure","tool_name":"Bash",
                "tool_input":{"command":"curl -H 'Authorization: Bearer abcdefghijklmnopqrstuvwxyz123456' x"},
                "error":"token=sk-abcdefghijklmnopqrstuvwxyz denied"}),
            1,
            None,
        )
        .unwrap();
        assert!(!r.target.contains("abcdefghijklmnopqrstuvwxyz123456"));
        assert!(!r.error.contains("sk-abcdefghijklmnopqrstuvwxyz"));
        assert!(r.denied);
    }

    #[test]
    fn a_secret_straddling_the_cut_is_still_scrubbed() {
        // The token starts at character 280 and runs past the 300-character cut.
        let cmd = format!(
            "{}Bearer abcdefghijklmnopqrstuvwxyz123456 tail",
            "x ".repeat(138) + "y"
        );
        let r = event_row(
            &json!({"tool_name":"Bash","tool_input":{"command": cmd},"tool_response":{}}),
            1,
            None,
        )
        .unwrap();
        assert!(!r.target.contains("abcdefghijklmnopqrst"), "{}", r.target);
        assert!(!r.target.contains("Bearer abc"), "{}", r.target);
    }

    #[test]
    fn a_write_event_stores_the_resolved_path_only_if_the_scrubber_keeps_it() {
        let d = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(d.path()).unwrap();
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/a.rs"), "x").unwrap();
        let ev = |p: &str| {
            event_row(
                &json!({"tool_name":"Write","tool_input":{"file_path": p},"tool_response":{}}),
                1,
                Some((&root, &root)),
            )
            .unwrap()
        };
        let r = ev("src/a.rs");
        assert_eq!(r.scope_path, root.join("src/a.rs").to_string_lossy());
        assert!(!r.outside);
        let r = ev(&format!("{}/src/../../elsewhere.txt", root.display()));
        assert!(r.outside);
        // a long segment with digits in it reads like a token: no scope path is stored
        let long = root.join("src/main/java/com/acme/Authentication7Service3Impl.java");
        std::fs::create_dir_all(long.parent().unwrap()).unwrap();
        std::fs::write(&long, "x").unwrap();
        let r = ev(&long.to_string_lossy());
        assert_eq!(r.scope_path, "");
        assert!(!r.outside);
        // a failed write has no scope path
        let f = event_row(
            &json!({"hook_event_name":"PostToolUseFailure","tool_name":"Write","tool_input":{"file_path":"src/a.rs"},"error":"boom"}),
            1,
            Some((&root, &root)),
        )
        .unwrap();
        assert_eq!(f.scope_path, "");
    }
}
