//! `lore events` through the binary: a private HOME, store and projects
//! directory, a checkout of its own (so the project is not the machine's),
//! and a transcript indexed by `lore index`.
use lore_core::config;
use serde_json::{json, Value};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

const SECRET: &str = "sk-abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ012345";
const SESSION: &str = "6f1d2a9c-0b57-4c6e-9d41-3a7e5c1b8f20";

struct Fixture {
    _dir: tempfile::TempDir,
    home: PathBuf,
    cwd: PathBuf,
    root: PathBuf,
    projects: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().to_path_buf();
        let cwd = home.join("work");
        // Its own repository root, so the project is this directory and not
        // whatever contains the temporary directory.
        fs::create_dir_all(cwd.join(".git")).unwrap();
        fs::write(cwd.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
        let projects = home.join("projects");
        fs::create_dir_all(projects.join(config::project_slug(&cwd))).unwrap();
        Self {
            root: home.join("lore"),
            projects,
            cwd,
            home,
            _dir: dir,
        }
    }
    fn transcript(&self) -> PathBuf {
        self.projects
            .join(config::project_slug(&self.cwd))
            .join(format!("{SESSION}.jsonl"))
    }
    fn write(&self, records: &[Value]) {
        let body: String = records.iter().map(|v| format!("{v}\n")).collect();
        fs::write(self.transcript(), body).unwrap();
    }
    fn lore(&self, args: &[&str]) -> (bool, String, String) {
        self.lore_with(args, None, &[])
    }
    /// One run of the binary with the environment cleared: no harness marker
    /// unless `env` names one, and `stdin` piped when there is any.
    fn lore_with(
        &self,
        args: &[&str],
        stdin: Option<&str>,
        env: &[(&str, &str)],
    ) -> (bool, String, String) {
        let mut command = Command::new(env!("CARGO_BIN_EXE_lore-rs"));
        command
            .args(args)
            .current_dir(&self.cwd)
            .env_clear()
            .env("HOME", &self.home)
            .env("LORE_ROOT", &self.root)
            .env("LORE_PROJECTS_DIR", &self.projects)
            .env("LORE_CODEX_SESSIONS_DIR", self.home.join("codex-sessions"))
            .env("LORE_DISABLE_SYNC", "1")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .stdin(if stdin.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            });
        for (key, value) in env {
            command.env(key, value);
        }
        let mut child = command.spawn().unwrap();
        if let Some(input) = stdin {
            // The command may stop reading early on input it refuses.
            let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
        }
        let output = child.wait_with_output().unwrap();
        (
            output.status.success(),
            String::from_utf8(output.stdout).unwrap(),
            String::from_utf8(output.stderr).unwrap(),
        )
    }
    /// `lore events append` with the payload on stdin.
    fn append_with(
        &self,
        args: &[&str],
        payload: &str,
        env: &[(&str, &str)],
    ) -> (bool, String, String) {
        let mut all = vec!["events", "append"];
        all.extend_from_slice(args);
        self.lore_with(&all, Some(payload), env)
    }
    /// An append that must work; returns the printed event id.
    fn append(&self, kind: &str, writer: &str, payload: &str, extra: &[&str]) -> String {
        let mut args = vec!["--session", SESSION, "--kind", kind, "--writer", writer];
        args.extend_from_slice(extra);
        let (ok, out, err) = self.append_with(&args, payload, &[]);
        assert!(ok, "append {args:?} failed: {out} {err}");
        out.trim_end().to_owned()
    }
    fn db(&self) -> rusqlite::Connection {
        rusqlite::Connection::open(rusqlite_path(&self.root)).unwrap()
    }
    fn index(&self, args: &[&str]) {
        let mut all = vec!["index"];
        all.extend_from_slice(args);
        let (ok, out, err) = self.lore(&all);
        assert!(ok, "index failed: {out} {err}");
    }
    fn events(&self, args: &[&str]) -> Vec<Value> {
        let mut all = vec!["events", "--json"];
        all.extend_from_slice(args);
        let (ok, out, err) = self.lore(&all);
        assert!(ok, "events {args:?} failed: {out} {err}");
        serde_json::from_str::<Value>(&out)
            .unwrap_or_else(|e| panic!("not JSON ({e}): {out}"))
            .as_array()
            .expect("an array")
            .clone()
    }
    fn text(&self, args: &[&str]) -> String {
        let mut all = vec!["events"];
        all.extend_from_slice(args);
        let (ok, out, err) = self.lore(&all);
        assert!(ok, "events {args:?} failed: {out} {err}");
        out
    }
}

fn prompt(t: &str) -> Value {
    json!({"type":"user","timestamp":"2026-12-19T10:00:00Z","message":{"content":t}})
}
fn say(ts: &str, t: &str) -> Value {
    json!({"type":"assistant","timestamp":ts,"message":{"content":[{"type":"text","text":t}]}})
}
fn run(ts: &str, id: &str, command: &str) -> Value {
    json!({"type":"assistant","timestamp":ts,"message":{"content":[
        {"type":"tool_use","id":id,"name":"Bash","input":{"command":command}}]}})
}
fn done(ts: &str, id: &str, failed: bool) -> Value {
    json!({"type":"user","timestamp":ts,"message":{"content":[
        {"type":"tool_result","tool_use_id":id,"content":"out","is_error":failed}]}})
}

/// A prompt, a stated reason and a passing call, a second stated reason with a
/// failing call, then a call nobody explained.
fn session() -> Vec<Value> {
    vec![
        prompt("get the build green"),
        say("2026-12-19T10:00:01Z", "Run the build first."),
        run("2026-12-19T10:00:02Z", "toolu_a", "make build"),
        done("2026-12-19T10:00:03Z", "toolu_a", false),
        say(
            "2026-12-19T10:00:04Z",
            &format!("The build passed,\nso run the tests with token {SECRET}."),
        ),
        run("2026-12-19T10:00:05Z", "toolu_b", "make test"),
        done("2026-12-19T10:00:06Z", "toolu_b", true),
        run("2026-12-19T10:00:07Z", "toolu_c", "git status"),
        done("2026-12-19T10:00:08Z", "toolu_c", false),
    ]
}

/// Two calls after one text block, their results in the other order, a second
/// reason with one call, and a last call nobody explained.
fn batch_session() -> Vec<Value> {
    vec![
        prompt("two checks at once"),
        say("2026-12-19T10:00:01Z", "Run lint and tests together."),
        run("2026-12-19T10:00:02Z", "toolu_p", "make lint"),
        run("2026-12-19T10:00:03Z", "toolu_q", "make test"),
        done("2026-12-19T10:00:04Z", "toolu_q", false),
        done("2026-12-19T10:00:05Z", "toolu_p", true),
        say("2026-12-19T10:00:06Z", "Lint failed; look at the diff."),
        run("2026-12-19T10:00:07Z", "toolu_r", "git diff"),
        done("2026-12-19T10:00:08Z", "toolu_r", false),
        run("2026-12-19T10:00:09Z", "toolu_s", "git status"),
        done("2026-12-19T10:00:10Z", "toolu_s", false),
    ]
}

fn fields(event: &Value) -> Vec<&str> {
    let mut keys: Vec<&str> = event
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    keys
}

#[test]
fn json_output_has_the_documented_fields_in_source_order() {
    let f = Fixture::new();
    f.write(&session());
    f.index(&[]);
    let events = f.events(&[]);
    let seen: Vec<String> = events
        .iter()
        .map(|e| {
            format!(
                "{}:{}",
                e["call_id"].as_str().unwrap(),
                e["kind"].as_str().unwrap()
            )
        })
        .collect();
    assert_eq!(
        seen,
        [
            "toolu_a:decision",
            "toolu_a:action",
            "toolu_a:result",
            "toolu_b:decision",
            "toolu_b:action",
            "toolu_b:result",
            "toolu_c:action",
            "toolu_c:result",
        ]
    );
    let documented = [
        "call_id",
        "call_ref",
        "engine",
        "id",
        "kind",
        "line",
        "outcome",
        "project",
        "provenance",
        "seq",
        "session_id",
        "text",
        "tool",
        "ts",
    ];
    // Slice 2a adds one field to decisions and one to actions and nothing
    // else; every field above is as slice 1 printed it.
    for event in &events {
        let mut expected = documented.to_vec();
        match event["kind"].as_str().unwrap() {
            "decision" => expected.push("explains"),
            "action" => expected.push("decision_id"),
            _ => {}
        }
        expected.sort_unstable();
        assert_eq!(fields(event), expected, "{event}");
    }
    let first = &events[0];
    let call_ref = first["call_ref"].as_str().unwrap();
    assert_eq!(call_ref.len(), 8);
    assert_eq!(first["id"], format!("{SESSION}:{call_ref}:decision"));
    assert_eq!(first["seq"], 1);
    assert_eq!(first["ts"], "2026-12-19T10:00:02Z");
    assert_eq!(first["session_id"], SESSION);
    assert_eq!(first["project"], config::project_slug(&f.cwd));
    assert_eq!(first["engine"], "claude");
    assert_eq!(first["tool"], "Bash");
    assert_eq!(first["text"], "Run the build first.");
    assert_eq!(first["outcome"], Value::Null);
    assert_eq!(first["provenance"], "stated");
    // Line numbers are the transcript's own: text on 2, call on 3, result on 4.
    assert_eq!(
        events[..3]
            .iter()
            .map(|e| e["line"].as_i64().unwrap())
            .collect::<Vec<_>>(),
        [2, 3, 4]
    );
    assert_eq!(events[1]["text"], "make build");
    assert_eq!(events[1]["provenance"], "transcript");
    assert_eq!(events[2]["outcome"], "success");
    assert_eq!(events[5]["outcome"], "failure");
    assert_eq!(
        events
            .iter()
            .map(|e| e["seq"].as_u64().unwrap())
            .collect::<Vec<_>>(),
        (1..=8).collect::<Vec<_>>()
    );
    // The call nobody explained has an action and a result and no decision.
    assert!(!seen.contains(&"toolu_c:decision".to_owned()));
}

#[test]
fn a_secret_in_the_stated_reason_is_a_placeholder_in_the_output_and_the_store() {
    let f = Fixture::new();
    f.write(&session());
    f.index(&[]);
    let events = f.events(&["--kind", "decision"]);
    assert_eq!(events.len(), 2);
    let text = events[1]["text"].as_str().unwrap();
    assert!(text.contains("[REDACTED"), "{text}");
    assert!(!text.contains(SECRET) && !text.contains('\n'), "{text}");
    // Nothing under the store root holds the secret, in the database or its
    // write-ahead log.
    let needle = SECRET.as_bytes();
    let mut stored = 0;
    for entry in fs::read_dir(&f.root).unwrap() {
        let path = entry.unwrap().path();
        if path.is_file() {
            let bytes = fs::read(&path).unwrap();
            stored += bytes.len();
            assert!(
                !bytes.windows(needle.len()).any(|w| w == needle),
                "{path:?}"
            );
        }
    }
    assert!(stored > 0);
}

#[test]
fn kind_failed_since_limit_and_before_select_without_renumbering() {
    let f = Fixture::new();
    f.write(&session());
    f.index(&[]);
    let all = f.events(&[]);
    let seq_of = |events: &[Value]| -> Vec<u64> {
        events.iter().map(|e| e["seq"].as_u64().unwrap()).collect()
    };

    let decisions = f.events(&["--kind", "decision"]);
    assert_eq!(seq_of(&decisions), [1, 4]);
    let two_kinds = f.events(&["--kind", "decision", "--kind", "result"]);
    assert_eq!(seq_of(&two_kinds), [1, 3, 4, 6, 8]);

    // A failed call keeps its reason, its action and its result.
    let failed = f.events(&["--failed"]);
    assert_eq!(seq_of(&failed), [4, 5, 6]);
    assert!(failed.iter().all(|e| e["call_id"] == "toolu_b"));

    let since = f.events(&["--since", "2026-12-19T10:00:06Z"]);
    assert!(since
        .iter()
        .all(|e| e["ts"].as_str().unwrap() >= "2026-12-19T10:00:06Z"));
    assert_eq!(seq_of(&since), [7, 8]);

    // The last three, then the three before them.
    assert_eq!(seq_of(&f.events(&["--limit", "3"])), [6, 7, 8]);
    assert_eq!(
        seq_of(&f.events(&["--limit", "3", "--before", "6"])),
        [3, 4, 5]
    );
    assert_eq!(f.events(&["--before", "1"]), Vec::<Value>::new());
    assert_eq!(f.events(&["--session", SESSION]), all);
}

#[test]
fn verify_reports_ok_then_changed_then_missing() {
    let f = Fixture::new();
    f.write(&session());
    f.index(&[]);
    let verified = |events: &[Value]| -> Vec<(String, Option<String>)> {
        events
            .iter()
            .map(|e| {
                (
                    e["kind"].as_str().unwrap().to_owned(),
                    e.get("verified").map(|v| v.as_str().unwrap().to_owned()),
                )
            })
            .collect()
    };
    // Without the flag no event carries the field.
    assert!(f.events(&[]).iter().all(|e| e.get("verified").is_none()));

    let ok = f.events(&["--verify"]);
    for (kind, state) in verified(&ok) {
        match kind.as_str() {
            // The action line is the call itself and has no pointer of its own.
            "action" => assert_eq!(state, None),
            _ => assert_eq!(state.as_deref(), Some("ok"), "{kind}"),
        }
    }

    // Same length, other bytes on the line that holds the first reason.
    let before = fs::read_to_string(f.transcript()).unwrap();
    let after = before.replacen("Run the build first.", "Run the build FIRST.", 1);
    assert_eq!(before.len(), after.len());
    fs::write(f.transcript(), after).unwrap();
    let changed = f.events(&["--verify"]);
    let states: Vec<_> = verified(&changed);
    assert_eq!(states[0], ("decision".into(), Some("changed".into())));
    // Another reason and the results are untouched.
    assert!(changed
        .iter()
        .filter(|e| e["call_id"] != "toolu_a" || e["kind"] == "result")
        .filter(|e| e["kind"] != "action")
        .all(|e| e["verified"] == "ok"));

    fs::remove_file(f.transcript()).unwrap();
    let missing = f.events(&["--verify"]);
    for (kind, state) in verified(&missing) {
        match kind.as_str() {
            "action" => assert_eq!(state, None),
            _ => assert_eq!(state.as_deref(), Some("missing"), "{kind}"),
        }
    }
    // The stored text outlives the transcript.
    assert_eq!(missing[0]["text"], "Run the build first.");
}

#[test]
fn text_output_is_one_event_per_line_and_defaults_to_the_latest_session() {
    let f = Fixture::new();
    f.write(&session());
    f.index(&[]);
    let out = f.text(&[]);
    let events: Vec<&str> = out.lines().filter(|l| !l.starts_with('#')).collect();
    assert_eq!(events.len(), 8, "{out}");
    assert!(
        events[0].starts_with("2026-12-19T10:00:02Z decision"),
        "{}",
        events[0]
    );
    assert!(
        events[0].ends_with("Bash Run the build first."),
        "{}",
        events[0]
    );
    assert!(events[1].contains("action") && events[1].ends_with("make build"));
    assert!(events[2].contains("result") && events[2].ends_with("success"));
    assert!(events[5].ends_with("failure"));
    assert!(out.contains(&format!(
        "session {SESSION} (claude): 2 of 3 calls have a stated reason"
    )));
    assert!(!out.contains(SECRET));
    // Reading the output back as data: the page says so.
    assert!(out.starts_with("# Events from a past session"));

    let verified = f.text(&["--verify"]);
    assert!(verified
        .lines()
        .any(|l| l.contains("decision") && l.ends_with("[ok]")));

    let (ok, _, err) = f.lore(&["events", "--kind", "thought"]);
    assert!(!ok && !err.is_empty());
    let (ok, _, _) = f.lore(&["events", "--bogus", "1"]);
    assert!(!ok);
    let (ok, _, _) = f.lore(&["events", "extra-argument"]);
    assert!(!ok);
    // A session this store does not know is an error, not an empty list.
    let (ok, _, err) = f.lore(&["events", "--session", "no-such-session"]);
    assert!(!ok && !err.is_empty());
}

#[test]
fn a_session_indexed_before_capture_says_so_and_a_forced_index_fills_it() {
    let f = Fixture::new();
    f.write(&session());
    f.index(&[]);
    // What an index written by the previous release holds.
    let db = rusqlite_path(&f.root);
    let conn = rusqlite::Connection::open(&db).unwrap();
    conn.execute(
        "UPDATE tool_actions SET why=NULL, why_line=NULL, why_offset=NULL, why_len=NULL, why_sha256=NULL",
        [],
    )
    .unwrap();
    drop(conn);
    let out = f.text(&[]);
    assert!(out.contains("0 of 3 calls have a stated reason"), "{out}");
    assert!(out.contains("lore index --force"), "{out}");
    assert!(f.events(&["--kind", "decision"]).is_empty());
    // A plain index sees an unchanged transcript and keeps the rows as they are.
    f.index(&[]);
    assert!(f.events(&["--kind", "decision"]).is_empty());
    f.index(&["--force"]);
    assert_eq!(f.events(&["--kind", "decision"]).len(), 2);
}

#[test]
fn a_store_written_by_the_previous_release_is_read_and_upgraded() {
    let f = Fixture::new();
    f.write(&session());
    f.index(&[]);
    let conn = rusqlite::Connection::open(rusqlite_path(&f.root)).unwrap();
    for column in ["why", "why_line", "why_offset", "why_len", "why_sha256"] {
        conn.execute(
            &format!("ALTER TABLE tool_actions DROP COLUMN {column}"),
            [],
        )
        .unwrap();
    }
    drop(conn);
    // Actions and results read as before; there are simply no decisions.
    let events = f.events(&[]);
    assert_eq!(events.len(), 6);
    assert!(events.iter().all(|e| e["kind"] != "decision"));
    // The next indexing pass of a changed transcript stores them.
    f.index(&["--force"]);
    assert_eq!(f.events(&["--kind", "decision"]).len(), 2);
    // `session --actions` and `session --call` of the same store still work.
    let (ok, out, err) = f.lore(&["session", SESSION, "--actions"]);
    assert!(ok && out.contains("toolu_a"), "{out} {err}");
}

#[test]
fn the_reason_is_not_searchable_but_the_message_it_came_from_still_is() {
    let f = Fixture::new();
    let mut records = session();
    records[1] = say(
        "2026-12-19T10:00:01Z",
        "Zanzibarquartz is the build target to run.",
    );
    f.write(&records);
    f.index(&[]);
    // The assistant's own message is indexed as it always was.
    let (ok, out, err) = f.lore(&["search", "Zanzibarquartz"]);
    assert!(ok && out.contains("Zanzibarquartz"), "{out} {err}");
    // The tool-action index holds the action text, so the search is live.
    let (ok, out, err) = f.lore(&["search", "build", "--actions"]);
    assert!(ok && out.contains("make build"), "{out} {err}");
    // It does not hold the reason.
    let (ok, out, err) = f.lore(&["search", "Zanzibarquartz", "--actions"]);
    assert!(ok, "{err}");
    assert!(!out.contains("Zanzibarquartz"), "{out}");
}

// ---- slice 2a: typed links ------------------------------------------------

fn by<'a>(events: &'a [Value], call: &str, kind: &str) -> &'a Value {
    events
        .iter()
        .find(|e| e["call_id"] == call && e["kind"] == kind)
        .unwrap_or_else(|| panic!("no {kind} of {call}"))
}

#[test]
fn output_without_external_events_is_what_slice_1_printed_but_for_the_two_link_fields() {
    // The two files hold what the 0.62.50 binary printed for these two
    // transcripts (the project name replaced). Take the two link fields away
    // and every byte is the same.
    for (records, golden) in [
        (
            session(),
            include_str!("fixtures/events_0_62_50_session.json"),
        ),
        (
            batch_session(),
            include_str!("fixtures/events_0_62_50_batch.json"),
        ),
    ] {
        let f = Fixture::new();
        f.write(&records);
        f.index(&[]);
        let (ok, out, err) = f.lore(&["events", "--json"]);
        assert!(ok, "{out} {err}");
        let out = out.replace(&config::project_slug(&f.cwd), "PROJECT");
        let mut events: Value = serde_json::from_str(&out).unwrap();
        for event in events.as_array_mut().unwrap() {
            let fields = event.as_object_mut().unwrap();
            fields.remove("explains");
            fields.remove("decision_id");
        }
        let printed = format!("{}\n", serde_json::to_string_pretty(&events).unwrap());
        assert_eq!(printed, golden);
    }
}

#[test]
fn a_parallel_batch_links_its_decisions_and_actions_and_a_call_without_a_reason_links_nothing() {
    let f = Fixture::new();
    f.write(&batch_session());
    f.index(&[]);
    let events = f.events(&[]);
    assert_eq!(events.len(), 11);
    let action = |call: &str| by(&events, call, "action")["id"].clone();
    let decision = |call: &str| by(&events, call, "decision")["id"].clone();
    // One text before two calls: each call keeps its own decision event, and
    // both list both actions, in call order.
    for call in ["toolu_p", "toolu_q"] {
        assert_eq!(
            by(&events, call, "decision")["explains"],
            json!([action("toolu_p"), action("toolu_q")])
        );
        assert_eq!(by(&events, call, "action")["decision_id"], decision(call));
    }
    assert_eq!(
        by(&events, "toolu_r", "decision")["explains"],
        json!([action("toolu_r")])
    );
    // The call nobody explained has an action, a result and no link.
    assert_eq!(by(&events, "toolu_s", "action")["decision_id"], Value::Null);
    assert!(events
        .iter()
        .all(|e| e["call_id"] != "toolu_s" || e["kind"] != "decision"));
    // Results carry neither field, and every id a link names is an event.
    for e in &events {
        if e["kind"] == "result" {
            assert!(e.get("explains").is_none() && e.get("decision_id").is_none());
        }
    }
    let known: Vec<&Value> = events.iter().map(|e| &e["id"]).collect();
    for e in &events {
        for id in e["explains"].as_array().into_iter().flatten() {
            assert!(known.contains(&id), "{id}");
        }
        if let Some(id) = e.get("decision_id").filter(|v| !v.is_null()) {
            assert!(known.contains(&id), "{id}");
        }
    }
    // The order is the slice-1 order: both reasons, both calls, results as
    // they came back.
    let seen: Vec<String> = events
        .iter()
        .map(|e| {
            format!(
                "{}:{}",
                e["call_id"].as_str().unwrap(),
                e["kind"].as_str().unwrap()
            )
        })
        .collect();
    assert_eq!(
        seen[..6],
        [
            "toolu_p:decision",
            "toolu_q:decision",
            "toolu_p:action",
            "toolu_q:action",
            "toolu_q:result",
            "toolu_p:result"
        ]
    );
}

#[test]
fn filters_leave_the_links_as_they_are_and_a_link_may_name_an_event_not_on_the_page() {
    let f = Fixture::new();
    f.write(&batch_session());
    f.index(&[]);
    let all = f.events(&[]);
    let same_links = |page: &[Value]| {
        for e in page {
            let whole = all.iter().find(|w| w["id"] == e["id"]).unwrap();
            assert_eq!(whole.get("explains"), e.get("explains"), "{e}");
            assert_eq!(whole.get("decision_id"), e.get("decision_id"), "{e}");
        }
    };
    // `--kind decision` lists decisions whose links name actions that are not
    // on the page; they are printed all the same.
    let decisions = f.events(&["--kind", "decision"]);
    assert_eq!(decisions.len(), 3);
    assert!(decisions.iter().all(|e| e["kind"] == "decision"));
    assert_eq!(decisions[0]["explains"].as_array().unwrap().len(), 2);
    same_links(&decisions);
    // `--kind action`: each action names its decision, which is not listed.
    let actions = f.events(&["--kind", "action"]);
    assert!(actions.iter().all(|e| e.get("decision_id").is_some()));
    same_links(&actions);
    // A page that cuts a batch in two still names the whole batch.
    let tail = f.events(&["--kind", "decision", "--limit", "2"]);
    assert_eq!(tail[0]["call_id"], "toolu_q");
    assert_eq!(tail[0]["explains"].as_array().unwrap().len(), 2);
    same_links(&tail);
    let head = f.events(&["--before", "3"]);
    assert_eq!(head.len(), 2);
    assert_eq!(head[0]["explains"].as_array().unwrap().len(), 2);
    same_links(&head);
    // `--failed`: the failed call's decision names the call that did not fail.
    let failed = f.events(&["--failed"]);
    assert!(failed.iter().all(|e| e["call_id"] == "toolu_p"));
    let reason = by(&failed, "toolu_p", "decision");
    assert_eq!(reason["explains"].as_array().unwrap().len(), 2);
    same_links(&failed);
    // None of this changed what a filter selects or how events are numbered.
    let seq =
        |page: &[Value]| -> Vec<u64> { page.iter().map(|e| e["seq"].as_u64().unwrap()).collect() };
    assert_eq!(seq(&decisions), [1, 2, 7]);
    assert_eq!(seq(&failed), [1, 3, 6]);
    assert_eq!(seq(&tail), [2, 7]);
}

#[test]
fn the_listing_marks_a_reason_shared_by_several_calls_and_no_other() {
    let f = Fixture::new();
    f.write(&batch_session());
    f.index(&[]);
    let out = f.text(&[]);
    let marked: Vec<&str> = out.lines().filter(|l| l.contains("[explains")).collect();
    assert_eq!(marked.len(), 2, "{out}");
    assert!(marked.iter().all(|l| l.contains(" decision ")
        && l.contains("Run lint and tests together.  [explains 2 calls]")));
    // A session whose every reason has one call prints as it always did.
    let g = Fixture::new();
    g.write(&session());
    g.index(&[]);
    assert!(!g.text(&[]).contains("[explains"));
    assert!(!g.text(&[]).contains("xternal"));
}

// ---- slice 3: events from outside the transcript -------------------------

fn held(f: &Fixture) -> i64 {
    f.db()
        .query_row("SELECT count(*) FROM external_events", [], |r| r.get(0))
        .unwrap()
}

#[test]
fn an_append_prints_its_id_and_lists_among_the_calls_with_what_only_it_carries() {
    let f = Fixture::new();
    f.write(&session());
    f.index(&[]);
    let payload = r#"{"kpi":"K1","value":0.8,"target":0.9,"pass":false}"#;
    let check = f.append(
        "check",
        "keel 0.1.0",
        payload,
        &["--ts", "2026-12-19T10:00:04.500Z"],
    );
    assert_eq!(check, format!("{SESSION}:ext1:check"));
    let amendment = f.append(
        "amendment",
        "keel 0.1.0",
        r#"{"step":"T2","what":"split","why":"too large"}"#,
        &["--ts", "2026-12-19T10:00:09Z"],
    );
    assert_eq!(amendment, format!("{SESSION}:ext2:amendment"));

    let all = f.events(&[]);
    let order: Vec<String> = all
        .iter()
        .map(|e| {
            format!(
                "{}:{}",
                e["call_id"].as_str().unwrap_or("-"),
                e["kind"].as_str().unwrap()
            )
        })
        .collect();
    // The check is dated after call a and before call b; the amendment after
    // every call. Calls and results are where slice 1 put them.
    assert_eq!(
        order,
        [
            "toolu_a:decision",
            "toolu_a:action",
            "toolu_a:result",
            "-:check",
            "toolu_b:decision",
            "toolu_b:action",
            "toolu_b:result",
            "toolu_c:action",
            "toolu_c:result",
            "-:amendment",
        ]
    );
    assert_eq!(
        all.iter()
            .map(|e| e["seq"].as_u64().unwrap())
            .collect::<Vec<_>>(),
        (1..=10).collect::<Vec<_>>()
    );
    let e = &all[3];
    let mut keys: Vec<&str> = e.as_object().unwrap().keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "appended_at",
            "call_id",
            "call_ref",
            "caller",
            "engine",
            "id",
            "kind",
            "line",
            "outcome",
            "payload",
            "payload_sha256",
            "project",
            "provenance",
            "seq",
            "session_id",
            "text",
            "tool",
            "ts",
            "writer"
        ]
    );
    assert_eq!(e["id"], check);
    assert_eq!(e["provenance"], "external");
    assert_eq!(e["writer"], "keel 0.1.0");
    assert_eq!(e["caller"], "model");
    assert_eq!(e["ts"], "2026-12-19T10:00:04.500Z");
    assert_eq!(e["session_id"], SESSION);
    assert_eq!(e["engine"], "claude");
    assert_eq!(e["project"], config::project_slug(&f.cwd));
    assert_eq!(
        e["payload"],
        json!({"kpi": "K1", "value": 0.8, "target": 0.9, "pass": false})
    );
    let compact = serde_json::to_string(&e["payload"]).unwrap();
    assert_eq!(e["text"], compact);
    assert_eq!(e["payload_sha256"], lore_core::digest(compact.as_bytes()));
    assert!(e["call_id"].is_null() && e["call_ref"].is_null() && e["tool"].is_null());
    assert!(e["outcome"].is_null() && e["line"].is_null());
    // The time the row was written is the store's own clock, not the writer's.
    assert!(e["appended_at"].as_str().unwrap().starts_with("20"));
    assert_ne!(e["appended_at"], e["ts"]);

    // `--kind` takes the two new kinds, alone or with the others.
    assert_eq!(f.events(&["--kind", "check"]), vec![all[3].clone()]);
    assert_eq!(f.events(&["--kind", "amendment"]), vec![all[9].clone()]);
    assert_eq!(
        f.events(&["--kind", "check", "--kind", "result"])
            .iter()
            .map(|e| e["seq"].as_u64().unwrap())
            .collect::<Vec<_>>(),
        [3, 4, 7, 9]
    );
    // `--failed` is about calls; the new kinds are never selected by it.
    assert!(f
        .events(&["--failed"])
        .iter()
        .all(|e| e["call_id"] == "toolu_b"));
    // Paging works over the merged list.
    assert_eq!(
        f.events(&["--limit", "2", "--before", "10"])
            .iter()
            .map(|e| e["seq"].as_u64().unwrap())
            .collect::<Vec<_>>(),
        [8, 9]
    );

    // `--json` on the append prints the stored fields.
    let (ok, out, err) = f.append_with(
        &[
            "--session",
            SESSION,
            "--kind",
            "check",
            "--writer",
            "w",
            "--json",
        ],
        "{}",
        &[],
    );
    assert!(ok, "{err}");
    let printed: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(printed["id"], format!("{SESSION}:ext3:check"));
    assert_eq!(printed["caller"], "model");

    // The text listing says what these lines are and who wrote them.
    let text = f.text(&[]);
    assert!(
        text.contains("2 external events") || text.contains("3 external events"),
        "{text}"
    );
    assert!(
        text.contains("check    external[keel 0.1.0; caller model] {\"kpi\":\"K1\""),
        "{text}"
    );
}

#[test]
fn an_event_dated_between_the_calls_of_a_batch_lands_among_that_batchs_events() {
    let f = Fixture::new();
    f.write(&batch_session());
    f.index(&[]);
    f.append(
        "check",
        "w",
        r#"{"n":1}"#,
        &["--ts", "2026-12-19T10:00:02.500Z"],
    );
    f.append(
        "check",
        "w",
        r#"{"n":2}"#,
        &["--ts", "2026-12-19T10:00:03.500Z"],
    );
    let all = f.events(&[]);
    let at = |n: u64| {
        all.iter()
            .position(|e| e["payload"]["n"] == n)
            .unwrap_or_else(|| panic!("no event {n}"))
    };
    // Reasons carry their call's time (p at :02, q at :03), the first event
    // later than 02.5 is q's reason, and the first later than 03.5 is r's.
    assert_eq!(at(1), 1);
    assert_eq!(all[2]["call_id"], "toolu_q");
    assert_eq!(all[at(2) + 1]["call_id"], "toolu_r");
    assert_eq!(all[at(2) + 1]["kind"], "decision");
    // The results of the batch, back in the other order, stay before it.
    assert!(
        at(2)
            > all
                .iter()
                .position(|e| e["call_id"] == "toolu_p" && e["kind"] == "result")
                .unwrap()
    );
}

#[test]
fn two_appends_keep_their_order_when_they_share_a_time_and_a_session_need_not_be_indexed() {
    let f = Fixture::new();
    // No transcript, no index: the session is known by what was appended.
    for n in 1..=3 {
        f.append(
            "check",
            "w",
            &format!(r#"{{"n":{n}}}"#),
            &["--ts", "2026-12-19T10:00:00Z"],
        );
    }
    f.append(
        "amendment",
        "w",
        r#"{"n":0}"#,
        &["--ts", "2026-12-19T09:00:00Z"],
    );
    let e = f.events(&["--session", SESSION]);
    let order: Vec<u64> = e
        .iter()
        .map(|e| e["payload"]["n"].as_u64().unwrap())
        .collect();
    assert_eq!(order, [0, 1, 2, 3]);
    assert!(e.iter().all(|e| e["engine"].is_null()));
    let ids: Vec<&str> = e.iter().map(|e| e["id"].as_str().unwrap()).collect();
    assert_eq!(
        ids[1..],
        [
            format!("{SESSION}:ext1:check"),
            format!("{SESSION}:ext2:check"),
            format!("{SESSION}:ext3:check"),
        ]
    );
    let out = f.text(&["--session", SESSION]);
    assert!(
        out.contains("(unknown)") && !out.contains("no tool calls are indexed"),
        "{out}"
    );
    // A session nobody appended to and nobody indexed is still unknown.
    let (ok, _, err) = f.lore(&["events", "--session", "nobody"]);
    assert!(!ok && !err.is_empty());
    // Without `--ts` the time is now, which is later than a past one.
    let id = f.append("check", "w", r#"{"n":4}"#, &[]);
    assert_eq!(id, format!("{SESSION}:ext5:check"));
    let last = f.events(&["--session", SESSION]).pop().unwrap();
    assert_eq!(last["payload"]["n"], 4);
    assert!(
        last["ts"].as_str().unwrap().len() >= 24 && last["ts"].as_str().unwrap().ends_with('Z')
    );
}

#[test]
fn an_append_that_is_not_a_bounded_object_for_a_known_kind_is_refused_and_stores_nothing() {
    let f = Fixture::new();
    f.write(&session());
    f.index(&[]);
    let base = ["--session", SESSION, "--kind", "check", "--writer", "w"];
    let refuse = |what: &str, args: &[&str], stdin: &str| {
        let (ok, out, err) = f.append_with(args, stdin, &[]);
        assert!(
            !ok && out.is_empty() && !err.is_empty(),
            "{what}: {out} {err}"
        );
    };
    // Kind.
    refuse(
        "kind thought",
        &["--session", SESSION, "--kind", "thought", "--writer", "w"],
        "{}",
    );
    refuse(
        "kind decision",
        &["--session", SESSION, "--kind", "decision", "--writer", "w"],
        "{}",
    );
    refuse(
        "kind result",
        &["--session", SESSION, "--kind", "result", "--writer", "w"],
        "{}",
    );
    refuse("no kind", &["--session", SESSION, "--writer", "w"], "{}");
    refuse(
        "two kinds",
        &[
            "--session",
            SESSION,
            "--kind",
            "check",
            "--kind",
            "amendment",
            "--writer",
            "w",
        ],
        "{}",
    );
    // Session, writer and time.
    refuse("no session", &["--kind", "check", "--writer", "w"], "{}");
    refuse(
        "bad session",
        &["--session", "../etc", "--kind", "check", "--writer", "w"],
        "{}",
    );
    refuse(
        "no writer",
        &["--session", SESSION, "--kind", "check"],
        "{}",
    );
    let long = "w".repeat(65);
    refuse(
        "long writer",
        &["--session", SESSION, "--kind", "check", "--writer", &long],
        "{}",
    );
    for ts in [
        "yesterday",
        "2026-12-19",
        "2026-12-19T10:00Z",
        "2026-02-30T10:00:00Z",
        "2026-12-19T10:00:00+01:00",
    ] {
        let mut args = base.to_vec();
        args.extend(["--ts", ts]);
        refuse(ts, &args, "{}");
    }
    // The payload: not an object, no JSON, nothing, too deep, too long.
    for (what, input) in [
        ("array", "[1]"),
        ("string", "\"x\""),
        ("number", "1"),
        ("null", "null"),
        ("not json", "{\"a\":"),
        ("empty", ""),
        ("two objects", "{} {}"),
        ("depth 5", r#"{"a":{"b":{"c":{"d":{"e":1}}}}}"#),
        (
            "depth 200",
            &format!("{{\"a\":{}1{}}}", "[".repeat(200), "]".repeat(200)),
        ),
    ] {
        refuse(what, &base, input);
    }
    let over = format!(r#"{{"t":"{}"}}"#, "x".repeat(4089));
    assert_eq!(over.len(), 4097);
    refuse("4,097 bytes", &base, &over);
    // What is read from stdin is bounded before it is parsed.
    let padded = format!("{}{{}}", " ".repeat(20_000));
    refuse("20,000 bytes of input", &base, &padded);
    // Flags of the other command, and arguments nobody reads, are refused.
    refuse(
        "positional",
        &[
            "extra",
            "--session",
            SESSION,
            "--kind",
            "check",
            "--writer",
            "w",
        ],
        "{}",
    );
    refuse(
        "read flag",
        &[
            "--session",
            SESSION,
            "--kind",
            "check",
            "--writer",
            "w",
            "--limit",
            "3",
        ],
        "{}",
    );
    let (ok, _, _) = f.lore(&["events", "--writer", "w"]);
    assert!(!ok);
    assert_eq!(held(&f), 0);

    // The same limits from the inside: four containers, 4,096 bytes, and
    // input that has the room of indentation.
    let id = |input: &str| f.append_with(&base, input, &[]);
    assert!(id(r#"{"a":{"b":{"c":{"d":1}}}}"#).0);
    assert!(id(&format!(r#"{{"t":"{}"}}"#, "x".repeat(4088))).0);
    assert!(id(&format!("{{\n{}\"a\": 1\n}}", " ".repeat(8_000))).0);
    assert_eq!(held(&f), 3);
    // Nothing was staged, remembered or believed on the way.
    assert!(
        !f.root.join("pending").exists()
            || fs::read_dir(f.root.join("pending"))
                .unwrap()
                .next()
                .is_none()
    );
    let beliefs: i64 = f
        .db()
        .query_row("SELECT count(*) FROM beliefs", [], |r| r.get(0))
        .unwrap();
    assert_eq!(beliefs, 0);
}

#[test]
fn a_secret_in_a_payload_or_a_writer_is_a_placeholder_in_the_store_and_in_the_output() {
    let f = Fixture::new();
    f.write(&session());
    f.index(&[]);
    let payload = format!(
        r#"{{"note":"key {SECRET}","{SECRET}":1,"list":["{SECRET}"],"nested":{{"deep":"{SECRET}"}}}}"#
    );
    f.append("check", &format!("w {SECRET}"), &payload, &[]);
    for args in [&["--kind", "check"][..], &[]] {
        let events = f.events(args);
        let e = events.iter().find(|e| e["kind"] == "check").unwrap();
        let shown = e.to_string();
        assert!(
            !shown.contains(SECRET) && shown.contains("[REDACTED"),
            "{shown}"
        );
        assert!(e["writer"].as_str().unwrap().contains("[REDACTED"));
        assert!(e["payload"]["note"].as_str().unwrap().contains("[REDACTED"));
    }
    assert!(!f.text(&[]).contains(SECRET));
    let needle = SECRET.as_bytes();
    let mut stored = 0;
    for entry in fs::read_dir(&f.root).unwrap() {
        let path = entry.unwrap().path();
        if path.is_file() {
            let bytes = fs::read(&path).unwrap();
            stored += bytes.len();
            assert!(
                !bytes.windows(needle.len()).any(|w| w == needle),
                "{path:?}"
            );
        }
    }
    assert!(stored > 0);
    // A scrubber gap closed after the append covers the row: this one holds
    // what an earlier scrubber let through.
    f.db()
        .execute(
            "INSERT INTO external_events(session_id, project, kind, ts, writer, caller, payload, payload_sha256, appended_at)
             VALUES (?, 'p', 'check', '2026-12-19T10:00:00Z', 'curl --token abc123def', 'model',
                     '{\"cmd\":\"curl --token abc123def\"}', 'x', 'now')",
            [SESSION],
        )
        .unwrap();
    let events = f.events(&["--kind", "check"]);
    let old = events
        .iter()
        .find(|e| e["payload"]["cmd"].is_string())
        .unwrap();
    assert_eq!(old["payload"]["cmd"], "curl --token [REDACTED:value]");
    assert_eq!(old["writer"], "curl --token [REDACTED:value]");
    assert!(!f.text(&[]).contains("abc123def"));
}

#[test]
fn the_caller_class_is_recorded_as_lore_classifies_it_and_shown() {
    let f = Fixture::new();
    f.write(&session());
    f.index(&[]);
    // What each environment makes of the caller, per `standalone::authority`:
    // no marker and a pipe on stdin is `model`; a tool call of an agent, a
    // Codex or oh-my-pi shell and the write gate switched off are
    // `interactive`; a hook of Claude Code is `model`.
    let cases: [(&[(&str, &str)], &str); 7] = [
        (&[], "model"),
        (&[("AI_AGENT", "claude-code_2.1.228_agent")], "interactive"),
        (
            &[
                ("AI_AGENT", "claude-code_2.1.228_harness"),
                ("CLAUDECODE", "1"),
                ("CLAUDE_PROJECT_DIR", "/x"),
            ],
            "model",
        ),
        (&[("CODEX_THREAD_ID", "t1")], "interactive"),
        (&[("PI_SESSION_ID", "p1")], "interactive"),
        (&[("LORE_WRITE_GATE", "off")], "interactive"),
        (&[("CLAUDECODE", "1")], "interactive"),
    ];
    for (n, (env, _)) in cases.iter().enumerate() {
        let (ok, out, err) = f.append_with(
            &[
                "--session",
                SESSION,
                "--kind",
                "check",
                "--writer",
                "gate",
                "--ts",
                "2026-12-19T11:00:00Z",
            ],
            &format!(r#"{{"case":{n}}}"#),
            env,
        );
        assert!(ok, "{n}: {out} {err}");
    }
    let events = f.events(&["--kind", "check"]);
    let seen: Vec<&str> = events
        .iter()
        .map(|e| e["caller"].as_str().unwrap())
        .collect();
    let expected: Vec<&str> = cases.iter().map(|c| c.1).collect();
    assert_eq!(seen, expected);
    let text = f.text(&["--kind", "check"]);
    assert!(text.contains("external[gate; caller model]"), "{text}");
    assert!(
        text.contains("external[gate; caller interactive]"),
        "{text}"
    );
    // `terminal` needs a terminal on stdin; a pipe is never one. The library
    // test in `events.rs` records it with an injected caller.
    assert!(!seen.contains(&"terminal"));
}

#[test]
fn an_append_is_local_only_and_touches_no_search_index_message_log_or_memory() {
    let f = Fixture::new();
    f.write(&session());
    f.index(&[]);
    let count = |table: &str| -> i64 {
        f.db()
            .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
            .unwrap()
    };
    let before: Vec<i64> = [
        "msg",
        "sync_ops",
        "tool_action_fts",
        "tool_actions",
        "beliefs",
    ]
    .iter()
    .map(|t| count(t))
    .collect();
    let memory_before = fs::read_dir(&f.root).unwrap().count();
    f.append("check", "gate", r#"{"word":"Zanzibarquartz","n":1}"#, &[]);
    f.append(
        "amendment",
        "gate",
        r#"{"word":"Zanzibarquartz","n":2}"#,
        &[],
    );
    let after: Vec<i64> = [
        "msg",
        "sync_ops",
        "tool_action_fts",
        "tool_actions",
        "beliefs",
    ]
    .iter()
    .map(|t| count(t))
    .collect();
    assert_eq!(before, after);
    let (ok, out, err) = f.lore(&["search", "Zanzibarquartz"]);
    assert!(ok && !out.contains("Zanzibarquartz"), "{out} {err}");
    let (ok, out, err) = f.lore(&["search", "Zanzibarquartz", "--actions"]);
    assert!(ok && !out.contains("Zanzibarquartz"), "{out} {err}");
    // No other table of the store holds the word: not the index, not a
    // shadow table of it, not the sync log.
    let db = f.db();
    let tables: Vec<String> = db
        .prepare("SELECT name FROM sqlite_master WHERE type='table' AND name <> 'external_events'")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    for table in tables {
        let mut stmt = db.prepare(&format!("SELECT * FROM \"{table}\"")).unwrap();
        let columns = stmt.column_count();
        let mut rows = stmt.query([]).unwrap();
        while let Some(row) = rows.next().unwrap() {
            for i in 0..columns {
                let text = match row.get_ref(i).unwrap() {
                    rusqlite::types::ValueRef::Text(t) | rusqlite::types::ValueRef::Blob(t) => {
                        String::from_utf8_lossy(t).to_lowercase()
                    }
                    _ => continue,
                };
                assert!(!text.contains("zanzibarquartz"), "{table}");
            }
        }
    }
    // No file was added to the store root for it (no pending proposal, no
    // memory entry), only the database's own.
    let names: Vec<String> = fs::read_dir(&f.root)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert!(names.len() >= memory_before, "{names:?}");
    assert!(
        !names
            .iter()
            .any(|n| n.contains("pending") || n.contains("memory")),
        "{names:?}"
    );
}

#[test]
fn a_reindex_keeps_the_events_and_the_session_leaving_the_index_or_a_reset_removes_them() {
    let f = Fixture::new();
    f.write(&session());
    f.index(&[]);
    f.append(
        "check",
        "gate",
        r#"{"n":1}"#,
        &["--ts", "2026-12-19T10:00:04Z"],
    );
    f.append(
        "amendment",
        "gate",
        r#"{"n":2}"#,
        &["--ts", "2026-12-19T10:00:09Z"],
    );
    // Replacing a session's actions after its transcript changed, or by force,
    // is not leaving the index: the events cannot be read from anywhere else.
    f.index(&["--force"]);
    assert_eq!(held(&f), 2);
    let mut grown = session();
    grown.push(say("2026-12-19T10:00:10Z", "Done."));
    f.write(&grown);
    f.index(&[]);
    f.index(&["--force"]);
    assert_eq!(held(&f), 2);
    assert_eq!(f.events(&["--kind", "check"]).len(), 1);
    assert_eq!(f.events(&["--kind", "decision"]).len(), 2);
    // The session turns out to be one of LORE's own: it leaves the index, and
    // what was appended to it goes along.
    let mut internal = session();
    internal[0] = prompt("You are the background memory reviewer for a coding agent. Read this.");
    f.write(&internal);
    f.index(&["--force"]);
    assert_eq!(held(&f), 0);
    let (ok, _, err) = f.lore(&["events", "--session", SESSION]);
    assert!(!ok && !err.is_empty());

    // `lore reset --index` drops the index tables, and this one with them.
    let g = Fixture::new();
    g.write(&session());
    g.index(&[]);
    g.append("check", "gate", r#"{"n":1}"#, &[]);
    assert_eq!(held(&g), 1);
    let (ok, out, err) = g.lore_with(
        &["reset", "--index"],
        None,
        &[("AI_AGENT", "claude-code_2.1.228_agent")],
    );
    assert!(ok, "{out} {err}");
    assert!(out.contains("external_events"), "{out}");
    let gone: i64 = g
        .db()
        .query_row(
            "SELECT count(*) FROM sqlite_master WHERE name='external_events'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(gone, 0);
    let (ok, _, _) = g.lore(&["events", "--session", SESSION]);
    assert!(!ok);
}

#[test]
fn a_store_from_before_the_table_gains_it_on_first_use_and_the_older_statements_run_beside_it() {
    let f = Fixture::new();
    f.write(&session());
    f.index(&[]);
    // What a 0.62.50 store has: no table, no index, no trigger.
    let strip = || {
        f.db()
            .execute_batch(
                "DROP TRIGGER external_events_append_only;
                 DROP INDEX external_events_session;
                 DROP TABLE external_events;",
            )
            .unwrap();
    };
    let present = || -> i64 {
        f.db()
            .query_row(
                "SELECT count(*) FROM sqlite_master WHERE name IN
                 ('external_events', 'external_events_session', 'external_events_append_only')",
                [],
                |r| r.get(0),
            )
            .unwrap()
    };
    strip();
    assert_eq!(present(), 0);
    // Reading is the first use.
    assert_eq!(f.events(&[]).len(), 8);
    assert_eq!(present(), 3);
    // So is indexing.
    strip();
    f.index(&["--force"]);
    assert_eq!(present(), 3);
    // And so is appending.
    strip();
    f.append("check", "gate", r#"{"n":1}"#, &[]);
    assert_eq!(present(), 3);
    assert_eq!(held(&f), 1);

    // The statements 0.62.50 runs against the tables it knows, naming its
    // columns, still run with the table there.
    let db = f.db();
    db.execute(
        "INSERT INTO tool_actions(session_id, call_id, project, transcript, ts, tool, action, call_line, call_ref, secret, unsearched,
                                  why, why_line, why_offset, why_len, why_sha256)
         VALUES (?, 'toolu_old', 'p', '/t', '2026-12-19T10:00:09Z', 'Bash', 'make old', 9, 'deadbeef', 0, 0, 'Older.', 8, 1, 1, 'w')
         ON CONFLICT(session_id, call_id) DO NOTHING",
        [SESSION],
    )
    .unwrap();
    db.execute(
        "UPDATE tool_actions SET result_line=?, result_offset=?, result_len=?, result_sha256=?,
                is_error=coalesce(?, is_error) WHERE session_id=? AND call_id=?",
        rusqlite::params![10, 1, 1, "r", true, SESSION, "toolu_old"],
    )
    .unwrap();
    let rows: i64 = db
        .query_row(
            "SELECT count(*) FROM tool_actions WHERE session_id=? AND why IS NOT NULL",
            [SESSION],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(rows, 3);
    drop(db);
    assert!(f.events(&[]).iter().any(|e| e["call_id"] == "toolu_old"));
    // Its `delete_session` is two DELETEs and leaves the events alone.
    let db = f.db();
    db.execute(
        "DELETE FROM tool_action_fts WHERE rowid IN (SELECT id FROM tool_actions WHERE session_id=?)",
        [SESSION],
    )
    .unwrap();
    db.execute("DELETE FROM tool_actions WHERE session_id=?", [SESSION])
        .unwrap();
    drop(db);
    assert_eq!(f.events(&["--kind", "check"]).len(), 1);
}

#[test]
fn a_stored_event_cannot_be_updated_and_verify_checks_the_digest_of_what_was_stored() {
    let f = Fixture::new();
    f.write(&session());
    f.index(&[]);
    f.append("check", "gate", r#"{"ok":true}"#, &[]);
    let db = f.db();
    let error = db
        .execute("UPDATE external_events SET payload='{\"ok\":false}'", [])
        .unwrap_err()
        .to_string();
    assert!(error.contains("append-only"), "{error}");
    drop(db);
    let verified = |f: &Fixture| -> Vec<(String, Option<String>)> {
        f.events(&["--verify"])
            .iter()
            .filter(|e| e["kind"] == "check")
            .map(|e| {
                (
                    e["kind"].as_str().unwrap().to_owned(),
                    e.get("verified").map(|v| v.as_str().unwrap().to_owned()),
                )
            })
            .collect()
    };
    assert_eq!(verified(&f), [("check".into(), Some("ok".into()))]);
    // Without the flag no event carries the field.
    assert!(f.events(&[]).iter().all(|e| e.get("verified").is_none()));
    // Whoever can open the file can drop the trigger; the digest then shows
    // that the stored payload is not the one that was appended.
    let db = f.db();
    db.execute_batch("DROP TRIGGER external_events_append_only")
        .unwrap();
    db.execute("UPDATE external_events SET payload='{\"ok\":false}'", [])
        .unwrap();
    drop(db);
    assert_eq!(verified(&f), [("check".into(), Some("changed".into()))]);
    // The next open of the store puts the trigger back.
    f.events(&[]);
    let again = f
        .db()
        .execute("UPDATE external_events SET writer='x'", [])
        .is_err();
    assert!(again);
}

#[test]
fn the_help_names_the_append_command_and_the_new_kinds() {
    let f = Fixture::new();
    let (ok, out, _) = f.lore(&["--help"]);
    assert!(ok);
    assert!(
        out.contains("events append --session ID --kind check|amendment --writer NAME"),
        "{out}"
    );
    assert!(
        out.contains("decision|action|result|check|amendment"),
        "{out}"
    );
}

fn rusqlite_path(root: &Path) -> PathBuf {
    let found: Vec<PathBuf> = fs::read_dir(root)
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "db"))
        .collect();
    assert_eq!(found.len(), 1, "{found:?}");
    found[0].clone()
}
