//! One supervised review. All children inherit the supervisor's owned process
//! group; bounded pipes and a deadline prevent provider output or stdin stalls.
use crate::{
    config::Config,
    gate::Authority,
    reviewer::{Reviewer, Role},
    Error, Result,
};
use serde_json::Value;
use std::{
    io::{Read, Write},
    process::{Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

pub(crate) const OUTPUT_CAP: usize = 1024 * 1024;
pub fn run(cfg: &Config, req: &Value, engine: &str) -> Result<()> {
    if !matches!(engine, "claude" | "codex" | "deepseek" | "glm") {
        return Err(Error::InvalidRequest);
    }
    #[cfg(unix)]
    if unsafe { libc::getpgrp() } != unsafe { libc::getpid() } {
        return Err(Error::Untrusted);
    }
    #[cfg(not(unix))]
    return Err(Error::Unsupported);
    let settings = cfg.settings()?;
    if settings
        .get("LORE_DISABLE_REVIEW")
        .is_ok_and(|value| !matches!(value.as_str(), "" | "0"))
        || settings
            .get("LORE_SKIP")
            .is_ok_and(|value| !value.is_empty())
    {
        return Err(Error::Untrusted);
    }
    let authority = Authority::Derived {
        agent: "doxa-deriver".into(),
        engine: engine.into(),
    };
    let Some(job) = crate::review::build_review_job(cfg, req, &authority)? else {
        return Ok(());
    };
    // DOXA holds back a compaction until this review succeeds, and gives an
    // isolated Codex session a home without a login. Until DOXA asks for the
    // session's own harness, this entry point keeps the Claude reviewer.
    let reviewer = match cfg.var("LORE_REVIEWER").ok().as_deref().map(str::trim) {
        None | Some("") => Reviewer::Claude,
        Some(_) => Reviewer::for_engine(cfg, Some(engine))?,
    };
    let deadline = Instant::now() + Duration::from_secs(150);
    let response = reviewer.ask(cfg, Role::Deriver, None, job.prompt(), deadline)?;
    let result = crate::review::process_result(cfg, &job, &response)?;
    let deferred = cfg
        .var("LORE_DEFER_DREAM")
        .is_ok_and(|value| !matches!(value.as_str(), "" | "0"));
    if result["beliefs"]["derived"].as_u64().unwrap_or(0) > 0 && !deferred {
        // Earlier review effects have landed. A reconciliation error must not
        // advertise a safe retry of the complete review.
        let reconcile = (|| {
            let cwd = crate::gate::cwd(req)?;
            if let Some(dream) = crate::dream::build(cfg, cwd, &authority)? {
                let response =
                    reviewer.ask(cfg, Role::Dreamer, None, dream.prompt(), deadline)?;
                crate::dream::process(cfg, &dream, &response)?;
            }
            Ok::<(), Error>(())
        })();
        reconcile.map_err(|_| Error::MayHaveApplied)?;
    }
    Ok(())
}

pub(crate) struct Response {
    pub(crate) success: bool,
    pub(crate) out: String,
    pub(crate) err: String,
}
enum Pipe {
    Stdout(std::io::Result<Vec<u8>>),
    Stderr(std::io::Result<Vec<u8>>),
    Input(std::io::Result<()>),
}
fn collect(mut pipe: impl Read, cap: usize) -> std::io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    pipe.by_ref().take(cap as u64 + 1).read_to_end(&mut bytes)?;
    Ok(bytes)
}
/// Run one prepared provider command to its end: `input` on standard input,
/// bounded output, and no LORE hooks or reviews inside it.
pub(crate) fn call(
    mut command: Command,
    input: &[u8],
    cap: usize,
    deadline: Instant,
) -> Result<Response> {
    command
        .env("LORE_SKIP", "1")
        .env("LORE_DISABLE_REVIEW", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn()?;
    let stdout = child.stdout.take().ok_or(Error::Unavailable)?;
    let stderr = child.stderr.take().ok_or(Error::Unavailable)?;
    let mut stdin = child.stdin.take().ok_or(Error::Unavailable)?;
    let bytes = input.to_vec();
    // `codex exec` repeats the prompt on standard error.
    let err_cap = 256 * 1024 + 2 * input.len();
    let (tx, rx) = mpsc::channel();
    let out_tx = tx.clone();
    let err_tx = tx.clone();
    thread::spawn(move || {
        let _ = out_tx.send(Pipe::Stdout(collect(stdout, cap)));
    });
    thread::spawn(move || {
        let _ = err_tx.send(Pipe::Stderr(collect(stderr, err_cap)));
    });
    thread::spawn(move || {
        let _ = tx.send(Pipe::Input(stdin.write_all(&bytes)));
    });
    let outcome = (|| {
        let mut out = None;
        let mut err = None;
        let mut input = false;
        let mut status = None;
        loop {
            if Instant::now() >= deadline {
                return Err(Error::Timeout);
            }
            while let Ok(pipe) = rx.try_recv() {
                match pipe {
                    Pipe::Stdout(value) => {
                        let bytes = value?;
                        if bytes.len() > cap {
                            return Err(Error::TooLarge);
                        }
                        out = Some(String::from_utf8(bytes).map_err(|_| Error::InvalidRequest)?);
                    }
                    Pipe::Stderr(value) => {
                        let bytes = value?;
                        if bytes.len() > err_cap {
                            return Err(Error::TooLarge);
                        }
                        err = Some(String::from_utf8_lossy(&bytes).into_owned());
                    }
                    Pipe::Input(value) => {
                        value?;
                        input = true;
                    }
                }
            }
            if status.is_none() {
                status = child.try_wait()?;
            }
            if input && out.is_some() && err.is_some() {
                if let Some(status) = status {
                    return Ok(Response {
                        success: status.success(),
                        out: out.take().unwrap(),
                        err: err.take().unwrap(),
                    });
                }
            }
            thread::sleep(Duration::from_millis(10));
        }
    })();
    if child.try_wait().ok().flatten().is_none() {
        let _ = child.kill();
    }
    let _ = child.wait();
    // The outer EOF supervisor retains the native group leader with WNOWAIT
    // until every provider descendant is killed and reaped on all exit paths.
    outcome
}
