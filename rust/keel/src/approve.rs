//! Human-only operations: approve, off, on, blocker close. And `restore`,
//! which anyone may run.
//!
//! The caller classification is a parameter. The binary computes it from
//! LORE's write-gate classification (`lore_core::standalone::authority`) and
//! the terminal state of stdin and stdout; tests pass it in. There is no
//! environment variable or flag that makes `require_human` succeed.
use crate::checks::{self, CheckRunner, KpiResult};
use crate::contract::{self, Contract};
use crate::scope;
use crate::state::{ApprovedStore, Db, Paths, Run};
use crate::util::Clock;
use crate::{Error, Result};
use std::path::Path;

/// Who is asking, as classified by the caller of the library.
#[derive(Debug, Clone, PartialEq)]
pub enum Caller {
    /// The write gate's `terminal` class: no agent marker in the environment.
    Human,
    /// Anything else, with the class name for the message.
    Other(String),
}

#[derive(Debug, Clone, Copy)]
pub struct Tty {
    pub stdin: bool,
    pub stdout: bool,
}

pub const NOT_HUMAN: &str = "refused: this command is for a human at a terminal";

/// The human-only rule: the caller is classified as a human terminal and both
/// stdin and stdout are terminals.
pub fn require_human(caller: &Caller, tty: &Tty) -> Result<()> {
    match caller {
        Caller::Human => {}
        Caller::Other(class) => {
            return Err(Error(format!(
                "{NOT_HUMAN} (caller class: {class}). Ask the user to run it."
            )))
        }
    }
    if !tty.stdin || !tty.stdout {
        return Err(Error(format!(
            "{NOT_HUMAN} (stdin and stdout must both be terminals). Ask the user to run it."
        )));
    }
    Ok(())
}

/// The first 8 hex digits the human types to confirm.
pub fn confirmation_prefix(sha256: &str) -> &str {
    &sha256[..sha256.len().min(8)]
}

pub struct Prepared {
    pub text: String,
    pub sha256: String,
    pub contract: Contract,
    pub warnings: Vec<String>,
}

/// Read `keel.toml`, parse and validate it. The error lists every problem.
pub fn prepare(paths: &Paths) -> Result<Prepared> {
    prepare_bytes(&read_contract(paths)?)
}

/// The bytes of `keel.toml`, read once.
pub fn read_contract(paths: &Paths) -> Result<Vec<u8>> {
    std::fs::read(paths.contract())
        .map_err(|e| Error(format!("cannot read {}: {e}", paths.contract().display())))
}

/// Parse and validate contract bytes already read.
pub fn prepare_bytes(bytes: &[u8]) -> Result<Prepared> {
    let contract = Contract::parse(bytes).map_err(Error)?;
    let problems = contract::validate(&contract);
    if !problems.is_empty() {
        return Err(Error(format!(
            "keel.toml cannot be approved:\n  - {}",
            problems.join("\n  - ")
        )));
    }
    let text = String::from_utf8_lossy(bytes).into_owned();
    Ok(Prepared {
        sha256: contract::hash(bytes),
        warnings: contract::warnings(&contract),
        text,
        contract,
    })
}

#[derive(Debug)]
pub struct Approved {
    pub approval_id: i64,
    pub sha256: String,
    pub base_commit: Option<String>,
    /// Files that differ from the base commit now, and do not count as changes
    /// while they stay as they are.
    pub uncommitted: Vec<String>,
    pub baseline: Vec<KpiResult>,
    pub run: Run,
    pub warnings: Vec<String>,
}

/// Approve the current `keel.toml`.
///
/// Stores the full text and its SHA-256 and the git base commit in the
/// approved store, takes the baseline KPI samples (n = 0), and opens a new
/// budget window that keeps the cumulative block count. `typed` is what the
/// human typed: the first 8 hex digits of the contract hash.
pub fn approve(
    paths: &Paths,
    caller: &Caller,
    tty: &Tty,
    typed: &str,
    clock: &dyn Clock,
    runner: &dyn CheckRunner,
) -> Result<Approved> {
    approve_bytes(
        paths,
        caller,
        tty,
        typed,
        clock,
        runner,
        &read_contract(paths)?,
    )
}

/// Approve the given contract bytes: the ones the human was shown.
pub fn approve_bytes(
    paths: &Paths,
    caller: &Caller,
    tty: &Tty,
    typed: &str,
    clock: &dyn Clock,
    runner: &dyn CheckRunner,
    bytes: &[u8],
) -> Result<Approved> {
    require_human(caller, tty)?;
    let prepared = prepare_bytes(bytes)?;
    if !typed
        .trim()
        .eq_ignore_ascii_case(confirmation_prefix(&prepared.sha256))
    {
        return Err(Error(format!(
            "confirmation does not match: type the first 8 hex digits of the contract hash ({})",
            confirmation_prefix(&prepared.sha256)
        )));
    }
    let now = clock.now();
    let base_commit = scope::base_commit(&paths.root);
    let mut warnings = prepared.warnings.clone();
    if base_commit.is_none() {
        warnings.push(
            "not a git repository: scope is checked from Write and Edit events only".to_string(),
        );
    }
    if scope::git_ignores(&paths.root, ".keel/keel.db") == Some(false) {
        warnings.push("`.keel/` is not git-ignored: add it to .gitignore".to_string());
    }

    // The baseline runs the KPI commands the human has just reviewed.
    let baseline = checks::measure_all_kpis(runner, &paths.root, &prepared.contract);
    for k in baseline.iter().filter(|k| k.value.is_none()) {
        warnings.push(format!(
            "KPI {} could not be measured at baseline: {}",
            k.id,
            k.error.as_deref().unwrap_or("no value")
        ));
    }

    // After the baseline, which can leave build results behind.
    let uncommitted = scope::uncommitted(&paths.root, base_commit.as_deref());
    let store = ApprovedStore::open(paths, crate::gate::BUSY_MS)?;
    let approval_id = store.insert(
        now,
        &paths.root,
        &prepared.sha256,
        &prepared.text,
        base_commit.as_deref(),
        &uncommitted,
        "human-terminal",
    )?;
    let mut db = Db::open(paths, crate::gate::BUSY_MS)?;
    let run = db.open_window(approval_id, &prepared.sha256, now)?;
    db.record_baseline(&run, now, &baseline)?;
    for s in db.steps()? {
        if s.is_open() {
            for sp in &s.specs {
                if !prepared.contract.spec.iter().any(|x| &x.id == sp) {
                    warnings.push(format!(
                        "step {} links {sp}, which is not in the new contract: relink or drop it",
                        s.id
                    ));
                }
            }
        }
    }
    Ok(Approved {
        approval_id,
        sha256: prepared.sha256,
        base_commit,
        uncommitted: uncommitted.into_keys().collect(),
        baseline,
        run,
        warnings,
    })
}

/// `keel off` / `keel on`. Stored outside the repository, with the approval.
pub fn set_switch(paths: &Paths, caller: &Caller, tty: &Tty, off: bool) -> Result<()> {
    require_human(caller, tty)?;
    let store = ApprovedStore::open_existing(paths, crate::gate::BUSY_MS)?
        .ok_or_else(|| Error("nothing is approved for this project".into()))?;
    store.set_off(off)
}

/// `keel blocker close`: only a human closes a blocker.
pub fn close_blocker(
    paths: &Paths,
    caller: &Caller,
    tty: &Tty,
    id: i64,
    note: &str,
    clock: &dyn Clock,
) -> Result<()> {
    require_human(caller, tty)?;
    let db = Db::open_existing(paths, crate::gate::BUSY_MS)?
        .ok_or_else(|| Error("no Keel state in this project".into()))?;
    if db.close_blocker(id, clock.now(), &crate::util::scrub_cut(note, 500))? {
        Ok(())
    } else {
        Err(Error(format!("no open blocker #{id}")))
    }
}

/// Rewrite `keel.toml` from the approved snapshot. Anyone may run it: it can
/// only put back what a human approved. The write is a temp file plus rename,
/// so it also replaces a file the agent made unreadable.
pub fn restore(paths: &Paths) -> Result<String> {
    let store = ApprovedStore::open_existing(paths, crate::gate::BUSY_MS)?
        .ok_or_else(|| Error("nothing is approved for this project".into()))?;
    let approval = store
        .latest()?
        .ok_or_else(|| Error("nothing is approved for this project".into()))?;
    write_atomic(&paths.contract(), approval.contract.as_bytes())?;
    Ok(approval.sha256)
}

pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let tmp = dir.join(format!(".keel-write-{}.tmp", std::process::id()));
    std::fs::write(&tmp, bytes)?;
    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e.into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_human_terminal_passes() {
        let tty = Tty {
            stdin: true,
            stdout: true,
        };
        assert!(require_human(&Caller::Human, &tty).is_ok());
        let e = require_human(&Caller::Other("interactive".into()), &tty).unwrap_err();
        assert!(e.0.contains("interactive"));
        assert!(require_human(
            &Caller::Human,
            &Tty {
                stdin: false,
                stdout: true
            }
        )
        .is_err());
        assert!(require_human(
            &Caller::Human,
            &Tty {
                stdin: true,
                stdout: false
            }
        )
        .is_err());
    }

    #[test]
    fn confirmation_is_the_first_eight_digits() {
        assert_eq!(confirmation_prefix("0123456789abcdef"), "01234567");
    }
}
