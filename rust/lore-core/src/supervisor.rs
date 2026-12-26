//! Standalone paid work owns a retained process group and orphan reaper.
//! The retained worker PID prevents process-group reuse during cleanup.
use crate::{Error, Result};
use std::{
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};
static CANCELLED: AtomicBool = AtomicBool::new(false);
extern "C" fn cancel(_: libc::c_int) {
    CANCELLED.store(true, Ordering::Relaxed);
}
extern "C" fn worker_parent_lost(_: libc::c_int) {
    unsafe {
        libc::kill(-libc::getpgrp(), libc::SIGKILL);
    }
}
/// Commands whose provider work ends with them. No hook is one: it hands its
/// review to a detached job, which is supervised itself.
pub fn required(args: &[String]) -> bool {
    matches!(
        args.first().map(String::as_str),
        Some("review" | "backfill" | "dream")
    ) || args.first().is_some_and(|a| a == "sync")
        && args
            .get(1)
            .is_some_and(|a| matches!(a.as_str(), "pull" | "push" | "bootstrap"))
        || args.first().is_some_and(|a| a == "graph") && args.get(1).is_some_and(|a| a == "derive")
}
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub fn enter_worker() -> Result<bool> {
    let Some(raw) = std::env::var_os("LORE_NATIVE_SUPERVISOR_PID") else {
        return Ok(false);
    };
    let pid = raw
        .to_str()
        .and_then(|s| s.parse::<i32>().ok())
        .ok_or(Error::Untrusted)?;
    if unsafe { libc::getppid() } != pid || unsafe { libc::getpgrp() } != unsafe { libc::getpid() }
    {
        return Err(Error::Untrusted);
    }
    unsafe {
        libc::signal(
            libc::SIGTERM,
            worker_parent_lost as *const () as libc::sighandler_t,
        );
        libc::signal(
            libc::SIGINT,
            worker_parent_lost as *const () as libc::sighandler_t,
        );
        libc::signal(
            libc::SIGHUP,
            worker_parent_lost as *const () as libc::sighandler_t,
        );
    }
    #[cfg(target_os = "linux")]
    if unsafe { libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM) } != 0 {
        return Err(Error::Untrusted);
    }
    #[cfg(target_os = "macos")]
    watch_parent(pid);
    if unsafe { libc::getppid() } != pid {
        unsafe {
            libc::kill(-libc::getpgrp(), libc::SIGKILL);
        }
    }
    std::env::remove_var("LORE_NATIVE_SUPERVISOR_PID");
    Ok(true)
}
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub fn run(args: &[String]) -> Result<i32> {
    use std::os::unix::process::CommandExt;
    unsafe {
        libc::signal(libc::SIGTERM, cancel as *const () as libc::sighandler_t);
        libc::signal(libc::SIGINT, cancel as *const () as libc::sighandler_t);
        libc::signal(libc::SIGHUP, cancel as *const () as libc::sighandler_t);
    }
    let session_end = std::env::var("LORE_NATIVE_BACKGROUND_REVIEW").is_ok_and(|v| v == "session-end");
    let background = session_end || std::env::var("LORE_NATIVE_BACKGROUND_REVIEW").is_ok_and(|v| v == "1");
    let pull = std::env::var("LORE_NATIVE_BACKGROUND_PULL").is_ok_and(|v| v == "1");
    // One push at a time: the one that runs also sends what is logged meanwhile.
    let push = std::env::var("LORE_NATIVE_BACKGROUND_PUSH").is_ok_and(|v| v == "1");
    let background_slot = if background || pull || push {
        let cfg = crate::config::Config::from_env(Duration::from_secs(3))?;
        // A final review can wait for the same capacity used by mid-session
        // reviews, without holding open the Claude Code shutdown path.
        let deadline = Instant::now() + Duration::from_secs(305);
        let lock = 'wait: loop {
            for slot in 0..if background { 4 } else { 1 } {
                let name = if background { "review" } else if pull { "pull" } else { "push" };
                let path = cfg.root.join(".native-jobs").join(format!("{name}-{slot}"));
                match crate::files::Locks::acquire(&cfg.root, &[path], Duration::from_millis(1)) {
                    Ok(lock) => break 'wait lock,
                    Err(Error::Timeout) => (),
                    Err(error) => return Err(error),
                }
            }
            if !session_end || CANCELLED.load(Ordering::Relaxed) || Instant::now() >= deadline {
                if session_end {
                    crate::standalone_hooks::note_review(&cfg, None, &Err(Error::Timeout));
                }
                return Err(Error::Timeout);
            }
            std::thread::sleep(Duration::from_millis(100));
        };
        Some(lock)
    } else {
        None
    };
    #[cfg(target_os = "linux")]
    if unsafe { libc::prctl(libc::PR_SET_CHILD_SUBREAPER, 1) } != 0 {
        return Err(Error::Untrusted);
    }
    let parent = unsafe { libc::getpid() };
    let mut command = Command::new(std::env::current_exe()?);
    command
        .args(args)
        .env("LORE_NATIVE_SUPERVISOR_PID", parent.to_string())
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit());
    unsafe {
        command.pre_exec(move || {
            if libc::setpgid(0, 0) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            #[cfg(target_os = "linux")]
            if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            if libc::getppid() != parent {
                return Err(std::io::Error::other("supervisor exited"));
            }
            Ok(())
        });
    }
    let mut child = command.spawn()?;
    let pid = child.id() as libc::pid_t;
    let deadline = Instant::now() + Duration::from_secs(3600);
    let mut cancelled = false;
    let observation = (|| -> Result<()> {
        loop {
            let mut info = unsafe { std::mem::zeroed::<libc::siginfo_t>() };
            let result = unsafe {
                libc::waitid(
                    libc::P_PID,
                    pid as libc::id_t,
                    &mut info,
                    libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
                )
            };
            if result != 0 {
                return Err(Error::Unavailable);
            }
            if unsafe { info.si_pid() } == pid {
                return Ok(());
            }
            if CANCELLED.load(Ordering::Relaxed) || Instant::now() >= deadline {
                cancelled = true;
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    })();
    // Kill before reaping the group leader, even after normal completion.
    unsafe {
        libc::kill(-pid, libc::SIGKILL);
    }
    let status = child.wait();
    // Subreaper ownership admits escaped provider grandchildren too. Reparented
    // children are our children, so none can be an unrelated reused PID.
    // shortcut: macOS has no subreaper or /proc, so a grandchild that left the
    // process group is not reaped; upgrade with kqueue process tracking if needed.
    let children = std::path::PathBuf::from(format!("/proc/{parent}/task/{parent}/children"));
    let cleanup_deadline = Instant::now() + Duration::from_secs(3);
    loop {
        let raw = std::fs::read_to_string(&children).unwrap_or_default();
        let ids = raw
            .split_whitespace()
            .filter_map(|s| s.parse::<libc::pid_t>().ok())
            .take(4096)
            .collect::<Vec<_>>();
        if ids.is_empty() {
            break;
        }
        for id in ids {
            unsafe {
                libc::kill(id, libc::SIGKILL);
            }
            let mut st = 0;
            unsafe {
                libc::waitpid(id, &mut st, libc::WNOHANG);
            }
        }
        if Instant::now() >= cleanup_deadline {
            return Err(Error::MayHaveApplied);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    observation?;
    if cancelled {
        return Err(Error::MayHaveApplied);
    }
    let code = status?.code().unwrap_or(1);
    if background {
        // Whatever became of the review: memory written in the session waits too.
        drop(background_slot);
        let _ = crate::config::Config::from_env(Duration::from_secs(3))
            .and_then(|cfg| crate::standalone_hooks::push_after_review(&cfg));
    }
    Ok(code)
}
#[cfg(target_os = "macos")]
fn watch_parent(parent: libc::pid_t) {
    const PARENT_POLL: Duration = Duration::from_millis(100);
    std::thread::spawn(move || loop {
        if unsafe { libc::getppid() } != parent {
            worker_parent_lost(libc::SIGTERM);
        }
        std::thread::sleep(PARENT_POLL);
    });
}
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub fn enter_worker() -> Result<bool> {
    Ok(false)
}
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub fn run(_args: &[String]) -> Result<i32> {
    Err(Error::Unsupported)
}
