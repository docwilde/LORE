//! Who may answer LORE's review prompt, driven through a real pseudo-terminal.
#![cfg(target_os = "linux")]
use serde_json::{json, Value};
use std::{
    fs::{self, File},
    io::{Read, Write},
    os::{fd::FromRawFd, unix::process::CommandExt},
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

const PLUGIN: (&str, &str) = ("AI_AGENT", "claude-code_2-1-353_harness");
const AGENT_SHELL: (&str, &str) = ("AI_AGENT", "claude-code_2-1-353_agent");
const ASKS: &str = "c = cancel";

struct Fixture {
    _dir: tempfile::TempDir,
    home: PathBuf,
    cwd: PathBuf,
}

/// The child's terminal: what it printed so far, and the keys to type.
struct Terminal {
    child: Child,
    keys: File,
    seen: Arc<Mutex<Vec<u8>>>,
}

fn pty() -> (File, File) {
    let (mut main, mut side) = (0, 0);
    // SAFETY: both pointers are live; no name, settings or size is asked for.
    let opened = unsafe {
        libc::openpty(
            &mut main,
            &mut side,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    assert_eq!(opened, 0);
    // SAFETY: openpty handed over two descriptors that nothing else owns.
    unsafe { (File::from_raw_fd(main), File::from_raw_fd(side)) }
}

/// Makes the child's stdin its controlling terminal.
fn control(command: &mut Command) {
    control_through(command, 0);
}

fn control_through(command: &mut Command, descriptor: libc::c_int) {
    // SAFETY: only async-signal-safe calls between fork and exec.
    unsafe {
        command.pre_exec(move || {
            if libc::setsid() < 0 || libc::ioctl(descriptor, libc::TIOCSCTTY as _, 0) < 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
}

impl Terminal {
    /// Until this runs nothing drains the screen, and a long display blocks.
    fn read_screen(&mut self) {
        let (mut screen, store) = (self.keys.try_clone().unwrap(), self.seen.clone());
        thread::spawn(move || {
            let mut chunk = [0; 4096];
            while let Ok(length @ 1..) = screen.read(&mut chunk) {
                store.lock().unwrap().extend_from_slice(&chunk[..length]);
            }
        });
    }
    fn screen(&self) -> String {
        String::from_utf8_lossy(&self.seen.lock().unwrap()).into_owned()
    }
    fn wait_for(&mut self, text: &str) {
        let limit = Instant::now() + Duration::from_secs(20);
        while !self.screen().contains(text) {
            assert!(self.child.try_wait().unwrap().is_none() || self.screen().contains(text),
                "ended without {text:?}:\n{}", self.screen());
            assert!(Instant::now() < limit, "no {text:?}:\n{}", self.screen());
            thread::sleep(Duration::from_millis(10));
        }
    }
    fn typed(&mut self, keys: &str) {
        self.keys.write_all(keys.as_bytes()).unwrap();
    }
    /// The child drops keys until its question is out; a person reads it first.
    fn typed_after_reading(&mut self, keys: &str) {
        thread::sleep(Duration::from_millis(150));
        self.typed(keys);
    }
    fn end(&mut self) -> (bool, String) {
        let limit = Instant::now() + Duration::from_secs(20);
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                thread::sleep(Duration::from_millis(30));
                return (status.success(), self.screen());
            }
            assert!(Instant::now() < limit, "still running:\n{}", self.screen());
            thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().to_path_buf();
        let cwd = home.join("repo");
        fs::create_dir(&cwd).unwrap();
        Self { _dir: dir, home, cwd }
    }
    fn command(&self, args: &[&str], env: &[(&str, &str)]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_lore-rs"));
        command
            .args(args)
            .env_clear()
            .env("HOME", &self.home)
            .env("LORE_ROOT", self.home.join("lore"))
            .env("LORE_MACHINE_HOST", "owned-host")
            .env("LORE_SKILLS_DIR", self.home.join("skills"))
            .env("LORE_PROJECTS_DIR", self.home.join("sessions"))
            .env("LORE_CODEX_SESSIONS_DIR", self.home.join("codex-sessions"))
            .envs(env.iter().copied())
            .current_dir(&self.cwd);
        command
    }
    /// No terminal at all: success, stdout, stderr.
    fn piped(&self, args: &[&str], env: &[(&str, &str)], input: &str) -> (bool, String, String) {
        let mut child = self
            .command(args, env)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        // A refused command may be gone before its input is written.
        let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
        let out = child.wait_with_output().unwrap();
        (
            out.status.success(),
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    }
    /// The child on a terminal of its own, as a plugin's handoff leaves it.
    fn terminal(&self, args: &[&str], env: &[(&str, &str)]) -> Terminal {
        let (main, side) = pty();
        let mut command = self.command(args, env);
        command
            .stdin(Stdio::from(side.try_clone().unwrap()))
            .stdout(Stdio::from(side.try_clone().unwrap()))
            .stderr(Stdio::from(side));
        control(&mut command);
        let child = command.spawn().unwrap();
        let mut terminal = Terminal { child, keys: main, seen: Arc::default() };
        terminal.read_screen();
        terminal
    }
    /// Stages a user memory proposal as a model would, and answers its id.
    fn propose(&self, text: &str) -> String {
        let (ok, out, err) = self.piped(&["memory", "add", "--scope", "user", text], &[PLUGIN], "");
        assert!(ok, "{out}{err}");
        let value: Value = serde_json::from_str(&out).unwrap();
        value["pid"].as_str().unwrap().to_owned()
    }
    /// The user memory file, empty where nothing was written.
    fn memory(&self) -> String {
        fs::read_to_string(self.home.join("lore/USER.md")).unwrap_or_default()
    }
    fn pending(&self) -> usize {
        let (ok, out, err) = self.piped(&["pending", "list"], &[], "");
        assert!(ok, "{out}{err}");
        serde_json::from_str::<Value>(&out).unwrap().as_array().unwrap().len()
    }
    fn believe(&self, claim: &str) -> String {
        let (ok, out, err) =
            self.piped(&["belief", "add", "--subject", "project", claim], &[AGENT_SHELL], "");
        assert!(ok, "{out}{err}");
        serde_json::from_str::<Value>(&out).unwrap()["id"].to_string()
    }
    fn belief(&self, id: &str) -> Value {
        let (ok, out, err) = self.piped(&["belief", "show", id], &[], "");
        assert!(ok, "{out}{err}");
        serde_json::from_str(&out).unwrap()
    }
}

#[test]
fn a_handed_terminal_approves_at_the_prompt() {
    let fixture = Fixture::new();
    let pid = fixture.propose("prefers the fixture runner");
    let mut terminal = fixture.terminal(&["approve", &pid], &[PLUGIN]);
    terminal.wait_for(ASKS);
    assert!(terminal.screen().contains("prefers the fixture runner"));
    terminal.typed_after_reading("a\n");
    let (ok, screen) = terminal.end();
    assert!(ok && screen.contains("approved"), "{screen}");
    assert_eq!(fixture.pending(), 0);
    assert_eq!(fixture.memory(), "- prefers the fixture runner\n");
}

#[test]
fn no_other_caller_is_asked() {
    let fixture = Fixture::new();
    let pid = fixture.propose("must stay staged");
    // An agent's shell, a marker forged beside an agent's own, a hook, and
    // markers that only look like a plugin child's.
    let refused: [&[(&str, &str)]; 11] = [
        &[AGENT_SHELL],
        &[PLUGIN, ("CODEX_SESSION_ID", "s")],
        &[PLUGIN, ("PI_SESSION_ID", "s")],
        &[("AI_AGENT", "claude-code__harness")],
        &[("AI_AGENT", "claude-code_2 1_harness")],
        &[("AI_AGENT", "claude-codex_1_harness")],
        &[("AI_AGENT", "claude-code_harness")],
        &[PLUGIN, ("CLAUDECODE", "1")],
        &[PLUGIN, ("CLAUDE_PROJECT_DIR", "/work")],
        &[PLUGIN, ("CODEX_THREAD_ID", "t")],
        &[("AI_AGENT", "other-tool_harness")],
    ];
    for env in refused {
        let (ok, screen) = fixture.terminal(&["approve", &pid], env).end();
        assert!(!ok && screen.contains("untrusted_write"), "{env:?}:\n{screen}");
        assert!(!screen.contains(ASKS), "{env:?}");
    }
    let (ok, _, err) = fixture.piped(&["approve", &pid], &[PLUGIN], "a\n");
    assert!(!ok && err.contains("untrusted_write"), "{err}");
    assert_eq!(fixture.pending(), 1);
}

#[test]
fn a_terminal_that_is_not_the_process_s_own_does_not_count() {
    let fixture = Fixture::new();
    let pid = fixture.propose("must stay staged");
    // A pty the caller opened; one end piped; two different terminals.
    let cases = ["opened", "stdin piped", "stderr piped", "two terminals", "stdin elsewhere"];
    for case in cases {
        let (mut main, side) = pty();
        let (mut other_main, other) = pty();
        let mut command = fixture.command(&["approve", &pid], &[PLUGIN]);
        command
            .stdin(Stdio::from(side.try_clone().unwrap()))
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        if case == "stdin piped" {
            command.stdin(Stdio::piped()).stderr(Stdio::from(side.try_clone().unwrap()));
        } else if case == "two terminals" {
            command.stderr(Stdio::from(other.try_clone().unwrap()));
        } else if case == "opened" {
            command.stderr(Stdio::from(side.try_clone().unwrap()));
        } else if case == "stdin elsewhere" {
            // Answers come from a terminal that is not the one asked on.
            command.stdin(Stdio::from(other.try_clone().unwrap())).stderr(Stdio::from(side.try_clone().unwrap()));
        }
        if case == "stdin piped" || case == "stdin elsewhere" {
            control_through(&mut command, 2);
        } else if case != "opened" {
            control(&mut command);
        }
        let mut child = command.spawn().unwrap();
        drop(side);
        main.write_all(b"a\n").unwrap();
        if case == "stdin elsewhere" {
            // Late enough to outlive the flush, had it been asked.
            thread::sleep(Duration::from_millis(700));
            let _ = other_main.write_all(b"a\n");
        }
        let limit = Instant::now() + Duration::from_secs(20);
        while child.try_wait().unwrap().is_none() {
            assert!(Instant::now() < limit, "{case}: still running");
            thread::sleep(Duration::from_millis(10));
        }
        assert!(!child.wait().unwrap().success(), "{case}");
        assert_eq!(fixture.pending(), 1, "{case}");
    }
}

#[test]
fn the_handed_terminal_counts_for_the_prompt_alone() {
    let fixture = Fixture::new();
    let pid = fixture.propose("must stay staged");
    let id = fixture.believe("a claim that must stay");
    let (ok, out, err) = fixture.piped(&["pending", "show", &pid], &[], "");
    assert!(ok, "{err}");
    let shown: Value = serde_json::from_str(&out).unwrap();
    let expected = serde_json::json!({"sha256":shown["sha256"],"inode":shown["inode"]}).to_string();
    for args in [
        vec!["approve", pid.as_str(), "--expected", expected.as_str()],
        vec!["outcome", id.as_str(), "--event", "confirmed", "--source", "user"],
    ] {
        let (ok, screen) = fixture.terminal(&args, &[PLUGIN]).end();
        assert!(!ok && screen.contains("untrusted_write"), "{args:?}:\n{screen}");
    }
    assert_eq!(fixture.pending(), 1);
    // A retraction from this caller is still only staged for review.
    let retract = ["belief", "retract", id.as_str(), "--reason", "no"];
    let (ok, screen) = fixture.terminal(&retract, &[PLUGIN]).end();
    assert!(ok && screen.contains("staged"), "{screen}");
    assert_eq!(fixture.pending(), 2);
    assert_eq!(fixture.belief(&id)["status"], "active");
}

#[test]
fn keys_typed_before_the_question_do_not_answer_it() {
    let fixture = Fixture::new();
    let pid = fixture.propose("not decided by typeahead");
    let mut terminal = fixture.terminal(&["approve", &pid], &[PLUGIN]);
    terminal.typed("a\n");
    terminal.wait_for(ASKS);
    terminal.typed_after_reading("c\n");
    let (ok, screen) = terminal.end();
    assert!(ok && screen.contains("cancelled"), "{screen}");
    assert_eq!(fixture.pending(), 1);
}

#[test]
fn keys_typed_while_the_proposal_scrolls_past_do_not_answer_it() {
    let fixture = Fixture::new();
    let pending = fixture.home.join("lore/pending");
    fs::create_dir_all(&pending).unwrap();
    // Far longer than a pty buffers, so the display blocks until it is read.
    let item = serde_json::json!({"kind":"memory","scope":"user","text":"long ".repeat(20000),
        "writer":"model","source_engine":"claude"});
    fs::write(pending.join("long-proposal.json"), item.to_string()).unwrap();
    let (main, side) = pty();
    let mut command = fixture.command(&["approve", "long-proposal"], &[PLUGIN]);
    command
        .stdin(Stdio::from(side.try_clone().unwrap()))
        .stdout(Stdio::from(side.try_clone().unwrap()))
        .stderr(Stdio::from(side));
    control(&mut command);
    let child = command.spawn().unwrap();
    let mut terminal = Terminal { child, keys: main, seen: Arc::default() };
    thread::sleep(Duration::from_millis(700));
    terminal.typed("a\n");
    terminal.read_screen();
    terminal.wait_for(ASKS);
    terminal.typed_after_reading("c\n");
    let (ok, screen) = terminal.end();
    assert!(ok && screen.contains("cancelled"), "{screen}");
    assert_eq!(fixture.pending(), 1);
}

#[test]
fn a_failure_stays_on_screen_until_it_is_read() {
    let fixture = Fixture::new();
    let pid = fixture.propose("a fact longer than the cap of this fixture");
    let mut terminal = fixture.terminal(&["approve", &pid], &[PLUGIN, ("LORE_USER_CAP", "10")]);
    terminal.wait_for(ASKS);
    // Extra lines pasted with the answer must not dismiss the failure.
    terminal.typed_after_reading("a\n\n\n");
    terminal.wait_for("over_cap, that memory is full");
    terminal.wait_for("Press Enter");
    thread::sleep(Duration::from_millis(500));
    assert!(terminal.child.try_wait().unwrap().is_none());
    terminal.typed("\n");
    let (ok, _) = terminal.end();
    assert!(!ok);
    assert_eq!(fixture.pending(), 1);
}

#[test]
fn hidden_characters_are_spelled_out_at_the_prompt() {
    let fixture = Fixture::new();
    let pid = fixture.propose("reads \u{202e}backwards and hides \u{200b}this");
    let mut terminal = fixture.terminal(&["reject", &pid], &[PLUGIN]);
    terminal.wait_for(ASKS);
    let screen = terminal.screen();
    assert!(screen.contains("\\u{202e}") && screen.contains("\\u{200b}"), "{screen}");
    assert!(!screen.contains('\u{202e}') && !screen.contains('\u{200b}'));
    terminal.typed_after_reading("r\n");
    assert!(terminal.end().0);
    assert_eq!(fixture.pending(), 0);
    assert_eq!(fixture.memory(), "");
}

#[test]
fn a_skill_is_installed_through_a_link_to_the_users_own_folder() {
    let fixture = Fixture::new();
    let (pending, own) = (fixture.home.join("lore/pending"), fixture.home.join("dotfiles/skills"));
    fs::create_dir_all(&pending).unwrap();
    fs::create_dir_all(&own).unwrap();
    std::os::unix::fs::symlink(&own, fixture.home.join("skills")).unwrap();
    let item = serde_json::json!({"kind":"skill","action":"add","name":"reset-fixture",
        "description":"Reset the fixture","body":"1. stop\n2. clear\n3. start","writer":"model"});
    fs::write(pending.join("skill-proposal.json"), item.to_string()).unwrap();
    let mut terminal = fixture.terminal(&["approve", "skill-proposal"], &[PLUGIN]);
    terminal.wait_for(ASKS);
    terminal.typed_after_reading("a\n");
    let (ok, screen) = terminal.end();
    assert!(ok && screen.contains("approved"), "{screen}");
    assert!(own.join("reset-fixture/SKILL.md").is_file());
    let (_, out, err) = fixture.piped(&["skills", "list"], &[], "");
    let skills: Value = serde_json::from_str(&out).unwrap_or_else(|_| panic!("{err}"));
    assert_eq!(skills["learned"]["reset-fixture"], "Reset the fixture (lore-learned)");
}

#[test]
fn the_foot_of_the_prompt_names_what_a_file_map_proposal_would_do() {
    let fixture = Fixture::new();
    let pending = fixture.home.join("lore/pending");
    fs::create_dir_all(&pending).unwrap();
    let item = serde_json::json!({"kind":"filemap","action":"add","path":"src/gate.rs",
        "purpose":"who may approve","writer":"model","source_engine":"claude",
        "project":lore_core::config::project_slug(&fixture.cwd)});
    fs::write(pending.join("map-proposal.json"), item.to_string()).unwrap();
    let mut terminal = fixture.terminal(&["approve", "map-proposal"], &[PLUGIN]);
    terminal.wait_for(ASKS);
    let screen = terminal.screen();
    let foot = &screen[screen.rfind("proposal map-proposal").unwrap()..];
    assert!(foot.contains("src/gate.rs") && foot.contains("who may approve"), "{foot}");
    terminal.typed_after_reading("c\n");
    assert!(terminal.end().0);
}

#[test]
fn the_foot_of_the_prompt_names_the_belief_a_retraction_would_end() {
    let fixture = Fixture::new();
    let id = fixture.believe("a claim someone wants gone");
    let (ok, out, err) =
        fixture.piped(&["belief", "retract", &id, "--reason", "stale"], &[PLUGIN], "");
    assert!(ok, "{out}{err}");
    let pid = serde_json::from_str::<Value>(&out).unwrap()["pid"].as_str().unwrap().to_owned();
    let mut terminal = fixture.terminal(&["approve", &pid], &[PLUGIN]);
    terminal.wait_for(ASKS);
    let screen = terminal.screen();
    let foot = &screen[screen.rfind(&format!("proposal {pid}")).unwrap()..];
    assert!(foot.contains(&format!("id:\r\n  {id}\r\n")), "{foot}");
    terminal.typed_after_reading("c\n");
    assert!(terminal.end().0);
}

#[test]
fn a_process_behind_on_its_own_terminal_does_not_count() {
    let fixture = Fixture::new();
    let pid = fixture.propose("must stay staged");
    // The shell's job control puts the child in a group that is not in front.
    let (main, side) = pty();
    let lore = fixture.command(&["approve", &pid], &[PLUGIN]);
    let mut command = Command::new("bash");
    command
        .args(["--norc", "-c", "set -m; \"$0\" \"$@\" & wait $!"])
        .arg(lore.get_program())
        .args(lore.get_args())
        .env_clear()
        .envs(lore.get_envs().filter_map(|(key, value)| Some((key, value?))))
        .current_dir(&fixture.cwd)
        .stdin(Stdio::from(side.try_clone().unwrap()))
        .stdout(Stdio::from(side.try_clone().unwrap()))
        .stderr(Stdio::from(side));
    control(&mut command);
    let child = command.spawn().unwrap();
    let mut terminal = Terminal { child, keys: main, seen: Arc::default() };
    terminal.read_screen();
    let (ok, screen) = terminal.end();
    assert!(!ok && screen.contains("untrusted_write"), "{screen}");
    assert_eq!(fixture.pending(), 1);
}

#[test]
fn belief_decide_accepts_rejects_and_cancels() {
    let fixture = Fixture::new();
    let id = fixture.believe("the build cache lives on the SSD");
    let decide = ["belief", "decide", id.as_str()];

    let before = fixture.belief(&id);
    let mut terminal = fixture.terminal(&decide, &[PLUGIN]);
    terminal.wait_for(ASKS);
    assert!(terminal.screen().contains("the build cache lives on the SSD"));
    terminal.typed_after_reading("c\n");
    assert!(terminal.end().0);
    assert_eq!(fixture.belief(&id), before);

    let mut terminal = fixture.terminal(&decide, &[PLUGIN]);
    terminal.wait_for(ASKS);
    terminal.typed_after_reading("a\n");
    assert!(terminal.end().0);
    assert_eq!(fixture.belief(&id)["outcomes"]["confirmed"], 1);

    let mut terminal = fixture.terminal(&decide, &[PLUGIN]);
    terminal.wait_for(ASKS);
    terminal.typed_after_reading("r\n");
    assert!(terminal.end().0);
    assert_eq!(fixture.belief(&id)["status"], "retracted");
}

#[test]
fn only_a_person_chooses_programs_the_gate_and_who_is_trusted() {
    let fixture = Fixture::new();
    let settings = fixture.home.join(".claude/settings.json");
    let codex = ("CODEX_THREAD_ID", "owned-codex-session");
    for name in [
        "LORE_CLAUDE_BIN",
        "LORE_CODEX_BIN",
        "LORE_ANTIGRAVITY_BIN",
        "LORE_OMP_BIN",
        "LORE_RS",
        "LORE_NATIVE_CACHE",
        "LORE_WRITE_GATE",
        "LORE_SYNC_URL",
        "LORE_SYNC_PEER",
        "LORE_SYNC_PEER_SECRET",
        "LORE_SYNC_PEER_AUTH",
        "LORE_SYNC_PEER_ALLOW",
        "LORE_SYNC_HMAC_KEY",
        "LORE_SYNC_TOKEN",
        "LORE_SYNC_AUTH",
        "LORE_TEAM_URL",
        "LORE_TEAM_ACCOUNT",
        "LORE_TEAM_TOKEN",
    ] {
        for (args, env) in [
            (vec!["config", "set", name, "off"], AGENT_SHELL),
            (vec!["config", "set", "--var", name, "--value", "off"], AGENT_SHELL),
            (vec!["config", "set", name, ""], AGENT_SHELL),
            (vec!["config", "unset", name], AGENT_SHELL),
            (vec!["config", "set", name, "off"], codex),
            (vec!["config", "set", name, "off"], ("LORE_WRITE_GATE", "off")),
        ] {
            let (ok, out, err) = fixture.piped(&args, &[env], "");
            assert!(!ok && err.contains("untrusted_write"), "{args:?}: {out}{err}");
            assert!(err.contains(name) && err.contains("terminal"), "{err}");
        }
    }
    let (ok, _, err) = fixture.piped(&["sync", "login", "owned-token"], &[AGENT_SHELL], "");
    assert!(!ok && err.contains("LORE_SYNC_TOKEN") && !err.contains("owned-token"), "{err}");
    assert!(!settings.exists());
    // Ordinary settings, and looking at the others, stay with the agent.
    for args in [
        ["config", "set", "LORE_REFRESH_SECS", "1800"].as_slice(),
        &["config", "unset", "LORE_REFRESH_SECS"],
        &["sync", "classes", "-sessions"],
        &["config", "show"],
    ] {
        let (ok, out, err) = fixture.piped(args, &[AGENT_SHELL], "");
        assert!(ok, "{out}{err}");
    }
    let saved = || -> Value { serde_json::from_slice(&fs::read(&settings).unwrap()).unwrap() };
    for (args, name, value) in [
        (["config", "set", "LORE_CLAUDE_BIN", "/opt/claude"].as_slice(), "LORE_CLAUDE_BIN", json!("/opt/claude")),
        (&["sync", "login", "owned-token"], "LORE_SYNC_TOKEN", json!("owned-token")),
        (&["config", "unset", "LORE_SYNC_TOKEN"], "LORE_SYNC_TOKEN", Value::Null),
    ] {
        let (ok, screen) = fixture.terminal(args, &[]).end();
        assert!(ok, "{screen}");
        assert_eq!(saved()["env"][name], value);
    }
}
#[test]
fn belief_decide_refuses_an_agent_and_a_claim_that_moved() {
    let fixture = Fixture::new();
    let id = fixture.believe("the claim as it was read");
    let decide = ["belief", "decide", id.as_str()];
    let (ok, screen) = fixture.terminal(&decide, &[AGENT_SHELL]).end();
    assert!(!ok && screen.contains("untrusted_write"), "{screen}");

    let mut terminal = fixture.terminal(&decide, &[PLUGIN]);
    terminal.wait_for(ASKS);
    let db = rusqlite::Connection::open(fixture.home.join("lore/state.db")).unwrap();
    db.execute("UPDATE beliefs SET claim='rewritten meanwhile' WHERE id=?", [&id])
        .unwrap();
    terminal.typed_after_reading("a\n");
    terminal.wait_for("Press Enter");
    assert!(terminal.screen().contains("review_changed"));
    terminal.typed_after_reading("\n");
    assert!(!terminal.end().0);
    assert_eq!(fixture.belief(&id)["outcomes"]["confirmed"], 0);
}

/// Claude Code matches everything before the first `*` as written, and the `*`
/// takes any text. So the words of a rule must settle what LORE does.
#[test]
fn a_permission_rule_settles_what_the_command_does() {
    let rules: Value = serde_json::from_str(include_str!("../src/permissions.json")).unwrap();
    let fixture = Fixture::new();
    let pid = fixture.propose("must stay staged");
    let expected = json!({"sha256":"0".repeat(64),"inode":1}).to_string();
    let overrides = json!({"op":"resolve_reviewed_v1","decision":"approve","action":"remove",
        "pid":pid,"var":"LORE_REFRESH_SECS","value":"60"})
    .to_string();
    for rule in rules["allow"].as_array().unwrap() {
        let command = rule.as_str().unwrap().strip_prefix("Bash(lore ").unwrap();
        let command = command.strip_suffix(')').unwrap();
        let words: Vec<_> = command.strip_suffix(" *").unwrap_or(command).split(' ').collect();
        assert!(words.iter().all(|word| word.bytes().all(|b| b.is_ascii_lowercase())), "{rule}");
        assert!(
            !["approve", "reject", "decide", "config", "sync", "reset", "teardown", "setup",
                "project", "request", "hook", "mcp", "review", "backfill", "dream", "index"]
            .contains(words.last().unwrap()) || words == ["memory", "review"] || words == ["belief", "review"],
            "{rule}"
        );
        for more in [
            ["config", "set", "LORE_REFRESH_SECS", "60"].as_slice(),
            &["x/bin/lore", "config", "set", "LORE_REFRESH_SECS", "60"],
            &["approve", &pid, "--expected", &expected],
            &["--json", &overrides],
            &["--decision", "approve", "--pid", &pid],
        ] {
            let args: Vec<_> = words.iter().chain(more).copied().collect();
            fixture.piped(&args, &[AGENT_SHELL], "");
        }
        assert!(!fixture.home.join(".claude/settings.json").exists(), "{rule}");
        let staged = fs::read_dir(fixture.home.join("lore/pending")).unwrap();
        let staged: Vec<_> = staged.map(|entry| entry.unwrap().file_name()).collect();
        assert!(staged.contains(&format!("{pid}.json").into()), "{rule}");
    }
    // A global option in front is not a subcommand.
    let (ok, _, _) = fixture.piped(&["--cwd", "/", "memory", "show"], &[AGENT_SHELL], "");
    assert!(!ok);
}

const SECRET: &str = "ghp_abcdefghijklmnopqrstuvwxyz0123456789";

#[test]
fn a_staged_proposal_holds_no_secret_and_can_be_answered() {
    let fixture = Fixture::new();
    let id = fixture.believe("a claim someone wants gone");
    let note = format!("uses {SECRET} to deploy");
    let stage = |args: &[&str]| {
        let (ok, out, err) = fixture.piped(args, &[PLUGIN], "");
        assert!(ok, "{args:?}: {out}{err}");
        let pid = serde_json::from_str::<Value>(&out).unwrap()["pid"].as_str().unwrap().to_owned();
        let raw = fs::read_to_string(fixture.home.join(format!("lore/pending/{pid}.json"))).unwrap();
        assert!(!raw.contains(SECRET) && raw.contains("[REDACTED"), "{raw}");
        pid
    };
    let staged = [
        stage(&["filemap", "add", "deploy.sh", &note]),
        stage(&["filemap", "add", &format!("{SECRET}.txt"), "a file"]),
        stage(&["belief", "add", "--subject", "project", &note]),
        stage(&["belief", "retract", &id, "--reason", &note]),
        stage(&["memory", "replace", "--scope", "user", "--match", SECRET, "a new fact"]),
    ];
    for (pid, answer) in staged.iter().zip(["a\n", "r\n", "a\n", "a\n", "r\n"]) {
        let mut terminal = fixture.terminal(&["approve", pid], &[]);
        terminal.wait_for(ASKS);
        terminal.typed(answer);
        let (ok, screen) = terminal.end();
        assert!(ok, "{screen}");
    }
    assert_eq!(fixture.pending(), 0);
}

#[test]
fn a_proposal_that_already_holds_a_secret_can_only_be_rejected() {
    let fixture = Fixture::new();
    let pid = fixture.propose("a placeholder");
    // As an earlier version wrote it.
    let path = fixture.home.join(format!("lore/pending/{pid}.json"));
    let raw = fs::read_to_string(&path).unwrap().replace("a placeholder", &format!("token {SECRET}"));
    fs::write(&path, raw).unwrap();
    let (ok, out, err) = fixture.piped(&["pending", "show", &pid], &[], "");
    assert!(ok && !out.contains(SECRET), "{out}{err}");
    let shown: Value = serde_json::from_str(&out).unwrap();
    assert_eq!((&shown["complete"], &shown["withheld"]), (&json!(false), &json!(true)));

    let mut terminal = fixture.terminal(&["approve", &pid], &[]);
    terminal.wait_for(ASKS);
    assert!(terminal.screen().contains("can only be rejected"), "{}", terminal.screen());
    terminal.typed("a\n");
    let (ok, screen) = terminal.end();
    assert!(!ok && !screen.contains(SECRET), "{screen}");
    // Nor with the exact proof of a review.
    let expected = json!({"sha256":shown["sha256"],"inode":shown["inode"]}).to_string();
    let args = ["approve", pid.as_str(), "--expected", expected.as_str()];
    let (_, screen) = fixture.terminal(&args, &[]).end();
    assert!(screen.contains("untrusted_write"), "{screen}");
    assert_eq!((fixture.pending(), fixture.memory()), (1, String::new()));

    let mut terminal = fixture.terminal(&["reject", &pid], &[]);
    terminal.wait_for(ASKS);
    terminal.typed("r\n");
    let (ok, screen) = terminal.end();
    assert!(ok && screen.contains("rejected"), "{screen}");
    assert_eq!(fixture.pending(), 0);
    for entry in fs::read_dir(fixture.home.join("lore/pending/archive")).unwrap() {
        assert!(!fs::read_to_string(entry.unwrap().path()).unwrap().contains(SECRET));
    }
}
