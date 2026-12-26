//! `lore index`, `search`, `ask` and `doctor` next to damaged or odd
//! transcript files, through the binary: a private HOME, store and session
//! folders, and a checkout of its own.
#![cfg(unix)]
use lore_core::config;
use serde_json::{json, Value};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};

struct Fixture {
    _dir: tempfile::TempDir,
    home: PathBuf,
    cwd: PathBuf,
    /// This project's folder of Claude Code transcripts.
    sessions: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().canonicalize().unwrap();
        let cwd = home.join("work");
        fs::create_dir_all(cwd.join(".git")).unwrap();
        fs::write(cwd.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
        let sessions = home.join("projects").join(config::project_slug(&cwd));
        fs::create_dir_all(&sessions).unwrap();
        Self {
            sessions,
            cwd,
            home,
            _dir: dir,
        }
    }
    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_lore-rs"))
            .args(args)
            .current_dir(&self.cwd)
            .env_clear()
            .env("HOME", &self.home)
            .env("LORE_ROOT", self.home.join("lore"))
            .env("LORE_PROJECTS_DIR", self.home.join("projects"))
            .env("LORE_CODEX_SESSIONS_DIR", self.home.join("codex"))
            .env("LORE_OMP_SESSIONS_DIR", self.home.join("omp"))
            .env("LORE_SKILLS_DIR", self.home.join("skills"))
            .env("LORE_DISABLE_SYNC", "1")
            .stdin(Stdio::null())
            .output()
            .unwrap()
    }
    /// The JSON a command prints; it must succeed.
    fn json(&self, args: &[&str]) -> Value {
        let out = self.run(args);
        let error = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{args:?}: {error}");
        serde_json::from_slice(&out.stdout).unwrap()
    }
    fn index(&self) -> Value {
        self.json(&["index"])
    }
    /// The sessions `lore search` finds in this project.
    fn found(&self, query: &str) -> Vec<String> {
        let hits = self.json(&["search", query]);
        let hits = hits.as_array().expect("a bare array").iter();
        let mut ids: Vec<_> = hits.map(|h| h["session_id"].as_str().unwrap().to_owned()).collect();
        ids.sort();
        ids.dedup();
        ids
    }
    fn write(&self, name: &str, body: impl AsRef<[u8]>) -> PathBuf {
        let path = self.sessions.join(name);
        fs::write(&path, body).unwrap();
        path
    }
    fn say(&self, text: &str) -> String {
        line(json!({"type":"user","cwd":self.cwd,"timestamp":"2026-12-01T10:00:00Z","message":{"content":text}}))
    }
    fn db(&self) -> rusqlite::Connection {
        rusqlite::Connection::open(self.home.join("lore/state.db")).unwrap()
    }
}

fn line(value: Value) -> String {
    format!("{value}\n")
}
/// `text`, cut after the first byte of its last character `ü`.
fn cut(text: &str) -> Vec<u8> {
    let at = text.rfind('ü').expect("a two-byte character");
    text.as_bytes()[..=at].to_vec()
}
/// Whether this user can read a file of mode 000, as root can.
fn reads_everything() -> bool {
    unsafe { libc::geteuid() == 0 }
}
fn mode(path: &Path, bits: u32) {
    fs::set_permissions(path, fs::Permissions::from_mode(bits)).unwrap();
}
/// The refused files of `lore index` as (file name, reason).
fn refused(done: &Value) -> Vec<(String, String)> {
    let files = done["refused_files"].as_array().expect("a list of refused files");
    let text = |row: &Value, key: &str| row[key].as_str().unwrap().to_owned();
    files
        .iter()
        .map(|row| {
            let path = text(row, "path");
            (path.rsplit('/').next().unwrap().to_owned(), text(row, "reason"))
        })
        .collect()
}

/// Every damage that failed `index`, `search` and `ask` as a whole, with the
/// name and the reason `lore index` must give, or none for a file whose sound
/// lines are indexed.
type Damage = (&'static str, fn(&Fixture), Option<(&'static str, &'static str)>);
const DAMAGES: &[Damage] = &[
    ("a tail cut inside a character", |f| {
        let mut body = f.say("zeppelin first").into_bytes();
        body.extend(cut(&f.say("zeppelin für")));
        f.write("bad.jsonl", body);
    }, None),
    ("a line cut inside a character", |f| {
        let mut body = f.say("zeppelin first").into_bytes();
        body.extend(cut(&f.say("lost für")));
        body.extend(format!("\n{}", f.say("zeppelin last")).into_bytes());
        f.write("bad.jsonl", body);
    }, None),
    ("a hard link", |f| {
        let path = f.write("bad.jsonl", f.say("neverread"));
        fs::hard_link(path, f.home.join("second-link")).unwrap();
    }, Some(("bad.jsonl", "unsafe_path"))),
    ("a copy named .bak", |f| {
        f.write("bad.bak.jsonl", f.say("neverread"));
    }, Some(("bad.bak.jsonl", "bad_name"))),
    ("a name with a space", |f| {
        f.write("notes 1.jsonl", f.say("neverread"));
    }, Some(("notes 1.jsonl", "bad_name"))),
    ("a folder that is no project", |f| {
        let folder = f.home.join("projects/no..project");
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("a.jsonl"), f.say("neverread")).unwrap();
    }, Some(("a.jsonl", "bad_name"))),
    ("no line that is text", |f| {
        f.write("bad.jsonl", b"\xff\xfe\x00\n\xc3\n");
    }, Some(("bad.jsonl", "bad_content"))),
    ("a line past the limit", |f| {
        f.write("bad.jsonl", vec![b'x'; 8 * 1024 * 1024 + 1]);
    }, Some(("bad.jsonl", "too_large"))),
    ("a damaged Codex rollout", |f| {
        let codex = f.home.join("codex/2026/12/01");
        fs::create_dir_all(&codex).unwrap();
        let mut body = line(json!({"type":"session_meta","payload":{"id":"thread","cwd":f.cwd}})).into_bytes();
        body.extend(b"\xc3\n");
        body.extend(line(json!({"type":"response_item","timestamp":"2026-12-01T10:00:00Z","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"zeppelin rollout"}]}})).bytes());
        fs::write(codex.join("rollout.jsonl"), body).unwrap();
    }, None),
    ("a hard-linked Codex rollout", |f| {
        let codex = f.home.join("codex");
        fs::create_dir_all(&codex).unwrap();
        fs::write(codex.join("rollout.jsonl"), "neverread").unwrap();
        fs::hard_link(codex.join("rollout.jsonl"), f.home.join("second-link")).unwrap();
    }, Some(("rollout.jsonl", "unsafe_path"))),
    ("a hard-linked oh-my-pi session", |f| {
        let omp = f.home.join("omp/bucket");
        fs::create_dir_all(&omp).unwrap();
        fs::write(omp.join("x.jsonl"), "neverread").unwrap();
        fs::hard_link(omp.join("x.jsonl"), f.home.join("second-link")).unwrap();
    }, Some(("x.jsonl", "unsafe_path"))),
];

#[test]
fn a_healthy_session_stays_findable_next_to_every_kind_of_damage() {
    for (what, damage, left_out) in DAMAGES {
        let f = Fixture::new();
        f.write("good.jsonl", f.say("the zeppelin hangar"));
        damage(&f);
        let done = f.index();
        assert!(f.found("zeppelin").contains(&"good".into()), "{what}");
        assert!(f.found("neverread").is_empty(), "{what}");
        let asked = f.json(&["ask", "where is the zeppelin?"]);
        let sessions = asked["sessions"].as_array().unwrap();
        assert!(sessions.iter().any(|h| h["session_id"] == "good"), "{what}");
        assert!(asked.get("index_stale").is_none(), "{what}");
        let expected: Vec<_> = left_out.iter().map(|(n, r)| (n.to_string(), r.to_string())).collect();
        assert_eq!(refused(&done), expected, "{what}");
        assert_eq!(done["refused"], expected.len(), "{what}");
        // Again, now that nothing changed: the same report, and the same
        // files in `lore doctor`, which reads no transcript itself.
        let again = f.index();
        assert_eq!((&again["indexed"], &again["refused_files"]), (&json!(0), &done["refused_files"]), "{what}");
        let doctor = f.json(&["doctor"]);
        assert_eq!(doctor["index_refused"], json!({"count":expected.len(),"files":done["refused_files"]}), "{what}");
    }
}

#[test]
fn an_unreadable_file_or_folder_is_left_out_alone() {
    if reads_everything() {
        return;
    }
    let f = Fixture::new();
    f.write("good.jsonl", f.say("the zeppelin hangar"));
    let file = f.write("bad.jsonl", f.say("neverread"));
    let folder = f.home.join("projects/closed");
    fs::create_dir(&folder).unwrap();
    mode(&file, 0o000);
    mode(&folder, 0o000);
    let done = f.run(&["index"]);
    let found = f.run(&["search", "zeppelin"]);
    let doctor = f.run(&["doctor"]);
    mode(&folder, 0o700);
    assert!(done.status.success() && found.status.success() && doctor.status.success());
    let done: Value = serde_json::from_slice(&done.stdout).unwrap();
    let unreadable = |name: &str| (name.to_owned(), "unreadable".to_owned());
    assert_eq!(refused(&done), [unreadable("bad.jsonl"), unreadable("closed")]);
    let found: Value = serde_json::from_slice(&found.stdout).unwrap();
    assert_eq!(found[0]["session_id"], "good");
    let doctor: Value = serde_json::from_slice(&doctor.stdout).unwrap();
    assert_eq!(doctor["index_refused"]["count"], 2);
}

/// A damaged line is skipped; the lines around it keep their numbers, and the
/// pointers of tool calls after it still name the right bytes.
#[test]
fn a_damaged_line_leaves_numbers_offsets_and_digests_right() {
    let f = Fixture::new();
    let call = |id: &str, command: &str| {
        line(json!({"type":"assistant","timestamp":"2026-12-01T10:00:01Z","message":{"content":[
            {"type":"text","text":format!("Because of {id}.")},
            {"type":"tool_use","id":id,"name":"Bash","input":{"command":command}}]}}))
    };
    let result = |id: &str, output: &str| {
        line(json!({"type":"user","timestamp":"2026-12-01T10:00:02Z","message":{"content":[
            {"type":"tool_result","tool_use_id":id,"content":output,"is_error":false}]}}))
    };
    let mut body = f.say("zeppelin start").into_bytes();
    body.extend(cut(&f.say("lost für")));
    body.push(b'\n');
    body.extend(call("toolu_1", "svc show").bytes());
    body.extend(b"\xff\n");
    body.extend(result("toolu_1", "region = seven").bytes());
    f.write("s1.jsonl", body);
    for pass in [&["index"][..], &["index", "--force"]] {
        assert_eq!(f.json(pass)["indexed"], 1);
        let shown = f.json(&["session", "s1", "--call", "toolu_1"]);
        assert_eq!((&shown["status"], &shown["output"], &shown["line"]), (&json!("live"), &json!("region = seven"), &json!(3)));
        let events = f.json(&["events", "--session", "s1", "--verify", "--json"]);
        let events = events.as_array().unwrap();
        assert!(events.len() >= 3, "{events:?}");
        for event in events.iter().filter(|e| e["kind"] != "action") {
            assert_eq!(event["verified"], "ok", "{event}");
        }
    }
}

#[test]
fn an_indexed_session_survives_damage_and_follows_the_repaired_file() {
    let changes: &[(&str, fn(&Fixture, &Path), fn(&Path))] = &[
        (
            "a hard link",
            |f, path| fs::hard_link(path, f.home.join("second-link")).unwrap(),
            |path| fs::remove_file(path.ancestors().nth(3).unwrap().join("second-link")).unwrap(),
        ),
        ("no permission", |_, path| mode(path, 0o000), |path| mode(path, 0o600)),
        ("garbage", |_, path| fs::write(path, b"\xff\xfe\n").unwrap(), |_| {}),
    ];
    for (what, damage, repair) in changes {
        if *what == "no permission" && reads_everything() {
            continue;
        }
        let f = Fixture::new();
        f.write("good.jsonl", f.say("healthy"));
        let path = f.write("bad.jsonl", f.say("zeppelin before"));
        f.index();
        damage(&f, &path);
        for pass in [&["index"][..], &["index", "--force"]] {
            let done = f.json(pass);
            assert_eq!(done["refused"], 1, "{what}: {done}");
            assert_eq!(f.found("zeppelin"), ["bad"], "{what}");
            let session = f.json(&["session", "bad"]);
            assert_eq!(session["rows"][0]["content"], "zeppelin before", "{what}");
        }
        repair(&path);
        // Repaired without a new time or size: the file counts as read.
        let done = f.index();
        assert_eq!(done["refused"], if *what == "garbage" { 1 } else { 0 }, "{what}");
        assert_eq!(f.found("zeppelin"), ["bad"], "{what}");
        fs::write(&path, f.say("zeppelin before") + &f.say("dirigible after")).unwrap();
        assert_eq!(f.index()["indexed"], 1, "{what}");
        assert_eq!(f.found("dirigible"), ["bad"], "{what}");
        assert_eq!(f.json(&["doctor"])["index_refused"], json!({"count":0,"files":[]}));
    }
}

/// `lore index` names at most 20 files and counts all of them; a path is
/// scrubbed and shortened to its end, and holds no control character.
#[test]
fn the_list_of_refused_files_is_bounded_and_scrubbed() {
    let f = Fixture::new();
    for i in 0..30 {
        f.write(&format!("b{i:02}.bak.jsonl"), "");
    }
    f.write("a.\u{1b}[31m sk-abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ012345.jsonl", "");
    let done = f.index();
    assert_eq!(done["refused"], 31);
    let files = done["refused_files"].as_array().unwrap();
    assert_eq!(files.len(), 20);
    let first = files[0]["path"].as_str().unwrap();
    assert!(first.contains("REDACTED") && !first.contains("sk-abc"), "{first}");
    assert!(!first.chars().any(char::is_control), "{first:?}");
    assert!(files.iter().all(|row| row["path"].as_str().unwrap().chars().count() <= 400));
}

/// While another process holds the write lock the index cannot be refreshed,
/// but what it holds can be read: `search` still prints a bare array and says
/// so on stderr, `ask` says so in a field as well.
#[test]
fn a_locked_store_answers_from_the_existing_index_and_says_so() {
    let f = Fixture::new();
    let call = json!({"type":"tool_use","id":"toolu_1","name":"Bash","input":{"command":"zeppelin --land"}});
    let call = line(json!({"type":"assistant","timestamp":"2026-12-01T10:00:01Z","message":{"content":[call]}}));
    f.write("good.jsonl", f.say("the zeppelin hangar") + &call);
    f.index();
    let claim = "INSERT INTO beliefs(subject,claim,confidence,status) VALUES('user','The zeppelin is grey',0.5,'active');
        INSERT INTO belief_fts(belief_id,claim) SELECT id,claim FROM beliefs";
    f.db().execute_batch(claim).unwrap();
    f.write("new.jsonl", f.say("zeppelin newer"));
    let lock = f.db();
    lock.execute_batch("BEGIN IMMEDIATE").unwrap();
    let search = f.run(&["search", "zeppelin"]);
    let ask = f.run(&["ask", "where is the zeppelin?"]);
    let invalid = f.run(&["search", "??"]);
    lock.execute_batch("ROLLBACK").unwrap();
    let stderr = |out: &Output| String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(search.status.success(), "{}", stderr(&search));
    let hits: Value = serde_json::from_slice(&search.stdout).unwrap();
    let shown = |hits: &Value| -> Vec<(String, String)> {
        let text = |hit: &Value, key: &str| hit[key].as_str().unwrap().to_owned();
        hits.as_array().unwrap().iter().map(|h| (text(h, "session_id"), text(h, "role"))).collect()
    };
    let expected = ["user", "tool"].map(|role| ("good".to_owned(), role.to_owned()));
    assert_eq!(shown(&hits), expected);
    assert!(stderr(&search).contains("not refreshed (timeout)"), "{}", stderr(&search));
    assert!(ask.status.success(), "{}", stderr(&ask));
    let pack: Value = serde_json::from_slice(&ask.stdout).unwrap();
    assert_eq!(shown(&pack["sessions"]), expected);
    assert_eq!(pack["beliefs"]["matches"][0]["claim"], "The zeppelin is grey");
    assert_eq!(pack["index_stale"]["reason"], "timeout");
    assert!(stderr(&ask).contains("not refreshed (timeout)"), "{}", stderr(&ask));
    // An invalid query is an error, and is told at once.
    assert!(!invalid.status.success() && invalid.stdout.is_empty());
    assert_eq!(stderr(&invalid), "lore-rs: invalid_request\n");
    assert_eq!(f.found("zeppelin"), ["good", "new"]);
}

/// The same when a write fails, as on a full disk.
#[test]
fn a_failed_write_answers_from_the_existing_index_and_says_so() {
    let f = Fixture::new();
    f.write("good.jsonl", f.say("the zeppelin hangar"));
    f.index();
    let full = "CREATE TRIGGER full BEFORE INSERT ON sessions BEGIN SELECT RAISE(FAIL,'database or disk is full'); END";
    f.db().execute_batch(full).unwrap();
    f.write("new.jsonl", f.say("zeppelin newer"));
    assert!(!f.run(&["index"]).status.success());
    for command in ["search", "ask"] {
        let out = f.run(&[command, "zeppelin"]);
        assert!(out.status.success(), "{command}");
        assert!(String::from_utf8_lossy(&out.stderr).contains("not refreshed (operation_failed)"));
        let shown: Value = serde_json::from_slice(&out.stdout).unwrap();
        let hits = if command == "ask" { &shown["sessions"] } else { &shown };
        assert_eq!((hits.as_array().unwrap().len(), &hits[0]["session_id"]), (1, &json!("good")));
    }
    f.db().execute_batch("DROP TRIGGER full").unwrap();
    assert_eq!(f.found("zeppelin"), ["good", "new"]);
}

/// A source that cannot be listed at all is named, `search` and `ask` say that
/// something can be missing, and the other sources are indexed.
#[test]
fn an_unusable_source_does_not_stop_the_others() {
    let f = Fixture::new();
    f.write("good.jsonl", f.say("the zeppelin hangar"));
    fs::create_dir(f.home.join("elsewhere")).unwrap();
    std::os::unix::fs::symlink(f.home.join("elsewhere"), f.home.join("codex")).unwrap();
    assert_eq!(refused(&f.index()), [("codex".to_owned(), "unsafe_path".to_owned())]);
    let search = f.run(&["search", "zeppelin"]);
    let hits: Value = serde_json::from_slice(&search.stdout).unwrap();
    assert_eq!(hits[0]["session_id"], "good");
    assert!(String::from_utf8_lossy(&search.stderr).contains("not refreshed (unsafe_path)"));
    assert_eq!(f.json(&["ask", "zeppelin"])["index_stale"]["reason"], "unsafe_path");
    // A list of what can be reviewed is not cut short in silence.
    assert!(!f.run(&["backfill", "--list"]).status.success());
}

/// A store that cannot be opened at all has no index to answer from.
#[test]
fn search_without_any_store_still_fails() {
    let f = Fixture::new();
    fs::write(f.home.join("lore"), "a file where the store belongs").unwrap();
    let out = f.run(&["search", "zeppelin"]);
    assert!(!out.status.success() && out.stdout.is_empty());
}

/// A message or claim longer than LORE stores itself, as an import or an
/// earlier build can leave one. FTS5 counts a snippet in tokens, so one token
/// without a break makes a snippet of the whole message.
#[test]
fn one_huge_token_breaks_neither_search_nor_ask_nor_session() {
    // The scrubber replaces a long run of ASCII letters; it keeps the others.
    for token in ["x".repeat(70_000), "漢".repeat(24_000), "漢".repeat(400_000)] {
        let f = Fixture::new();
        f.write("good.jsonl", f.say("the zeppelin hangar"));
        f.index();
        let slug = config::project_slug(&f.cwd);
        for (sid, content) in [("before", format!("{token} zeppelin")), ("after", format!("zeppelin {token}"))] {
            let db = f.db();
            db.execute(
                "INSERT INTO msg(session_id,project,ts,role,content) VALUES(?,?,'','user',?)",
                rusqlite::params![sid, slug, content],
            )
            .unwrap();
            db.execute(
                "INSERT INTO beliefs(subject,claim,confidence,status,created,updated)
                 VALUES('user',?,0.5,'active','2026-12-01T10:00:00Z','2026-12-01T10:00:00Z')",
                [&content],
            )
            .unwrap();
            let id = db.last_insert_rowid();
            db.execute("INSERT INTO belief_fts(belief_id,claim) VALUES(?,?)", rusqlite::params![id, content])
                .unwrap();
        }
        let found = f.json(&["search", "zeppelin"]);
        let found = found.as_array().unwrap();
        assert!(found.iter().any(|h| h["session_id"] == "good"));
        for hit in found.iter().filter(|h| h["session_id"] != "good") {
            let shown = hit["snippet"].as_str().unwrap();
            assert!(shown.contains("[zeppelin]") && shown.chars().count() <= 4002, "{}", shown.len());
        }
        let asked = f.json(&["ask", "zeppelin"]);
        let sessions = asked["sessions"].as_array().unwrap();
        assert!(sessions.iter().any(|h| h["session_id"] == "good"));
        assert!(asked["beliefs"]["matches"].is_array());
        let claims = f.json(&["belief", "search", "zeppelin"]);
        assert!(claims.is_array());
        f.json(&["belief", "list"]);
        if token.len() < 1024 * 1024 {
            assert_eq!(f.json(&["session", "after"])["rows"][0]["truncated"], token.starts_with('漢'));
            assert_eq!(found.len(), 3);
        }
    }
}

/// Reviews list and read transcripts too: a stray file, a damaged name or an
/// unsafe transcript must not stop the others.
#[test]
fn backfill_lists_and_plans_the_healthy_sessions() {
    let f = Fixture::new();
    f.write("good.jsonl", f.say("the zeppelin hangar").repeat(6));
    let bad = f.write("bad.jsonl", f.say("neverread"));
    fs::hard_link(bad, f.home.join("second-link")).unwrap();
    fs::write(f.home.join("projects/.DS_Store"), "").unwrap();
    fs::create_dir(f.home.join("projects/no..project")).unwrap();
    let codex = f.home.join("codex");
    fs::create_dir_all(&codex).unwrap();
    fs::write(codex.join("rollout.jsonl"), "{}").unwrap();
    fs::hard_link(codex.join("rollout.jsonl"), f.home.join("third-link")).unwrap();
    let said = |i: usize| format!("the zeppelin hangar {i}");
    let mut rollout = line(json!({"type":"session_meta","payload":{"id":"codex-thread","cwd":f.cwd}}));
    let mut omp = line(json!({"type":"session","version":3,"id":"omp-session","timestamp":"2026-12-01T10:00:00Z","cwd":f.cwd}));
    for i in 0..6 {
        rollout += &line(json!({"type":"response_item","timestamp":"2026-12-01T10:00:00Z","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":said(i)}]}}));
        omp += &line(json!({"type":"message","id":format!("m{i}"),"timestamp":"2026-12-01T10:00:00Z","message":{"role":"user","attribution":"user","content":[{"type":"text","text":said(i)}]}}));
    }
    fs::create_dir_all(codex.join("2026/12/01")).unwrap();
    fs::write(codex.join("2026/12/01/good.jsonl"), rollout).unwrap();
    fs::create_dir_all(f.home.join("omp/bucket")).unwrap();
    fs::write(f.home.join("omp/bucket/good.jsonl"), omp).unwrap();
    let slug = config::project_slug(&f.cwd);
    let list = f.json(&["backfill", "--list"]);
    assert_eq!(list["projects"], json!({&slug:4}));
    let out = f.run(&["backfill", "--project", &slug, "--dry-run"]);
    let plan: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!((&plan["planned"], &plan["failed"]), (&json!(3), &json!(1)));
    assert_eq!(plan["projects"][0]["failures"], json!([{"session":"bad","error":"unsafe_path","may_have_applied":false}]));
    // The latest one is reviewed, whichever harness wrote it.
    let hour = |n: u64| std::time::SystemTime::now() + std::time::Duration::from_secs(3600 * n);
    for (n, path, id) in [
        (1, f.sessions.join("good.jsonl"), "good"),
        (2, codex.join("2026/12/01/good.jsonl"), "codex-thread"),
        (3, f.home.join("omp/bucket/good.jsonl"), "omp-session"),
    ] {
        fs::File::open(&path).unwrap().set_modified(hour(n)).unwrap();
        assert_eq!(f.json(&["review", "--latest", "--dry-run"])["session_id"], id);
    }
}

/// Claude Code files a session under the folder it was started in, which can be
/// a subfolder or a linked worktree of the project.
#[test]
fn sessions_started_in_a_subfolder_or_worktree_belong_to_their_project() {
    let f = Fixture::new();
    let (sub, tree) = (f.cwd.join("viz"), f.home.join("tree"));
    let admin = f.cwd.join(".git/worktrees/tree");
    for dir in [&sub.join("src"), &f.cwd.join("docs"), &tree, &admin] {
        fs::create_dir_all(dir).unwrap();
    }
    fs::write(tree.join(".git"), format!("gitdir: {}\n", admin.display())).unwrap();
    fs::write(admin.join("gitdir"), format!("{}/.git\n", tree.display())).unwrap();
    let folder = |start: &Path| -> String {
        start.to_str().unwrap().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect()
    };
    let hour = |n: u64| std::time::SystemTime::now() + std::time::Duration::from_secs(3600 * n);
    for (n, start, id) in [(1, &f.cwd, "top"), (2, &sub, "sub"), (3, &tree, "linked")] {
        let path = f.home.join("projects").join(folder(start)).join(format!("{id}.jsonl"));
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let said = line(json!({"type":"user","cwd":start,"message":{"content":"the zeppelin hangar"}}));
        fs::write(&path, said.repeat(4)).unwrap();
        fs::File::open(&path).unwrap().set_modified(hour(n)).unwrap();
    }
    let slug = config::project_slug(&f.cwd);
    assert_eq!(f.json(&["backfill", "--list"])["projects"], json!({&slug:3}));
    let plan = |name: &str| f.json(&["backfill", "--project", name, "--dry-run"]);
    let all = plan(&slug);
    assert_eq!((&all["planned"], &all["skipped"]), (&json!(3), &json!(0)));
    // `lore doctor` names the folders. One of them means its sessions only.
    let one = plan(&folder(&sub));
    assert_eq!((&one["planned"], &one["projects"][0]["project"]), (&json!(1), &json!(slug)));
    // Each folder has a session of its own that may be running now.
    let latest = |cwd: &Path| {
        f.json(&["review", "--latest", "--dry-run", "--cwd", cwd.to_str().unwrap()])["session_id"].clone()
    };
    for (cwd, id) in [
        (&f.cwd, "top"),
        (&f.cwd.join("docs"), "top"),
        (&sub, "sub"),
        (&sub.join("src"), "sub"),
        (&tree, "linked"),
    ] {
        assert_eq!(latest(cwd), id, "{cwd:?}");
    }
    fs::remove_file(f.sessions.join("top.jsonl")).unwrap();
    assert_eq!(latest(&f.cwd), "linked");
}
