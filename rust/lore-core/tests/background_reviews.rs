//! Reviews a hook hands to a detached job, on Linux and macOS: the hook
//! returns at once, and the review keeps its result although the session goes
//! on writing its transcript.
#![cfg(any(target_os = "linux", target_os = "macos"))]
use lore_core::config;
use serde_json::{json, Value};
use std::{
    fs,
    io::Write,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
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
        let mut hook = Command::new(env!("CARGO_BIN_EXE_lore-rs"))
            .args(["hook", "--engine", "claude", "--event", event])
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
        let input = json!({"cwd":cwd,"session_id":"owned-session","transcript_path":transcript});
        writeln!(hook.stdin.take().unwrap(), "{input}").unwrap();
        hook.wait_with_output().unwrap()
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
