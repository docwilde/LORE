//! Shared helpers for the integration tests.
//!
//! Every test works in a temp directory with its own HOME and state
//! directory, and the binary runs with a cleared environment: no real home,
//! no real Claude Code, no agent markers.
#![allow(dead_code)]

use keel::approve::{self, Approved, Caller, Tty};
use keel::checks::CheckRunner;
use keel::state::Paths;
use keel::util::Clock;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

pub struct Env {
    pub dir: tempfile::TempDir,
    pub proj: PathBuf,
    pub state: PathBuf,
    pub home: PathBuf,
}

pub const HUMAN: Tty = Tty {
    stdin: true,
    stdout: true,
};

impl Env {
    pub fn new() -> Env {
        let dir = tempfile::Builder::new()
            .prefix("keel-test-")
            .tempdir()
            .unwrap();
        let base = std::fs::canonicalize(dir.path()).unwrap();
        let proj = base.join("proj");
        let state = base.join("state");
        let home = base.join("home");
        for d in [&proj, &state, &home] {
            std::fs::create_dir_all(d).unwrap();
        }
        Env {
            dir,
            proj,
            state,
            home,
        }
    }

    pub fn git_repo() -> Env {
        let e = Env::new();
        e.git(&["init", "-q", "-b", "main"]);
        e.write(".gitignore", ".keel/\n");
        e.write("README.md", "hello\n");
        e.git(&["add", "-A"]);
        e.git(&["commit", "-q", "-m", "init"]);
        e
    }

    pub fn paths(&self) -> Paths {
        Paths::new(self.proj.clone(), self.state.clone())
    }

    pub fn write(&self, rel: &str, text: &str) {
        let p = self.proj.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    pub fn read(&self, rel: &str) -> String {
        std::fs::read_to_string(self.proj.join(rel)).unwrap()
    }

    pub fn exists(&self, rel: &str) -> bool {
        self.proj.join(rel).exists()
    }

    pub fn git(&self, args: &[&str]) -> String {
        let out = Command::new("git")
            .args(args)
            .current_dir(&self.proj)
            .env_clear()
            .env("PATH", std::env::var("PATH").unwrap_or_default())
            .env("HOME", &self.home)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@example.invalid")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@example.invalid")
            .env("LC_ALL", "C")
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    /// The built binary with a cleared environment.
    pub fn cmd(&self, args: &[&str]) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_keel"));
        c.args(args)
            .current_dir(&self.proj)
            .env_clear()
            .env("PATH", std::env::var("PATH").unwrap_or_default())
            .env("HOME", &self.home)
            .env("KEEL_STATE_DIR", &self.state)
            .env("TMPDIR", std::env::temp_dir())
            .env("LC_ALL", "C")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1");
        c
    }

    /// Run the binary, piping `stdin` to it.
    pub fn run(&self, args: &[&str], stdin: &str) -> Output {
        run_with(self.cmd(args), stdin)
    }

    /// Install a contract and approve it through the library with an injected
    /// human caller. The binary cannot do this without a terminal, by design.
    pub fn approve_with(
        &self,
        contract: &str,
        clock: &dyn Clock,
        runner: &dyn CheckRunner,
    ) -> Approved {
        self.write("keel.toml", contract);
        let sha = keel::contract::hash(contract.as_bytes());
        approve::approve(
            &self.paths(),
            &Caller::Human,
            &HUMAN,
            approve::confirmation_prefix(&sha),
            clock,
            runner,
        )
        .unwrap_or_else(|e| panic!("approve failed: {e}"))
    }

    pub fn approve(&self, contract: &str) -> Approved {
        self.approve_with(
            contract,
            &keel::util::SystemClock,
            &keel::checks::ShellRunner,
        )
    }

    pub fn stop_payload(&self, message: Option<&str>) -> String {
        let mut v = serde_json::json!({
            "session_id": "s1",
            "transcript_path": "/dev/null",
            "cwd": self.proj,
            "hook_event_name": "Stop",
            "stop_hook_active": false,
        });
        if let Some(m) = message {
            v["last_assistant_message"] = serde_json::json!(m);
        }
        v.to_string()
    }

    /// Run `keel stop` and return (exit code, stdout).
    pub fn stop(&self, message: Option<&str>) -> (i32, String) {
        let out = self.run(&["stop"], &self.stop_payload(message));
        (
            out.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&out.stdout).trim().to_string(),
        )
    }

    /// Run `keel stop` with an arbitrary working directory in the payload.
    pub fn stop_from(&self, cwd: &Path) -> (i32, String) {
        let payload = serde_json::json!({
            "session_id": "s1",
            "transcript_path": "/dev/null",
            "cwd": cwd,
            "hook_event_name": "Stop",
            "stop_hook_active": false,
        })
        .to_string();
        let mut c = self.cmd(&["stop"]);
        c.current_dir(cwd);
        let out = run_with(c, &payload);
        (
            out.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&out.stdout).trim().to_string(),
        )
    }

    /// Feed a successful file-writing tool event to `keel event`.
    pub fn write_event(&self, tool: &str, file_path: &Path) {
        let payload = serde_json::json!({
            "session_id": "s1",
            "cwd": self.proj,
            "hook_event_name": "PostToolUse",
            "tool_name": tool,
            "tool_input": {"file_path": file_path},
            "tool_response": {},
        })
        .to_string();
        let o = self.run(&["event"], &payload);
        assert_eq!(o.status.code(), Some(0));
    }

    pub fn db(&self) -> rusqlite::Connection {
        rusqlite::Connection::open(self.proj.join(".keel/keel.db")).unwrap()
    }
}

pub fn run_with(mut c: Command, stdin: &str) -> Output {
    use std::io::Write;
    let mut child = c
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    {
        let mut si = child.stdin.take().unwrap();
        let _ = si.write_all(stdin.as_bytes());
    }
    child.wait_with_output().unwrap()
}

pub fn text(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

pub fn err_text(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

/// A contract with one objective, one KPI, one derived spec.
pub fn contract(kpi_cmd: &str, spec_cmd: &str, budget: &str, extra: &str) -> String {
    format!(
        r#"keel = 1
title = "test contract"
{extra}
[budget]
{budget}

[[objective]]
id = "O1"
text = "the goal"

  [[objective.kpi]]
  id = "K1"
  text = "lines"
  measure = {{ run = "{kpi_cmd}", parse = "number" }}
  target = {{ op = ">=", value = 3 }}
  no_regress = true

[[spec]]
id = "S1"
origin = "derived"
objective = ["O1"]
text = "the requirement"
check = [{{ run = "{spec_cmd}" }}]
"#
    )
}

pub fn exists(p: &Path) -> bool {
    p.exists()
}

/// Every value of every table of a SQLite file, as one string, for leak scans.
pub fn dump_db(path: &Path) -> String {
    let conn = rusqlite::Connection::open(path).unwrap();
    let mut tables: Vec<String> = Vec::new();
    {
        let mut st = conn
            .prepare(
                "SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'",
            )
            .unwrap();
        let rows = st.query_map([], |r| r.get::<_, String>(0)).unwrap();
        for r in rows {
            tables.push(r.unwrap());
        }
    }
    let mut out = String::new();
    for t in tables {
        let mut st = conn.prepare(&format!("SELECT * FROM {t}")).unwrap();
        let n = st.column_count();
        let mut rows = st.query([]).unwrap();
        while let Some(row) = rows.next().unwrap() {
            out.push_str(&t);
            for i in 0..n {
                let v: rusqlite::types::Value = row.get(i).unwrap();
                out.push_str(&format!(" | {v:?}"));
            }
            out.push('\n');
        }
    }
    out
}

pub fn scalar_i64(conn: &rusqlite::Connection, sql: &str) -> i64 {
    conn.query_row(sql, [], |r| r.get(0)).unwrap()
}
