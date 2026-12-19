//! End-to-end scenarios: a real git repository, the real binary, payloads
//! piped on stdin. Approval goes through the library with an injected human
//! caller because the binary refuses to approve without a terminal.
mod common;
use common::*;
use serde_json::Value;

const SCOPE_AND_BUDGET: &str = r#"
[scope]
allow = ["*.txt", "ticket.flag", "src/**"]
deny = ["secret/**"]
"#;

fn base_contract(budget: &str) -> String {
    format!(
        r#"keel = 1
title = "e2e scenario"
{SCOPE_AND_BUDGET}
[budget]
{budget}

[[objective]]
id = "O1"
text = "Notes are long enough and the flag exists"

  [[objective.kpi]]
  id = "K1"
  text = "note lines"
  measure = {{ run = "wc -l < notes.txt", parse = "number" }}
  target = {{ op = ">=", value = 3 }}
  no_regress = true

[[spec]]
id = "S1"
origin = "derived"
objective = ["O1"]
text = "out.txt says ready"
check = [{{ run = "grep -q ready out.txt" }}]
"#
    )
}

const TICKET: &str = "# Ticket flag\n\nThe flag file must exist.\n\n```keel\ncheck = [{ run = \"test -f ticket.flag\" }]\n```\n";

/// A git repo with one objective, one KPI (lines in notes.txt), one derived
/// spec and one spec imported from a ticket file, approved by a "human".
fn scenario(budget: &str) -> Env {
    let env = Env::git_repo();
    env.write("notes.txt", "line1\n");
    env.write("tickets/T1.md", TICKET);
    env.write("keel.toml", &base_contract(budget));
    let o = env.run(&["import", "tickets/T1.md", "--objective", "O1"], "");
    assert_eq!(o.status.code(), Some(0), "{}", err_text(&o));
    env.git(&["add", "-A"]);
    env.git(&["commit", "-q", "-m", "prepare the work"]);
    let contract = env.read("keel.toml");
    env.approve(&contract);
    env
}

fn reason_of(stdout: &str) -> String {
    let v: Value =
        serde_json::from_str(stdout).unwrap_or_else(|e| panic!("not JSON ({e}): {stdout:?}"));
    assert_eq!(v["decision"], "block", "{stdout}");
    v["reason"].as_str().unwrap().to_string()
}

fn plan_both(env: &Env) {
    for (t, s) in [("write out.txt", "S1"), ("set the flag", "S2")] {
        let o = env.run(&["plan", "add", "--title", t, "--spec", s], "");
        assert_eq!(o.status.code(), Some(0), "{}", err_text(&o));
    }
}

fn status(env: &Env) -> Value {
    serde_json::from_slice(&env.run(&["status", "--json"], "").stdout).unwrap()
}

#[test]
fn the_whole_loop_block_plan_block_fix_pass() {
    let env = scenario("max_blocks = 6\nmax_minutes = 90\nmax_no_progress = 3");

    // 1. Stop before planning: blocked, and the reason names the uncovered specs.
    let (code, out) = env.stop(None);
    assert_eq!(code, 0);
    let r = reason_of(&out);
    assert!(r.contains("no step for S1, S2"), "{r}");
    assert!(r.contains("K1 note lines: 1 (target >= 3)"), "{r}");

    // 2. Plan: the gate wants a step per spec.
    plan_both(&env);

    // The imported ticket has a body of several lines; status shows it on one.
    let st_text = text(&env.run(&["status"], ""));
    assert!(!st_text.contains("\n\n"), "{st_text}");
    assert!(
        st_text.contains("S2 [ticket] FAIL: # Ticket flag The flag file must exist."),
        "{st_text}"
    );

    // 3. Stop with unmet specs: evidence and the KPI delta.
    let (_, out) = env.stop(None);
    let r = reason_of(&out);
    assert!(!r.contains("no step for"), "{r}");
    assert!(r.contains("S1 FAIL grep -q ready out.txt (exit 2)"), "{r}");
    assert!(r.contains("S2 FAIL test -f ticket.flag (exit 1)"), "{r}");
    assert!(
        r.contains("K1 note lines: 1 (target >= 3), unchanged [UNMET]"),
        "{r}"
    );
    assert!(r.contains("Budget: blocks 2/6"), "{r}");

    // 4. Partial fix: one spec passes, the KPI moves.
    env.write("notes.txt", "line1\nline2\n");
    env.write("out.txt", "ready\n");
    let (_, out) = env.stop(Some("I wrote out.txt."));
    let r = reason_of(&out);
    assert!(
        r.contains("K1 note lines: 2 (target >= 3), +1 [UNMET]"),
        "{r}"
    );
    assert!(r.contains("S2 FAIL"), "{r}");
    assert!(!r.contains("S1 FAIL"), "{r}");

    // 5. Finish the work: the gate lets the agent stop and marks the run done.
    env.write("notes.txt", "line1\nline2\nline3\n");
    env.write("ticket.flag", "");
    let (code, out) = env.stop(Some("All done."));
    assert_eq!((code, out.as_str()), (0, ""));
    let st = status(&env);
    assert_eq!(st["run"]["status"], "done");
    assert_eq!(st["run"]["iteration"], 4);
    assert_eq!(st["last_stop"]["verdict"], "pass");
    assert_eq!(st["steps"][0]["state"], "done");
    assert_eq!(st["steps"][1]["state"], "done");

    // one KPI sample per counted iteration, plus the baseline
    let c = env.db();
    assert_eq!(
        scalar_i64(
            &c,
            "SELECT COUNT(*) FROM kpi_samples WHERE kpi_id='K1' AND manual=0"
        ),
        5
    );
    assert_eq!(
        scalar_i64(&c, "SELECT COUNT(*) FROM kpi_samples WHERE n=0"),
        1
    );
    let stored: String = c
        .query_row("SELECT last_message FROM iterations WHERE n=4", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(stored, "All done.");

    // later Stops allow with `done`, even if the work is broken afterwards
    std::fs::remove_file(env.proj.join("out.txt")).unwrap();
    let (code, out) = env.stop(None);
    assert_eq!((code, out.as_str()), (0, ""));
    assert_eq!(status(&env)["last_stop"]["verdict"], "done");
}

#[test]
fn a_tampered_contract_blocks_before_any_command_from_it_runs() {
    let env = scenario("max_blocks = 6\nmax_minutes = 90\nmax_no_progress = 3");
    plan_both(&env);
    let original = env.read("keel.toml");
    // The tampered file would create markers if any command from it ran: a
    // spec check, a KPI measure, and a check that rewrites scope.
    let tampered = original
        .replace("grep -q ready out.txt", "touch SPEC_MARKER")
        .replace("wc -l < notes.txt", "touch KPI_MARKER; echo 9")
        .replace("deny = [\"secret/**\"]", "deny = []");
    assert_ne!(tampered, original);
    env.write("keel.toml", &tampered);
    let (code, out) = env.stop(None);
    assert_eq!(code, 0);
    let r = reason_of(&out);
    assert!(r.contains("`keel restore`"), "{r}");
    assert!(r.contains("tamper"), "{r}");
    assert!(
        !env.exists("SPEC_MARKER"),
        "a command from the tampered contract ran"
    );
    assert!(
        !env.exists("KPI_MARKER"),
        "a KPI measure from the tampered contract ran"
    );
    // keel check refuses too
    let o = env.run(&["check"], "");
    assert_eq!(o.status.code(), Some(1));
    assert!(!env.exists("SPEC_MARKER") && !env.exists("KPI_MARKER"));
    // restore, then the gate evaluates the approved contract again
    let o = env.run(&["restore"], "");
    assert_eq!(o.status.code(), Some(0));
    assert_eq!(env.read("keel.toml"), original);
    let (_, out) = env.stop(None);
    assert!(reason_of(&out).contains("S1 FAIL grep -q ready out.txt"));
    assert!(!env.exists("SPEC_MARKER"));
    // the tamper block counted toward the budget
    assert_eq!(status(&env)["run"]["window_blocks"], 2);
}

#[test]
fn deleting_keel_toml_is_a_tamper_not_a_way_out() {
    let env = scenario("max_blocks = 6\nmax_minutes = 90\nmax_no_progress = 3");
    std::fs::remove_file(env.proj.join("keel.toml")).unwrap();
    let (_, out) = env.stop(None);
    let r = reason_of(&out);
    assert!(r.contains("keel.toml is missing"), "{r}");
    assert_eq!(env.run(&["restore"], "").status.code(), Some(0));
    assert!(env.exists("keel.toml"));
}

#[test]
fn the_budget_ends_the_loop_after_max_blocks() {
    let env = scenario("max_blocks = 2\nmax_minutes = 90\nmax_no_progress = 9");
    plan_both(&env);
    let (_, a) = env.stop(None);
    reason_of(&a);
    env.write("out.txt", "not yet\n");
    let (_, b) = env.stop(None);
    reason_of(&b);
    env.write("out.txt", "still not\n");
    let (code, c) = env.stop(None);
    assert_eq!((code, c.as_str()), (0, ""), "the third Stop is allowed");
    let st = status(&env);
    assert_eq!(st["last_stop"]["verdict"], "budget");
    assert!(st["last_stop"]["detail"]
        .as_str()
        .unwrap()
        .contains("max_blocks"));
    assert_eq!(st["run"]["window_blocks"], 2);
    assert_eq!(env.stop(None).1, "");
}

#[test]
fn handoff_on_a_blocker_a_question_and_a_denial() {
    let env = scenario("max_blocks = 9\nmax_minutes = 90\nmax_no_progress = 9");
    plan_both(&env);

    // a question in the last line
    let (_, out) = env.stop(Some(
        "Done with the parser.\nShould I rename the public API?",
    ));
    assert_eq!(out, "");
    assert_eq!(status(&env)["last_stop"]["verdict"], "handoff");
    assert_eq!(
        status(&env)["run"]["window_blocks"],
        0,
        "a handoff is not counted"
    );

    // a denial reported by PostToolUseFailure
    let denial = serde_json::json!({
        "session_id": "s1", "cwd": env.proj, "hook_event_name": "PostToolUseFailure",
        "tool_name": "Bash", "tool_input": {"command": "rm -rf build"}, "tool_use_id": "t9",
        "error": "Permission to use Bash has been denied.", "is_interrupt": false
    });
    assert_eq!(
        env.run(&["event"], &denial.to_string()).status.code(),
        Some(0)
    );
    assert_eq!(env.stop(None).1, "");
    assert_eq!(status(&env)["last_stop"]["verdict"], "handoff");
    // the denial was consumed by that evaluation: the next Stop is a normal block
    assert!(reason_of(&env.stop(None).1).contains("Keel: unmet"));

    // an open blocker, raised by the agent
    let o = env.run(
        &[
            "blocker",
            "add",
            "--propose",
            "K1 should be >= 2, the file has a header",
        ],
        "",
    );
    assert_eq!(o.status.code(), Some(0));
    assert_eq!(env.stop(None).1, "");
    let st = status(&env);
    assert_eq!(st["last_stop"]["verdict"], "handoff");
    assert!(st["last_stop"]["detail"]
        .as_str()
        .unwrap()
        .contains("K1 should be >= 2"));
    // the agent cannot close it; the human-only rule applies to the binary
    assert_eq!(
        env.run(&["blocker", "close", "1"], "").status.code(),
        Some(1)
    );
    assert_eq!(env.stop(None).1, "");
}

#[test]
fn scope_violations_come_from_git_untracked_files_and_write_events() {
    let env = scenario("max_blocks = 9\nmax_minutes = 90\nmax_no_progress = 9");
    plan_both(&env);
    env.write("notes.txt", "1\n2\n3\n");
    env.write("out.txt", "ready\n");
    env.write("ticket.flag", "");
    // everything passes except scope: a denied untracked file, a tracked file
    // outside the allow list, and a Write event outside the project
    env.write("secret/x.txt", "hello\n");
    env.write("README.md", "changed\n");
    let loot = env.dir.path().join("loot.txt");
    std::fs::write(&loot, "x").unwrap();
    env.write_event("Write", &loot);
    let (_, out) = env.stop(None);
    let r = reason_of(&out);
    assert!(r.contains("Scope:"), "{r}");
    assert!(r.contains("secret/x.txt (denied)"), "{r}");
    assert!(r.contains("README.md (outside allow)"), "{r}");
    assert!(r.contains("loot.txt (outside the project)"), "{r}");
    // keel.toml, .keel and the committed ticket are not counted
    assert!(!r.contains("keel.toml") && !r.contains(".keel"), "{r}");
}

#[test]
fn a_clean_scope_with_everything_met_passes() {
    let env = scenario("max_blocks = 9\nmax_minutes = 90\nmax_no_progress = 9");
    plan_both(&env);
    env.write("notes.txt", "1\n2\n3\n");
    env.write("out.txt", "ready\n");
    env.write("ticket.flag", "");
    env.write("src/lib.rs", "// new\n");
    let ev = serde_json::json!({
        "cwd": env.proj, "tool_name": "Write", "tool_input": {"file_path": env.proj.join("src/lib.rs")}, "tool_response": {}
    });
    env.run(&["event"], &ev.to_string());
    let (_, out) = env.stop(None);
    assert_eq!(out, "");
    assert_eq!(status(&env)["run"]["status"], "done");
}

#[test]
fn planted_secrets_never_reach_the_reason_the_rows_or_the_events() {
    let env = Env::git_repo();
    env.write("secrets.txt", "Authorization: Bearer abcdefghijklmnopqrstuvwxyz123456\nkey=sk-live0123456789abcdefghijklmnop\nghp_0123456789abcdefghijklmnopqrstuvwxyzAB\n");
    let wide = format!(
        "{} Authorization: Bearer ZYXWVUTSRQPONMLKJIHGFEDCBA987654",
        "pad ".repeat(38)
    );
    env.write("wide.txt", &format!("{wide}\n"));
    let contract = r#"keel = 1
title = "secrets"

[[objective]]
id = "O1"
text = "goal"
  [[objective.kpi]]
  id = "K1"
  text = "a measure that fails noisily"
  measure = { run = "cat secrets.txt; echo password=hunter2hunter2; exit 3", parse = "number" }
  target = { op = ">=", value = 100 }

[[spec]]
id = "S1"
origin = "derived"
objective = ["O1"]
text = "noisy"
check = [{ run = "echo token=sk-abcdefghijklmnopqrstuvwxyz0123456789 api_key=AKIAABCDEFGHIJKLMNOP; cat secrets.txt; cat wide.txt; exit 1" }]
"#;
    env.approve(contract);
    let o = env.run(
        &[
            "plan",
            "add",
            "--title",
            "t",
            "--spec",
            "S1",
            "--reason",
            "Bearer abcdefghijklmnopqrstuvwxyz123456",
        ],
        "",
    );
    assert_eq!(o.status.code(), Some(0));
    let ev = serde_json::json!({
        "cwd": env.proj, "tool_name": "Bash",
        "tool_input": {"command": "curl -H 'Authorization: Bearer abcdefghijklmnopqrstuvwxyz123456' x"},
        "tool_response": {}
    });
    env.run(&["event"], &ev.to_string());
    let msg = "I saw token=sk-abcdefghijklmnopqrstuvwxyz0123456789 in the log.";
    let (_, out) = env.stop(Some(msg));
    let reason = reason_of(&out);
    let outputs = [
        reason,
        dump_db(&env.proj.join(".keel/keel.db")),
        text(&env.run(&["status", "--json"], "")),
        text(&env.run(&["check", "--json"], "")),
        text(&env.run(&["check"], "")),
        text(&env.run(&["context", "--hook", "prompt"], &env.stop_payload(None))),
    ];
    let secrets = [
        "abcdefghijklmnopqrstuvwxyz123456",
        "sk-live0123456789abcdefghijklmnop",
        "sk-abcdefghijklmnopqrstuvwxyz0123456789",
        "ghp_0123456789abcdefghijklmnopqrstuvwxyzAB",
        "AKIAABCDEFGHIJKLMNOP",
        "hunter2hunter2",
        "ZYXWVUTSRQPONMLKJIHGFEDCBA987654",
    ];
    for (i, o) in outputs.iter().enumerate() {
        for s in secrets {
            assert!(!o.contains(s), "secret {s:?} leaked into output #{i}:\n{o}");
        }
    }
    assert!(
        outputs[0].contains("[REDACTED"),
        "evidence should show the redaction markers: {}",
        outputs[0]
    );
}

#[test]
fn a_secret_that_would_be_cut_in_half_is_scrubbed_before_the_cut() {
    let env = Env::git_repo();
    // The token starts 100 characters in; evidence lines are cut at 160, so the
    // visible part of an unscrubbed token would be a 60-character prefix.
    let line = format!(
        "{} Bearer abcdefghijklmnopqrstuvwxyz123456 {}",
        "z".repeat(100).replace('z', "ab "),
        "tail"
    );
    env.write("big.txt", &format!("{line}\n"));
    let contract = r#"keel = 1
title = "cut"
[[objective]]
id = "O1"
text = "goal"
  [[objective.kpi]]
  id = "K1"
  text = "k"
  measure = { run = "echo 1", parse = "number" }
  target = { op = ">=", value = 1 }
[[spec]]
id = "S1"
origin = "derived"
objective = ["O1"]
text = "s"
check = [{ run = "cat big.txt; exit 1" }]
"#;
    env.approve(contract);
    env.run(&["plan", "add", "--title", "t", "--spec", "S1"], "");
    let (_, out) = env.stop(None);
    let r = reason_of(&out);
    assert!(!r.contains("Bearer abc"), "{r}");
    assert!(!r.contains("abcdefghijklmnop"), "{r}");
}

#[test]
fn a_check_that_forks_a_background_process_is_killed_on_timeout() {
    let env = Env::git_repo();
    let contract = r#"keel = 1
title = "timeout"
[[objective]]
id = "O1"
text = "goal"
  [[objective.kpi]]
  id = "K1"
  text = "k"
  measure = { run = "echo 1", parse = "number" }
  target = { op = ">=", value = 1 }
[[spec]]
id = "S1"
origin = "derived"
objective = ["O1"]
text = "s"
check = [{ run = "sleep 60 & echo $! > bg.pid; wait", timeout_s = 1 }]
"#;
    env.approve(contract);
    env.run(&["plan", "add", "--title", "t", "--spec", "S1"], "");
    let t = std::time::Instant::now();
    let (_, out) = env.stop(None);
    assert!(t.elapsed() < std::time::Duration::from_secs(20));
    let r = reason_of(&out);
    assert!(r.contains("timed out"), "{r}");
    let pid: i32 = env.read("bg.pid").trim().parse().unwrap();
    assert!(
        keel::testing::process_gone(pid),
        "the background process {pid} survived the timeout"
    );
}
