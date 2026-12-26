//! Reviews a hook hands to a detached job, on Linux and macOS: the hook
//! returns at once, and the review keeps its result although the session goes
//! on writing its transcript.
#![cfg(any(target_os = "linux", target_os = "macos"))]
use lore_core::{config, store};
use serde_json::{json, Value};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

/// Holds its answer until the test releases it.
const CLAUDE: &str = r#"#!/bin/sh
echo call >> "$OWNED_FIXTURE/calls"
cat > "$OWNED_FIXTURE/prompt.part"
mv "$OWNED_FIXTURE/prompt.part" "$OWNED_FIXTURE/prompt"
i=0
while [ ! -e "$OWNED_FIXTURE/release" ]; do
  i=$((i + 1)); [ $i -lt 200 ] || exit 7
  sleep 0.05
done
echo '{"memory":[{"scope":"user","text":"Background reviews keep their result"}]}'
"#;

struct Fixture {
    _temp: tempfile::TempDir,
    home: PathBuf,
    cwd: PathBuf,
    transcript: PathBuf,
}
impl Fixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        // macOS puts temporary folders behind a symlink, which LORE refuses.
        let home = fs::canonicalize(temp.path()).unwrap();
        let cwd = home.join("repo");
        let project = home.join("projects").join(config::project_slug(&cwd));
        fs::create_dir_all(&cwd).unwrap();
        fs::create_dir_all(&project).unwrap();
        let transcript = project.join("owned-session.jsonl");
        let rows = (0..3).map(|i| row(&cwd, &format!("prompt {i}"))).collect::<String>();
        fs::write(&transcript, rows).unwrap();
        fs::write(home.join("claude"), CLAUDE).unwrap();
        fs::set_permissions(home.join("claude"), fs::Permissions::from_mode(0o700)).unwrap();
        Self { _temp: temp, home, cwd, transcript }
    }
    fn hook(&self, event: &str) -> Output {
        self.hook_in(event, &self.cwd, &self.transcript, &[])
    }
    /// A hook of a session that is in `cwd` now.
    fn hook_in(&self, event: &str, cwd: &Path, transcript: &Path, env: &[(&str, &str)]) -> Output {
        let input = json!({"cwd":cwd,"session_id":"owned-session","transcript_path":transcript});
        let args = ["hook", "--engine", "claude", "--event", event];
        self.lore(&args, cwd, env, &format!("{input}\n"))
    }
    fn lore(&self, args: &[&str], cwd: &Path, env: &[(&str, &str)], input: &str) -> Output {
        let mut child = Command::new(env!("CARGO_BIN_EXE_lore-rs"))
            .args(args)
            .env_clear()
            .env("HOME", &self.home)
            .env("PATH", "/usr/bin:/bin")
            .env("LORE_ROOT", self.home.join("lore"))
            .env("LORE_PROJECTS_DIR", self.home.join("projects"))
            .env("LORE_CODEX_SESSIONS_DIR", self.home.join("codex"))
            .env("LORE_SKILLS_DIR", self.home.join("skills"))
            .env("LORE_DISABLE_SYNC", "1")
            .env("LORE_CLAUDE_BIN", self.home.join("claude"))
            .env("OWNED_FIXTURE", &self.home)
            .envs(env.iter().copied())
            .current_dir(cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
        child.wait_with_output().unwrap()
    }
    fn pending(&self) -> usize {
        fs::read_dir(self.home.join("lore/pending")).map_or(0, |dir| {
            dir.filter(|entry| entry.as_ref().unwrap().path().extension().is_some_and(|e| e == "json"))
                .count()
        })
    }
    /// The watermark a finished review leaves behind.
    fn stamp(&self) -> PathBuf {
        self.home
            .join("lore/.derived")
            .join(config::project_slug(&self.cwd))
            .join("owned-session.json")
    }
}
fn row(cwd: &Path, text: &str) -> String {
    format!("{}\n", json!({"type":"user","cwd":cwd,"message":{"content":text}}))
}
fn wait_for(path: &Path) {
    let deadline = Instant::now() + Duration::from_secs(15);
    while !path.exists() {
        assert!(Instant::now() < deadline, "timed out waiting for {path:?}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn hooks_return_at_once_and_keep_the_review_of_a_growing_transcript() {
    for event in ["pre-compact", "session-end"] {
        let fixture = Fixture::new();
        let reviewed = fs::metadata(&fixture.transcript).unwrap().len();
        let output = fixture.hook(event);
        assert!(output.status.success(), "{event}: {output:?}");
        assert!(output.stdout.is_empty() && output.stderr.is_empty(), "{event}: {output:?}");
        wait_for(&fixture.home.join("prompt"));
        assert_eq!(fixture.pending(), 0, "{event}");
        let mut transcript = fs::OpenOptions::new().append(true).open(&fixture.transcript).unwrap();
        transcript.write_all(row(&fixture.cwd, "written during the review").as_bytes()).unwrap();
        fs::write(fixture.home.join("release"), "").unwrap();
        wait_for(&fixture.stamp());
        assert_eq!(fixture.pending(), 1, "{event}");
        // The added message is left for the next review.
        let mark: Value = serde_json::from_slice(&fs::read(fixture.stamp()).unwrap()).unwrap();
        assert_eq!((mark["size"].as_u64(), mark["count"].as_u64()), (Some(reviewed), Some(3)));
        fs::remove_file(fixture.home.join("prompt")).unwrap();
        assert!(fixture.hook(event).status.success());
        wait_for(&fixture.home.join("prompt"));
        let prompt = fs::read_to_string(fixture.home.join("prompt")).unwrap();
        assert!(prompt.contains("U: written during the review") && !prompt.contains("U: prompt 2"));
    }
}

#[test]
fn a_session_that_ends_during_its_review_gets_the_rest_reviewed_after_it() {
    let fixture = Fixture::new();
    assert!(fixture.hook("pre-compact").status.success());
    wait_for(&fixture.home.join("prompt"));
    let mut transcript = fs::OpenOptions::new().append(true).open(&fixture.transcript).unwrap();
    transcript.write_all(row(&fixture.cwd, "written before the end").as_bytes()).unwrap();
    assert!(fixture.hook("session-end").status.success());
    // The second job waits for the first instead of paying for the same part.
    std::thread::sleep(Duration::from_secs(1));
    let calls = || fs::read_to_string(fixture.home.join("calls")).unwrap().lines().count();
    assert_eq!(calls(), 1);
    fs::write(fixture.home.join("release"), "").unwrap();
    let whole = fs::metadata(&fixture.transcript).unwrap().len();
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let mark = fs::read(fixture.stamp()).ok().and_then(|raw| serde_json::from_slice::<Value>(&raw).ok());
        if mark.is_some_and(|mark| mark["size"] == whole && mark["count"] == 4) {
            break;
        }
        assert!(Instant::now() < deadline, "the end of the session was never reviewed");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(calls(), 2);
    let prompt = fs::read_to_string(fixture.home.join("prompt")).unwrap();
    assert!(prompt.contains("U: written before the end") && !prompt.contains("U: prompt 2"));
}

#[test]
fn a_review_of_a_rewritten_transcript_is_discarded() {
    let fixture = Fixture::new();
    assert!(fixture.hook("pre-compact").status.success());
    wait_for(&fixture.home.join("prompt"));
    // Longer than before, but no longer the text that was reviewed.
    let rows = (0..5).map(|i| row(&fixture.cwd, &format!("other {i}"))).collect::<String>();
    fs::write(&fixture.transcript, rows).unwrap();
    fs::write(fixture.home.join("release"), "").unwrap();
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(fixture.pending(), 0);
    assert!(!fixture.stamp().exists());
}

/// The transcript of a session started in `start`, as Claude Code files it.
fn started(fixture: &Fixture, start: &Path) -> PathBuf {
    let folder: String = start
        .to_str()
        .unwrap()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let transcript = fixture.home.join("projects").join(folder).join("owned-session.jsonl");
    fs::create_dir_all(transcript.parent().unwrap()).unwrap();
    fs::write(&transcript, (0..3).map(|i| row(start, &format!("prompt {i}"))).collect::<String>()).unwrap();
    transcript
}

/// Claude Code sends the folder a session is in now. Its transcript stays with
/// the folder the session was started in.
#[test]
fn a_session_that_changed_its_folder_is_reviewed_in_the_project_it_started_in() {
    // Below the git root, a folder without git, and one with a repository in it.
    for (start, now, git, project) in [
        ("top/viz", "top/viz/src", "top", "top"),
        ("top/viz", "top", "top", "top"),
        ("plain", "plain/sub", "none", "plain"),
        ("plain", "plain/clone", "plain/clone", "plain"),
    ] {
        for event in ["pre-compact", "session-end", "prompt"] {
            let fixture = Fixture::new();
            let [start, now, git, project] = [start, now, git, project].map(|path| fixture.home.join(path));
            fs::create_dir_all(git.join(".git")).unwrap();
            fs::write(git.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
            fs::create_dir_all(&start).unwrap();
            fs::create_dir_all(&now).unwrap();
            fs::write(fixture.home.join("release"), "").unwrap();
            let transcript = started(&fixture, &start);
            let hook = || fixture.hook_in(event, &now, &transcript, &[("LORE_REVIEW_SECS", "1")]);
            if event == "prompt" {
                // The first prompt only starts the clock.
                assert!(hook().status.success());
                std::thread::sleep(Duration::from_millis(1100));
            }
            let output = hook();
            assert!(output.status.success(), "{event} {now:?}: {output:?}");
            let stamp = fixture.home.join("lore/.derived").join(config::project_slug(&project));
            wait_for(&stamp.join("owned-session.json"));
            assert_eq!(fixture.pending(), 1, "{event} {now:?}");
        }
    }
}

#[test]
fn a_transcript_filed_under_a_folder_its_session_never_had_is_refused() {
    let fixture = Fixture::new();
    let transcript = started(&fixture, &fixture.home.join("elsewhere"));
    fs::write(&transcript, row(&fixture.cwd, "from another folder").repeat(3)).unwrap();
    let output = fixture.hook_in("session-end", &fixture.cwd, &transcript, &[]);
    assert!(!output.status.success());
    assert_eq!(output.stderr, b"lore-rs: unsafe_path\n");
}

/// Operations the hub takes in one push.
const PIECE: usize = 250;
/// A hub on this machine that keeps the numbers of the operations it accepted.
#[derive(Default)]
struct Hub {
    requests: Vec<String>,
    batches: Vec<Vec<i64>>,
    /// Pushes to answer; it hangs up on the next one.
    accepts: usize,
    /// Answers every push with this refusal instead.
    refuses: Option<(u16, &'static str)>,
    /// Keeps the client waiting for the answer to a push.
    holds: bool,
}
fn hub(accepts: usize) -> (String, Arc<Mutex<Hub>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let shared = Arc::new(Mutex::new(Hub { accepts, ..Hub::default() }));
    let hub = shared.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let (mut request, mut length) = (String::new(), 0);
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                    break;
                }
                if let Some(value) = line.to_lowercase().strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap();
                }
                request += &line;
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            hub.lock().unwrap().requests.push(request.lines().next().unwrap_or("").to_owned());
            let mut answer = (200, json!({"limits":{"max_ops_per_push":PIECE}}));
            if request.starts_with("POST") {
                while hub.lock().unwrap().holds {
                    std::thread::sleep(Duration::from_millis(10));
                }
                let mut hub = hub.lock().unwrap();
                if let Some((status, code)) = hub.refuses {
                    answer = (status, json!({"error":code}));
                } else if hub.batches.len() >= hub.accepts {
                    continue;
                } else {
                    let ops: Value = serde_json::from_slice(&body).unwrap();
                    let numbers = ops["ops"].as_array().unwrap().iter();
                    let numbers = numbers.map(|op| op["machine_seq"].as_i64().unwrap()).collect::<Vec<_>>();
                    answer.1 = json!({"accepted":numbers.len(),"duplicate":0});
                    hub.batches.push(numbers);
                }
            }
            let (status, body) = (answer.0, answer.1.to_string());
            let _ = write!(stream, "HTTP/1.1 {status} x\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        }
    });
    (url, shared)
}
fn until(what: &str, done: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !done() {
        assert!(Instant::now() < deadline, "timed out: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_review_sends_a_long_backlog_in_pieces_and_the_next_one_goes_on_where_it_broke_off() {
    const BACKLOG: i64 = 11_700;
    let fixture = Fixture::new();
    fs::write(fixture.home.join("release"), "").unwrap();
    let mut cfg = config::Config::for_root(fixture.home.join("lore"));
    cfg.sync.enabled = true;
    let mut conn = store::connect(&cfg).unwrap();
    let machine = store::machine_id(&conn).unwrap();
    let tx = conn.transaction().unwrap();
    for n in 1..=BACKLOG {
        let payload = json!({"text":format!("fact {n}")}).to_string();
        tx.execute(
            "INSERT INTO sync_ops(op_id,machine_id,machine_seq,lamport,class,op,payload,created,applied)
             VALUES(?,?,?,?,'memory','add',?,'2026-12-01T10:00:00Z',1)",
            rusqlite::params![format!("op-{n}"), machine, n, n, payload],
        )
        .unwrap();
    }
    tx.commit().unwrap();
    let (url, hub) = hub(3);
    let env = [("LORE_DISABLE_SYNC", "0"), ("LORE_SYNC_URL", url.as_str()), ("LORE_SYNC_TOKEN", "fixture")];
    let lore = |args: &[&str]| fixture.lore(args, &fixture.cwd, &env, "");
    let status = || serde_json::from_slice::<Value>(&lore(&["sync", "status"]).stdout).unwrap();
    let end = || {
        let started = Instant::now();
        let output = fixture.hook_in("session-end", &fixture.cwd, &fixture.transcript, &env);
        assert!(output.status.success() && output.stderr.is_empty(), "{output:?}");
        assert!(started.elapsed() < Duration::from_secs(2), "the hook waited");
    };
    hub.lock().unwrap().holds = true;
    end();
    until("the first piece", || hub.lock().unwrap().requests.iter().any(|line| line.starts_with("POST")));
    // Nobody waits for the store while the hub takes its time.
    let started = Instant::now();
    assert!(lore(&["memory", "add", "--scope", "user", "written meanwhile"]).status.success());
    assert!(started.elapsed() < Duration::from_secs(2), "the push held the store");
    hub.lock().unwrap().holds = false;
    until("the failed push", || !status()["push_error"].is_null());
    let sent = || hub.lock().unwrap().batches.concat();
    let first = sent();
    assert!(hub.lock().unwrap().batches.iter().all(|batch| batch.len() <= PIECE));
    assert_eq!(first, (1..=first.len() as i64).collect::<Vec<_>>());
    let failed = status();
    assert_eq!(failed["push_error"]["error"], "unreachable");
    assert!(failed["unpushed"].as_u64().unwrap() >= BACKLOG as u64 - first.len() as u64);
    hub.lock().unwrap().accepts = usize::MAX;
    end();
    until("the rest", || status()["unpushed"] == 0);
    until("the end of the push", || status()["push_error"].is_null());
    let all = sent();
    assert!(all.len() as i64 > BACKLOG, "what was written meanwhile goes too");
    assert_eq!(all, (1..=all.len() as i64).collect::<Vec<_>>());
}

#[test]
fn a_review_pushes_only_what_there_is_to_a_hub_that_is_wanted() {
    for (switch, disabled, target, why) in [
        ("0", "0", "LORE_SYNC_URL", "switched off"),
        ("1", "1", "LORE_SYNC_URL", "sync is off"),
        ("1", "0", "LORE_SYNC_PEER", "a peer takes no push"),
    ] {
        let fixture = Fixture::new();
        fs::write(fixture.home.join("release"), "").unwrap();
        let (url, hub) = hub(usize::MAX);
        let env = [
            ("LORE_DISABLE_SYNC", disabled),
            ("LORE_SYNC_PUSH_AFTER_REVIEW", switch),
            (target, url.as_str()),
            ("LORE_SYNC_TOKEN", "fixture"),
        ];
        assert!(fixture.hook_in("session-end", &fixture.cwd, &fixture.transcript, &env).status.success());
        wait_for(&fixture.stamp());
        std::thread::sleep(Duration::from_millis(700));
        assert_eq!(hub.lock().unwrap().requests, Vec::<String>::new(), "{why}");
    }
}

#[test]
fn a_refused_push_shows_in_the_status_until_one_succeeds() {
    let fixture = Fixture::new();
    fs::write(fixture.home.join("release"), "").unwrap();
    let (url, hub) = hub(usize::MAX);
    hub.lock().unwrap().refuses = Some((401, "unauthenticated"));
    let env = [("LORE_DISABLE_SYNC", "0"), ("LORE_SYNC_URL", url.as_str()), ("LORE_SYNC_TOKEN", "fixture")];
    let lore = |args: &[&str]| fixture.lore(args, &fixture.cwd, &env, "");
    let status = || serde_json::from_slice::<Value>(&lore(&["sync", "status"]).stdout).unwrap();
    assert!(status()["push_error"].is_null());
    assert!(fixture.hook_in("session-end", &fixture.cwd, &fixture.transcript, &env).status.success());
    until("the refusal", || status()["push_error"]["error"] == "unauthenticated");
    assert_eq!(fixture.pending(), 1, "the review keeps its result");
    assert!(status()["push_error"]["at"].as_str().unwrap().starts_with("20"));
    hub.lock().unwrap().refuses = None;
    assert!(lore(&["sync", "push"]).status.success());
    let after = status();
    assert_eq!((&after["push_error"], &after["unpushed"]), (&Value::Null, &json!(0)));
}

/// Dotfiles are often kept in a folder of their own and linked from `~/.claude`.
/// The other link leads to a folder that is not the user's.
#[test]
fn a_linked_skills_folder_does_not_end_the_reviews() {
    for target in ["dotfiles", "/usr"] {
        let fixture = Fixture::new();
        fs::write(fixture.home.join("release"), "").unwrap();
        fs::create_dir_all(fixture.home.join("dotfiles/mine")).unwrap();
        let skill = "---\nname: mine\ndescription: \"Reset the fixture (lore-learned)\"\n---\n";
        fs::write(fixture.home.join("dotfiles/mine/SKILL.md"), skill).unwrap();
        std::os::unix::fs::symlink(fixture.home.join(target), fixture.home.join("skills")).unwrap();
        assert!(fixture.hook("session-end").status.success());
        wait_for(&fixture.stamp());
        assert_eq!(fixture.pending(), 1, "{target}");
        let prompt = fs::read_to_string(fixture.home.join("prompt")).unwrap();
        assert_eq!(prompt.contains("- mine (used 0x): Reset the fixture"), target == "dotfiles");
    }
}

#[test]
fn the_last_failure_of_a_background_review_shows_in_doctor() {
    let fixture = Fixture::new();
    fs::write(fixture.home.join("release"), "").unwrap();
    let doctor = || -> Value {
        let output = fixture.lore(&["doctor"], &fixture.cwd, &[], "");
        assert!(output.status.success(), "{output:?}");
        serde_json::from_slice::<Value>(&output.stdout).unwrap()["background_review"].clone()
    };
    // Doctor can fail while another process is still creating the store.
    assert!(fixture.lore(&["search", "fixture"], &fixture.cwd, &[], "").status.success());
    assert_eq!(doctor(), json!({"last_finished":null,"last_error":null}));
    let missing = [("LORE_CLAUDE_BIN", "/no/such/claude")];
    let output = fixture.hook_in("session-end", &fixture.cwd, &fixture.transcript, &missing);
    assert!(output.status.success() && output.stderr.is_empty(), "{output:?}");
    until("the failure", || !doctor()["last_error"].is_null());
    let failed = doctor();
    assert_eq!(failed["last_error"]["error"], "operation_failed");
    assert_eq!(failed["last_error"]["session_id"], "owned-session");
    assert_eq!(failed["last_error"]["stage"], "review");
    assert!(failed["last_finished"].is_null());
    // Later reviews may have worked: both times tell.
    assert!(fixture.hook("session-end").status.success());
    until("the next review", || !doctor()["last_finished"].is_null());
    let after = doctor();
    assert_eq!(after["last_error"], failed["last_error"]);
    assert!(after["last_finished"].as_str() >= after["last_error"]["at"].as_str());
}
