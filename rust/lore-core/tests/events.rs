//! `lore events` through the binary: a private HOME, store and projects
//! directory, a checkout of its own (so the project is not the machine's),
//! and a transcript indexed by `lore index`.
use lore_core::config;
use serde_json::{json, Value};
use std::{
    fs,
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
        let output = Command::new(env!("CARGO_BIN_EXE_lore-rs"))
            .args(args)
            .current_dir(&self.cwd)
            .env_clear()
            .env("HOME", &self.home)
            .env("LORE_ROOT", &self.root)
            .env("LORE_PROJECTS_DIR", &self.projects)
            .env("LORE_CODEX_SESSIONS_DIR", self.home.join("codex-sessions"))
            .env("LORE_DISABLE_SYNC", "1")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        (
            output.status.success(),
            String::from_utf8(output.stdout).unwrap(),
            String::from_utf8(output.stderr).unwrap(),
        )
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
    for event in &events {
        assert_eq!(fields(event), documented, "{event}");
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

fn rusqlite_path(root: &Path) -> PathBuf {
    let found: Vec<PathBuf> = fs::read_dir(root)
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "db"))
        .collect();
    assert_eq!(found.len(), 1, "{found:?}");
    found[0].clone()
}
