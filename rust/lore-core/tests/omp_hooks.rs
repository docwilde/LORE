use lore_core::{config::Config, files};
use serde_json::{json, Value};
use std::{
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};

const SESSION: &str = "01a27236-9248-7470-8f49-8a1a04f62f81";

fn lore(home: &Path, cfg: &Config, args: &[&str], env: &[(&str, &str)], input: &Value) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_lore-rs"))
        .args(args)
        .env_clear()
        .env("HOME", home)
        .env("PATH", "/usr/bin:/bin")
        .env("LORE_ROOT", &cfg.root)
        .env("LORE_PROJECTS_DIR", &cfg.projects)
        .env("LORE_CODEX_SESSIONS_DIR", &cfg.codex_sessions)
        .env("LORE_OMP_SESSIONS_DIR", &cfg.omp_sessions)
        .env("LORE_DISABLE_SYNC", "1")
        .env("LORE_CLAUDE_BIN", "/provider/must/never/be/launched")
        .env("LORE_OMP_BIN", "/provider/must/never/be/launched")
        .envs(env.iter().copied())
        .current_dir(home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    write!(child.stdin.as_mut().unwrap(), "{input}").unwrap();
    drop(child.stdin.take());
    child.wait_with_output().unwrap()
}

fn hook(home: &Path, cfg: &Config, event: &str) -> Output {
    let input = json!({"cwd":home,"session_id":"omp-fixture","prompt":"fixture"});
    lore(
        home,
        cfg,
        &["hook", "--engine", "omp", "--event", event],
        &[],
        &input,
    )
}

fn fixture() -> (tempfile::TempDir, Config) {
    let home = tempfile::tempdir().unwrap();
    let mut cfg = Config::for_root(home.path().join("store"));
    cfg.omp_sessions = home.path().join("omp/sessions");
    files::private_dir(&cfg.root).unwrap();
    (home, cfg)
}

/// A session as omp 19.6.0 writes it: the title slot, the header, entries.
fn session(cfg: &Config, cwd: &Path, rows: &[Value]) -> PathBuf {
    let path = cfg
        .omp_sessions
        .join("--fixture--")
        .join(format!("2026-12-14T01-00-00-000Z_{SESSION}.jsonl"));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let head = [
        json!({"type":"title","v":1,"title":"","updatedAt":"2026-12-14T01:00:00.000Z","pad":"   "}),
        json!({"type":"session","version":3,"id":SESSION,"timestamp":"2026-12-14T01:00:00.000Z","cwd":cwd}),
    ];
    let raw = head
        .iter()
        .chain(rows)
        .map(|row| format!("{row}\n"))
        .collect::<String>();
    std::fs::write(&path, raw).unwrap();
    path
}

fn message(id: &str, message: Value) -> Value {
    json!({"type":"message","id":id,"parentId":null,"timestamp":"2026-12-14T01:00:01.000Z","message":message})
}

#[test]
fn omp_startup_injects_memory() {
    let (home, cfg) = fixture();
    std::fs::write(cfg.root.join("USER.md"), "- Curated startup fixture\n").unwrap();

    let output = hook(home.path(), &cfg, "session-start");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let frame: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(frame["hookSpecificOutput"]["hookEventName"], "SessionStart");
    let text = frame["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap();
    assert!(text.contains("Curated startup fixture"));
    assert!(text.contains("In oh-my-pi, this snapshot is injected"));
}

#[test]
fn omp_sessions_are_indexed_and_searchable() {
    let (home, cfg) = fixture();
    let cwd = home.path().join("repo");
    std::fs::create_dir(&cwd).unwrap();
    session(
        &cfg,
        &cwd,
        &[
            json!({"type":"custom_message","customType":"lore","content":"LORE MEMORY snapshot","display":false,"id":"c","parentId":null,"timestamp":"t"}),
            message(
                "u1",
                json!({"role":"user","content":[{"type":"text","text":"why does the quarzite fixture fail with sk-abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ012345"}]}),
            ),
            message(
                "a1",
                json!({"role":"assistant","content":[{"type":"toolCall","id":"call-1","name":"bash","arguments":{"command":"make quarzite"}}]}),
            ),
            message(
                "r1",
                json!({"role":"toolResult","toolCallId":"call-1","toolName":"bash","content":[{"type":"text","text":"quarzite table missing"}],"isError":true}),
            ),
            message(
                "a2",
                json!({"role":"assistant","content":[{"type":"text","text":"the quarzite table is created by make db"}]}),
            ),
        ],
    );
    let output = lore(home.path(), &cfg, &["index"], &[], &json!(null));
    assert!(output.status.success(), "{output:?}");
    let output = lore(
        home.path(),
        &cfg,
        &["search", "--all", "--json", "quarzite"],
        &[],
        &json!(null),
    );
    assert!(output.status.success(), "{output:?}");
    let hits: Vec<Value> = serde_json::from_slice(&output.stdout).unwrap();
    let hits: Vec<_> = hits
        .iter()
        .map(|hit| {
            assert_eq!(hit["session_id"], SESSION);
            (
                hit["role"].as_str().unwrap(),
                hit["snippet"].as_str().unwrap(),
                hit["outcome"].as_str(),
            )
        })
        .collect();
    assert!(
        hits.contains(&(
            "assistant",
            "the [quarzite] table is created by make db",
            None
        )),
        "{hits:?}"
    );
    assert!(
        hits.contains(&(
            "user",
            "why does the [quarzite] fixture fail with [REDACTED:api-key]",
            None
        )),
        "{hits:?}"
    );
    assert!(
        hits.contains(&("tool", "make [quarzite]", Some("error"))),
        "{hits:?}"
    );
    assert_eq!(hits.len(), 3, "{hits:?}");
    // LORE's own snapshot, injected into the session, is not the session's.
    let output = lore(
        home.path(),
        &cfg,
        &["search", "--all", "--json", "snapshot"],
        &[],
        &json!(null),
    );
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stdout).unwrap(),
        json!([])
    );
}

#[test]
fn omp_review_hooks_refuse_a_missing_or_misplaced_transcript() {
    let (home, cfg) = fixture();
    let cwd = home.path().join("repo");
    std::fs::create_dir(&cwd).unwrap();
    for event in ["pre-compact", "session-end"] {
        let args = ["hook", "--engine", "omp", "--event", event];
        let missing = json!({"cwd":cwd,"session_id":SESSION});
        let output = lore(home.path(), &cfg, &args, &[], &missing);
        assert!(!output.status.success(), "{event}: {output:?}");
        let outside =
            json!({"cwd":cwd,"session_id":SESSION,"transcript_path":home.path().join("x.jsonl")});
        let output = lore(home.path(), &cfg, &args, &[], &outside);
        assert_eq!(output.stderr, b"lore-rs: unsafe_path\n", "{event}");
    }
    assert!(!cfg.root.join(".derived").exists());
}

#[test]
fn omp_prompts_carry_opted_in_graph_context() {
    let (home, cfg) = fixture();
    let conn = lore_core::store::connect(&cfg).unwrap();
    conn.execute("INSERT INTO beliefs(subject,claim,confidence,status,created,updated,uid) VALUES('user','Graph fixture prefers reviewed Rust changes',0.9,'active','2026-12-14','2026-12-14','omp-hook-fixture')", []).unwrap();
    let input = json!({"cwd":home.path(),"session_id":SESSION,"prompt":"reviewed Rust changes"});
    let graph = [("LORE_GRAPH_CONTEXT", "1")];
    for (event, name) in [
        ("session-start", "SessionStart"),
        ("prompt", "UserPromptSubmit"),
    ] {
        let args = ["hook", "--engine", "omp", "--event", event];
        let output = lore(home.path(), &cfg, &args, &graph, &input);
        assert!(output.status.success(), "{output:?}");
        let frame: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(frame["hookSpecificOutput"]["hookEventName"], name);
        let text = frame["hookSpecificOutput"]["additionalContext"]
            .as_str()
            .unwrap();
        assert!(
            text.contains("Graph fixture prefers reviewed Rust changes"),
            "{event}: {text}"
        );
        // Off by default.
        let output = lore(home.path(), &cfg, &args, &[], &input);
        assert!(
            !String::from_utf8_lossy(&output.stdout).contains("Graph fixture"),
            "{event}"
        );
    }
}

#[test]
fn doctor_lists_the_omp_reviewer() {
    let (home, cfg) = fixture();
    // A stand-in for the CLI: doctor only looks for the file.
    let installed = home.path().join("omp");
    std::fs::write(&installed, "#!/bin/sh\n").unwrap();
    let installed = installed.to_str().unwrap();
    for (program, found) in [(installed, true), ("/omp/is/not/installed", false)] {
        let output = lore(
            home.path(),
            &cfg,
            &["doctor"],
            &[("LORE_OMP_BIN", program)],
            &json!(null),
        );
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(report["reviewers"]["omp"], found, "{program}");
    }
}
