//! Test doubles for the injectable parts of the gate. Public so integration
//! tests can use them; nothing in the binary refers to this module.
use crate::checks::{CheckRunner, RunOutput};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;

/// Answers by exact command text and records every call with its timeout.
/// A command with no answer exits 127.
#[derive(Default)]
pub struct FakeRunner {
    answers: RefCell<HashMap<String, RunOutput>>,
    log: RefCell<Vec<(String, Duration)>>,
}

impl FakeRunner {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set(&self, command: &str, exit: i32, stdout: &str) {
        self.set_full(
            command,
            RunOutput {
                exit: Some(exit),
                stdout: stdout.to_string(),
                ..Default::default()
            },
        );
    }

    pub fn set_full(&self, command: &str, out: RunOutput) {
        self.answers.borrow_mut().insert(command.to_string(), out);
    }

    /// Commands run so far, in order.
    pub fn calls(&self) -> Vec<String> {
        self.log.borrow().iter().map(|(c, _)| c.clone()).collect()
    }

    pub fn timeouts(&self) -> Vec<Duration> {
        self.log.borrow().iter().map(|(_, t)| *t).collect()
    }

    pub fn clear_log(&self) {
        self.log.borrow_mut().clear();
    }
}

impl CheckRunner for FakeRunner {
    fn run(&self, command: &str, _cwd: &Path, timeout: Duration) -> RunOutput {
        self.log.borrow_mut().push((command.to_string(), timeout));
        self.answers
            .borrow()
            .get(command)
            .cloned()
            .unwrap_or(RunOutput {
                exit: Some(127),
                stderr: "command not found".into(),
                ..Default::default()
            })
    }
}

/// True once `pid` no longer runs. Waits up to three seconds. A zombie still
/// answers `kill(pid, 0)`, so on Linux `/proc` is consulted as well.
pub fn process_gone(pid: i32) -> bool {
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    loop {
        // SAFETY: signal 0 only probes for existence.
        let alive = unsafe { libc::kill(pid, 0) } == 0;
        if !alive {
            return true;
        }
        if let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) {
            if stat.contains(") Z") {
                return true;
            }
        }
        if std::time::Instant::now() > deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}
