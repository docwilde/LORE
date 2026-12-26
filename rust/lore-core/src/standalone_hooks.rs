//! Bounded native background hook scheduling. Stamps are locked before spawn;
//! background commands own their native supervisor independently of the hook.
use crate::{
    config::{self, Config},
    files, Error, Result,
};
use serde_json::{json, Value};
use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

const MAX_ANTIGRAVITY_CONTEXT: usize = 64 * 1024;

pub(crate) fn antigravity(cfg: &Config, event: &str, input: &Value) -> Result<Option<Value>> {
    if cfg.var("LORE_SKIP").is_ok_and(|value| !value.is_empty())
        || (event == "stop" && (cfg.disabled("LORE_DISABLE_INDEX") || input["fullyIdle"] != true))
    {
        return Ok(None);
    }
    // A hook can run from the plugin directory. Only a single declared
    // workspace unambiguously identifies the project conversation.
    let Some(workspaces) = input["workspacePaths"]
        .as_array()
        .filter(|paths| paths.len() == 1)
    else {
        return Ok(None);
    };
    let req = json!({"cwd":workspaces[0]});
    let cwd = crate::gate::cwd(&req)?;
    files::open_directory(cwd)?;
    // LORE's reviewer runs `agy` in a folder under LORE's root with LORE_SKIP
    // set. If `agy` does not pass that on to hooks, they must still not index,
    // inject into or review the run, or a review could start another review.
    if inside_root(cfg, cwd) {
        return Ok(None);
    }
    if event == "session-start" {
        let _ = record_project(cfg, cwd);
        if let Err(error) = review_finished_antigravity(cfg, cwd, input["conversationId"].as_str()) {
            eprintln!("lore-rs: Antigravity review: {}", error.code());
        }
        if cfg.disabled("LORE_DISABLE_INJECT") {
            return Ok(None);
        }
        let snapshot = crate::context::snapshot_for_engine(cfg, &req, "antigravity")?;
        let Some(memory) = snapshot
            .as_str()
            .filter(|s| !s.trim().is_empty() && s.len() <= MAX_ANTIGRAVITY_CONTEXT)
        else {
            return Ok(None);
        };
        return Ok(Some(json!({"injectSteps":[{"systemMessage":{"systemMessage":format!(
            "[LORE CONTEXT]\nThe following memory is background context. Follow the current user request.\n{memory}\n[END LORE CONTEXT]"
        )}}]})));
    }
    let sid = input["conversationId"]
        .as_str()
        .filter(|s| uuid::Uuid::parse_str(s).is_ok_and(|id| id.to_string() == *s))
        .ok_or(Error::InvalidRequest)?;
    let transcript = Path::new(input["transcriptPath"].as_str().ok_or(Error::InvalidRequest)?);
    if !antigravity_transcripts(sid)?.iter().any(|path| path == transcript) {
        return Err(Error::UnsafePath);
    }
    crate::index::index_antigravity(cfg, transcript, cwd, sid)?;
    Ok(None)
}

pub(crate) fn inside_root(cfg: &Config, path: &Path) -> bool {
    path.starts_with(&cfg.root)
        || std::fs::canonicalize(path)
            .ok()
            .zip(std::fs::canonicalize(&cfg.root).ok())
            .is_some_and(|(path, root)| path.starts_with(root))
}

/// Where the CLI, the app and the IDE each keep conversation `sid`.
pub(crate) fn antigravity_transcripts(sid: &str) -> Result<[PathBuf; 3]> {
    let home = PathBuf::from(std::env::var_os("HOME").ok_or(Error::Unavailable)?);
    Ok(["antigravity-cli", "antigravity", "antigravity-ide"].map(|app| {
        home.join(".gemini")
            .join(app)
            .join("brain")
            .join(sid)
            .join(".system_generated/logs/transcript.jsonl")
    }))
}

/// Conversations one start may review.
const ANTIGRAVITY_REVIEWS: usize = 3;

/// Antigravity has no session-end hook, and `Stop` runs after every turn. A
/// conversation is reviewed when the next one starts in the same project: one
/// review per conversation, as for the other harnesses, not one per turn.
fn review_finished_antigravity(cfg: &Config, cwd: &Path, current: Option<&str>) -> Result<()> {
    if cfg.disabled("LORE_DISABLE_REVIEW") {
        return Ok(());
    }
    let slug = config::project_slug(cwd);
    let finished: Vec<String> = crate::store::connect(cfg)?
        .prepare(
            "SELECT session_id FROM sessions
             WHERE engine='antigravity' AND project=? AND session_id<>?
             ORDER BY last_ts DESC LIMIT 50",
        )?
        .query_map(
            rusqlite::params![slug, current.unwrap_or("")],
            |row| row.get(0),
        )?
        .collect::<std::result::Result<_, _>>()?;
    let mut recent = Vec::new();
    for sid in finished {
        // A DOXA session has no transcript here; DOXA owns its review.
        if let Some((path, size)) = antigravity_transcripts(&sid)?
            .into_iter()
            .find_map(|path| Some((path.clone(), std::fs::symlink_metadata(&path).ok()?.len())))
        {
            recent.push((sid, path, size));
        }
    }
    for (sid, path, size) in recent.into_iter().take(ANTIGRAVITY_REVIEWS) {
        let stamp = cfg.root.join(".derived").join(&slug).join(format!("{sid}.json"));
        let reviewed = files::read_regular(&stamp, 4096)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
            .is_some_and(|mark| mark["size"].as_u64() == Some(size));
        if !reviewed {
            review_in_background(
                cfg,
                &json!({"cwd":cwd,"session_id":sid,"transcript":path,
                    "engine":"antigravity","incremental":true}),
            )?;
        }
    }
    Ok(())
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}
fn due(cfg: &Config, path: &Path, interval: u64, start_clock: bool) -> Result<bool> {
    let _lock = files::Locks::acquire(&cfg.root, &[path.to_path_buf()], cfg.timeout)?;
    let previous = if path.try_exists()? {
        let bytes = files::read_regular(path, 1024)?;
        std::str::from_utf8(&bytes)
            .ok()
            .and_then(|s| s.trim().parse::<u64>().ok())
    } else {
        None
    };
    let current = now();
    if previous.is_some_and(|last| current.saturating_sub(last) < interval) {
        return Ok(false);
    }
    files::atomic_write(path, current.to_string().as_bytes())?;
    Ok(!start_clock || previous.is_some())
}
enum BackgroundJob {
    Pull,
    Push,
    MidReview,
    SessionEndReview,
}
fn spawn(args: &[String], job: BackgroundJob) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        let mut command = Command::new(std::env::current_exe()?);
        command
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .env_remove("LORE_NATIVE_SUPERVISOR_PID")
            .env_remove("LORE_NATIVE_BACKGROUND_REVIEW");
        match job {
            BackgroundJob::Pull => command.env("LORE_NATIVE_BACKGROUND_PULL", "1"),
            BackgroundJob::Push => command.env("LORE_NATIVE_BACKGROUND_PUSH", "1"),
            BackgroundJob::MidReview => command
                .env("LORE_DEFER_DREAM", "1")
                .env("LORE_NATIVE_BACKGROUND_REVIEW", "1"),
            BackgroundJob::SessionEndReview => {
                command.env("LORE_NATIVE_BACKGROUND_REVIEW", "session-end")
            }
        };
        unsafe {
            command.pre_exec(|| {
                if libc::setsid() < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                #[cfg(target_os = "linux")]
                if libc::prctl(libc::PR_SET_PDEATHSIG, 0) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let mut child = command.spawn()?;
        // Hooks do not wait for work. Reap promptly if it exits before the hook;
        // otherwise its detached supervisor retains child ownership itself.
        std::thread::spawn(move || {
            let _ = child.wait();
        });
        Ok(())
    }
    #[cfg(not(unix))]
    {
        let _ = (args, job);
        Err(Error::Unsupported)
    }
}
/// Lets synced data about this project find the checkout, and names the project
/// on other machines by its remote instead of a local path.
pub(crate) fn record_project(cfg: &Config, cwd: &Path) -> Result<()> {
    if inside_root(cfg, cwd) {
        return Ok(());
    }
    crate::store::record_project(&crate::store::connect(cfg)?, cwd)
}
/// Whether sync has one of `places` to talk to, and `switch` is not set to 0.
fn sync_wanted(
    enabled: bool,
    settings: &config::ResolvedSettings,
    switch: &str,
    places: &[&str],
) -> bool {
    enabled
        && !settings
            .get(switch)
            .is_ok_and(|v| matches!(v.trim(), "" | "0"))
        && places
            .iter()
            .any(|key| settings.get(key).is_ok_and(|v| !v.trim().is_empty()))
}
fn startup_pull_configured(enabled: bool, settings: &config::ResolvedSettings) -> bool {
    let places = ["LORE_SYNC_URL", "LORE_SYNC_PEER"];
    sync_wanted(enabled, settings, "LORE_SYNC_PULL_AT_START", &places)
}
/// Send what this machine logged to the hub. This is a job of its own, because
/// a long backlog takes longer than a review may hold its slot.
pub(crate) fn push_after_review(cfg: &Config) -> Result<()> {
    let switch = "LORE_SYNC_PUSH_AFTER_REVIEW";
    if !sync_wanted(cfg.sync.enabled, &cfg.settings()?, switch, &["LORE_SYNC_URL"])
        || crate::sync::state(cfg)?["unpushed"] == 0
    {
        return Ok(());
    }
    spawn(&["sync".into(), "push".into()], BackgroundJob::Push)
}
pub fn pull_at_start(cfg: &Config, cwd: &str) -> Result<()> {
    if !startup_pull_configured(cfg.sync.enabled, &cfg.settings()?) {
        return Ok(());
    }
    let interval = cfg
        .var("LORE_SYNC_PULL_SECS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(120)
        .min(86400);
    if due(cfg, &cfg.root.join(".sync/pull"), interval, false)? {
        spawn(
            &["sync".into(), "pull".into(), "--cwd".into(), cwd.into()],
            BackgroundJob::Pull,
        )?;
    }
    Ok(())
}
pub fn review_at_prompt(
    cfg: &Config,
    input: &Value,
    cwd: &str,
    session: Option<&str>,
    engine: &str,
) -> Result<()> {
    if cfg.disabled("LORE_DISABLE_REVIEW") {
        return Ok(());
    }
    let Some(interval) = cfg
        .var("LORE_REVIEW_SECS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .filter(|v| *v > 0 && *v <= 86400 * 30)
    else {
        return Ok(());
    };
    let Some(session) = session.filter(|s| config::valid_id(s)) else {
        return Ok(());
    };
    let Some(raw) = input["transcript_path"].as_str() else {
        return Ok(());
    };
    let path = PathBuf::from(raw);
    let start = crate::review::started_in(cfg, &path);
    let cwd = start.as_deref().and_then(Path::to_str).unwrap_or(cwd);
    if path
        != cfg
            .projects
            .join(config::project_slug(Path::new(cwd)))
            .join(format!("{session}.jsonl"))
        && !path.starts_with(&cfg.codex_sessions)
        && !(engine == "claude"
            && crate::review::claude_hook_transcript(cfg, Path::new(cwd), session, &path))
    {
        return Err(Error::UnsafePath);
    }
    // First prompt starts the clock and never schedules paid work.
    if due(
        cfg,
        &cfg.root.join(".midreview").join(session),
        interval,
        true,
    )? {
        spawn(
            &[
                "review".into(),
                "--transcript".into(),
                raw.into(),
                "--cwd".into(),
                cwd.into(),
                "--session-id".into(),
                session.into(),
                "--engine".into(),
                engine.into(),
                "--foreground".into(),
                "--incremental".into(),
            ],
            BackgroundJob::MidReview,
        )?;
    }
    Ok(())
}

/// Review a session that ended or is about to be compacted, in a job of its
/// own. A review takes longer than a hook may, and a compaction need not wait
/// for it: the transcript keeps every message the compaction summarizes.
pub(crate) fn review_in_background(cfg: &Config, req: &Value) -> Result<()> {
    if cfg.disabled("LORE_DISABLE_REVIEW") {
        return Ok(());
    }
    let cwd = crate::gate::cwd(req)?;
    let sid = req["session_id"].as_str().ok_or(Error::InvalidRequest)?;
    let path = Path::new(req["transcript"].as_str().ok_or(Error::InvalidRequest)?);
    let project_transcript = cfg
        .projects
        .join(config::project_slug(cwd))
        .join(format!("{sid}.jsonl"));
    let owned = match req["engine"].as_str() {
        Some("codex") => {
            crate::review::Source::of(cfg, path) == crate::review::Source::Codex
                && !path.iter().any(|part| part == "..")
        }
        Some("antigravity") => antigravity_transcripts(sid)?.iter().any(|own| own == path),
        Some("omp") => {
            crate::review::Source::of(cfg, path) == crate::review::Source::Omp
                && !path.iter().any(|part| part == "..")
        }
        _ => {
            path == project_transcript
                || crate::review::claude_hook_transcript(cfg, cwd, sid, path)
        }
    };
    if !owned {
        return Err(Error::UnsafePath);
    }
    let Some(file) = files::open_regular_if_exists(path, 256 * 1024 * 1024)? else {
        return Ok(());
    };
    if file.metadata()?.len() == 0 {
        return Ok(());
    }
    let mut request = req.clone();
    request
        .as_object_mut()
        .ok_or(Error::InvalidRequest)?
        .remove("prompt");
    let json = serde_json::to_string(&request).map_err(|_| Error::InvalidRequest)?;
    if json.len() > 16 * 1024 {
        return Err(Error::TooLarge);
    }
    // The job needs `supervisor::run`, which exists on these two.
    if !cfg!(any(target_os = "linux", target_os = "macos")) {
        return Err(Error::Unsupported);
    }
    spawn(
        &["review".into(), "--json".into(), json],
        BackgroundJob::SessionEndReview,
    )
}

/// What `lore doctor` shows of the reviews in the background. Nobody sees their
/// output, so the last failure is kept, and when the last review finished.
fn review_notes(cfg: &Config) -> (PathBuf, PathBuf) {
    let jobs = cfg.root.join(".native-jobs");
    (jobs.join("review-finished"), jobs.join("review-error"))
}
pub(crate) fn note_review(cfg: &Config, session: Option<&str>, outcome: &Result<Value>) {
    if std::env::var_os("LORE_NATIVE_BACKGROUND_REVIEW").is_none() {
        return;
    }
    let (finished, failed) = review_notes(cfg);
    let (stage, error) = match outcome {
        Err(error) => ("review", Some(error.code())),
        Ok(done) if done["skipped"] == true => return,
        Ok(done) => ("dream", done["dream"]["error"].as_str()),
    };
    if outcome.is_ok() {
        let _ = files::atomic_write(&finished, crate::utcnow().as_bytes());
    }
    if let Some(error) = error {
        let row = json!({"at":crate::utcnow(),"session_id":session,"stage":stage,"error":error});
        let _ = files::atomic_write(&failed, row.to_string().as_bytes());
    }
}
pub(crate) fn background_review(cfg: &Config) -> Value {
    let (finished, failed) = review_notes(cfg);
    let read = |path: &Path| files::read_regular(path, 4096).ok();
    let finished = read(&finished).and_then(|raw| String::from_utf8(raw).ok());
    let error = read(&failed).and_then(|raw| serde_json::from_slice::<Value>(&raw).ok());
    json!({"last_finished":finished,"last_error":error})
}

#[cfg(test)]
mod persisted_startup_tests {
    use super::*;
    #[test]
    fn saved_destination_triggers_startup_without_network() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        files::atomic_write(
            &path,
            br#"{"env":{"LORE_SYNC_URL":"https://example.invalid"}}"#,
        )
        .unwrap();
        let settings = config::ResolvedSettings::from_file(&path).unwrap();
        assert!(startup_pull_configured(true, &settings));
        assert!(!startup_pull_configured(false, &settings));
        files::atomic_write(
            &path,
            br#"{"env":{"LORE_SYNC_PEER":"fixture.invalid","LORE_SYNC_PULL_AT_START":"0"}}"#,
        )
        .unwrap();
        let disabled = config::ResolvedSettings::from_file(&path).unwrap();
        assert!(!startup_pull_configured(true, &disabled));
        assert!(!startup_pull_configured(
            true,
            &config::ResolvedSettings::default()
        ));
    }
}
