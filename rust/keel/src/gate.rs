//! The Stop gate: a fixed ladder, first match wins.
//!
//! | # | Rule | Verdict | Effect |
//! |---|------|---------|--------|
//! | 0 | Any internal error | `error` | allow |
//! | 1 | No approval, `KEEL=0`, `keel off` | `inactive` | allow |
//! | 1a | The run is already `done` | `done` | allow |
//! | 1b | `background_tasks` in flight | `waiting` | allow, not counted |
//! | 2 | `keel.toml` hash differs from the approval | `tamper` | block, counted |
//! | 3 | Open blocker, question, permission denial | `handoff` | allow |
//! | 4 | `max_blocks`, `max_minutes`, `max_no_progress` | `budget` | allow |
//! | 5 | Everything met | `pass` | allow, run marked done |
//! | 6 | Otherwise | `unmet` | block, counted |
//!
//! `decide` takes the clock and the command runner as parameters and never
//! reads the environment, so every rung can be exercised in a unit test.
use crate::checks::tail_chars;
use crate::checks::{self, CheckRunner, EvalCtx, Evaluation};
use crate::contract::{self, Contract};
use crate::report::{self, BudgetView};
use crate::state::{self, Approval, ApprovedStore, Db, Paths, Recording, Run};
use crate::util::{scrub_text, Clock};
use crate::{Error, Result};
use std::time::Duration;

/// Busy timeout for the gate and the user commands.
pub const BUSY_MS: u64 = 5000;
/// Wall-clock allowance for all commands of one evaluation, inside the 180 s
/// hook timeout. Commands that would start after it count as unmet.
pub const DEFAULT_EVAL_BUDGET: Duration = Duration::from_secs(150);
/// Characters of the agent's last message kept on the iteration row.
pub const MESSAGE_CHARS: usize = 2000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Error,
    Inactive,
    Done,
    Waiting,
    Tamper,
    Handoff,
    Budget,
    Pass,
    Unmet,
}

impl Verdict {
    pub fn as_str(self) -> &'static str {
        match self {
            Verdict::Error => "error",
            Verdict::Inactive => "inactive",
            Verdict::Done => "done",
            Verdict::Waiting => "waiting",
            Verdict::Tamper => "tamper",
            Verdict::Handoff => "handoff",
            Verdict::Budget => "budget",
            Verdict::Pass => "pass",
            Verdict::Unmet => "unmet",
        }
    }
    pub fn blocks(self) -> bool {
        matches!(self, Verdict::Tamper | Verdict::Unmet)
    }
}

#[derive(Debug, Clone, Default)]
pub struct StopInput {
    pub last_message: Option<String>,
    pub background_tasks: bool,
    pub session_id: String,
}

pub struct GateCtx<'a> {
    pub paths: &'a Paths,
    /// `KEEL=0` in the environment.
    pub disabled: bool,
    pub clock: &'a dyn Clock,
    pub runner: &'a dyn CheckRunner,
    pub eval_budget: Duration,
}

#[derive(Debug, Clone)]
pub struct Decision {
    pub verdict: Verdict,
    /// The block reason; `Some` exactly when the verdict blocks.
    pub reason: Option<String>,
    /// One line for the stop log and `keel status`.
    pub detail: String,
}

impl Decision {
    fn allow(verdict: Verdict, detail: impl Into<String>) -> Self {
        Decision {
            verdict,
            reason: None,
            detail: detail.into(),
        }
    }
    fn block(verdict: Verdict, reason: String, detail: impl Into<String>) -> Self {
        Decision {
            verdict,
            reason: Some(reason),
            detail: detail.into(),
        }
    }
}

/// The last non-empty line of `message` ends in `?` (ignoring closing
/// markdown and quote characters). A heuristic, labelled as one in the docs.
pub fn is_question(message: &str) -> bool {
    message
        .lines()
        .rev()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .map(|l| {
            let l = l.trim_end_matches(['*', '_', '"', '\'', '`', ')', ' ']);
            l.ends_with('?') || l.ends_with('\u{ff1f}')
        })
        .unwrap_or(false)
}

/// Matches the error text of a failed tool call that was refused.
pub fn is_denial(error: &str) -> bool {
    let e = error.to_lowercase();
    ["permission", "denied", "not allowed", "policy"]
        .iter()
        .any(|w| e.contains(w))
}

pub fn budget_view(run: &Run, c: &Contract, now: i64) -> BudgetView {
    let minutes = run
        .first_block_at
        .map(|t| ((now - t).max(0) / 60) as u32)
        .unwrap_or(0);
    BudgetView {
        blocks: run.window_blocks,
        max_blocks: c.budget.max_blocks,
        minutes,
        max_minutes: c.budget.max_minutes,
        no_progress: run.no_progress,
        max_no_progress: c.budget.max_no_progress,
    }
}

/// The result of comparing `keel.toml` with the approved snapshot.
pub enum Integrity {
    /// The file bytes hash to the approved value; `Contract` is parsed from
    /// those same bytes.
    Match(Contract),
    /// Different, missing or unreadable. `Some(sha)` when it was readable.
    Mismatch(Option<String>),
}

/// Read `keel.toml` once, hash it, and parse that same buffer.
pub fn verify_contract(paths: &Paths, approval: &Approval) -> Result<Integrity> {
    let bytes = match std::fs::read(paths.contract()) {
        Ok(b) => b,
        Err(_) => return Ok(Integrity::Mismatch(None)),
    };
    let sha = contract::hash(&bytes);
    if sha != approval.sha256 {
        return Ok(Integrity::Mismatch(Some(sha)));
    }
    Ok(Integrity::Match(Contract::parse(&bytes).map_err(Error)?))
}

fn open_run(db: &Db, approval: &Approval, now: i64) -> Result<Run> {
    match db.current_run()? {
        Some(r) if r.approval_id == approval.id => Ok(r),
        _ => db.open_window(approval.id, &approval.sha256, now),
    }
}

pub fn decide(ctx: &GateCtx, input: &StopInput) -> Decision {
    match inner(ctx, input) {
        Ok(d) => d,
        Err(e) => Decision::allow(Verdict::Error, e.0),
    }
}

fn inner(ctx: &GateCtx, input: &StopInput) -> Result<Decision> {
    let now = ctx.clock.now();

    // Rule 1: inactive. Nothing is created for a project that is not gated.
    if ctx.disabled {
        return Ok(Decision::allow(Verdict::Inactive, "KEEL=0"));
    }
    let Some(store) = ApprovedStore::open_existing(ctx.paths, BUSY_MS)? else {
        return Ok(Decision::allow(Verdict::Inactive, "no approved contract"));
    };
    let Some(approval) = store.latest()? else {
        return Ok(Decision::allow(Verdict::Inactive, "no approved contract"));
    };
    if store.is_off()? {
        return Ok(Decision::allow(Verdict::Inactive, "keel off"));
    }
    let mut db = Db::open(ctx.paths, BUSY_MS)?;
    let run = open_run(&db, &approval, now)?;

    // Rule 1a: a passed run stays passed until the next approval.
    if run.status == "done" {
        db.log_stop(now, run.iteration, "done", "")?;
        return Ok(Decision::allow(Verdict::Done, "the run already passed"));
    }
    // Rule 1b: work is still in flight; its completion starts a new turn.
    if input.background_tasks {
        db.log_stop(now, run.iteration, "waiting", "background tasks in flight")?;
        return Ok(Decision::allow(
            Verdict::Waiting,
            "background tasks in flight",
        ));
    }

    // Rule 2: the hash check, before any command of the contract can run.
    let contract = match verify_contract(ctx.paths, &approval)? {
        Integrity::Match(c) => c,
        Integrity::Mismatch(now_sha) => {
            // The budget limits are in the file that cannot be trusted, so the
            // approved copy supplies them.
            let approved = state::parse_approved(&approval)?;
            let run = db.update_run(run.id, |run| {
                count_block(run, now);
                run.last_verdict = Some("tamper".into());
            })?;
            let view = budget_view(&run, &approved, now);
            let reason = report::render_tamper(&approval.sha256, now_sha.as_deref(), &view);
            let detail = if now_sha.is_some() {
                "keel.toml differs from the approved contract"
            } else {
                "keel.toml is missing or unreadable"
            };
            db.log_stop(now, run.iteration, "tamper", detail)?;
            return Ok(Decision::block(Verdict::Tamper, reason, detail));
        }
    };

    // Rule 3: the human acts next.
    let watermark = db.max_event_id()?;
    let handoff = handoff_reason(&db, run.event_watermark.min(watermark), input)?;
    if let Some(why) = handoff {
        db.update_run(run.id, |run| {
            run.event_watermark = watermark;
            run.last_verdict = Some("handoff".into());
        })?;
        db.log_stop(now, run.iteration, "handoff", &why)?;
        return Ok(Decision::allow(Verdict::Handoff, why));
    }

    // Rule 4: budgets. The report comes from the last stored evaluation, so
    // the stop is not delayed by another round of commands.
    if let Some(which) = budget_hit(&run, &contract, now) {
        let unmet = match db.last_iteration_report(run.id)? {
            Some((n, _, report)) if !report.is_empty() => {
                format!("last evaluation (iteration {n}): {report}")
            }
            _ => "no evaluation yet".to_string(),
        };
        let detail = format!("{which}; {unmet}");
        db.update_run(run.id, |run| {
            run.event_watermark = watermark;
            run.last_verdict = Some("budget".into());
        })?;
        db.log_stop(now, run.iteration, "budget", &detail)?;
        return Ok(Decision::allow(Verdict::Budget, detail));
    }

    // Rules 5 and 6: this is one more iteration.
    let steps = db.steps()?;
    let prior = db.kpi_history(run.id)?;
    let event_paths = db.written_paths_since(run.opened_at)?;
    let ev = checks::evaluate(&EvalCtx {
        root: &ctx.paths.root,
        contract: &contract,
        base_commit: approval.base_commit.as_deref(),
        uncommitted: &approval.uncommitted,
        runner: ctx.runner,
        budget: ctx.eval_budget,
        prior: &prior,
        steps: &steps,
        event_paths: &event_paths,
    });
    let signals = signals_json(&db, &ev, run.iteration + 1)?;
    let message = input
        .last_message
        .as_deref()
        .map(|m| tail_chars(&scrub_text(m), MESSAGE_CHARS));

    if ev.all_met() {
        let plural = |n: usize, word: &str| format!("{n} {word}{}", if n == 1 { "" } else { "s" });
        let summary = format!(
            "{} met, {} pass",
            plural(ev.kpis.len(), "KPI"),
            plural(ev.specs.len(), "spec")
        );
        let run = db.record_evaluation(&Recording {
            run: run.id,
            manual: false,
            ts: now,
            verdict: "pass",
            last_message: message.as_deref(),
            signals: &signals,
            report: &summary,
            evaluation: &ev,
            update: Some(&|run| {
                run.iteration += 1;
                run.event_watermark = watermark;
                run.status = "done".into();
                run.last_verdict = Some("pass".into());
                run.last_fp = Some(ev.fingerprint.clone());
            }),
        })?;
        db.log_stop(now, run.iteration, "pass", &summary)?;
        return Ok(Decision::allow(Verdict::Pass, summary));
    }

    let summary = report::render_unmet_summary(&ev);
    let run = db.record_evaluation(&Recording {
        run: run.id,
        manual: false,
        ts: now,
        verdict: "unmet",
        last_message: message.as_deref(),
        signals: &signals,
        report: &summary,
        evaluation: &ev,
        update: Some(&|run| {
            run.iteration += 1;
            count_block(run, now);
            run.event_watermark = watermark;
            run.no_progress = if run.last_fp.as_deref() == Some(ev.fingerprint.as_str()) {
                run.no_progress + 1
            } else {
                0
            };
            run.last_fp = Some(ev.fingerprint.clone());
            run.last_verdict = Some("unmet".into());
        }),
    })?;
    if run.status == "done" {
        db.log_stop(now, run.iteration, "done", "")?;
        return Ok(Decision::allow(Verdict::Done, "the run passed meanwhile"));
    }
    db.log_stop(now, run.iteration, "unmet", &summary)?;
    let view = budget_view(&run, &contract, now);
    let reason = report::render_unmet(&ev, run.iteration, &view);
    Ok(Decision::block(Verdict::Unmet, reason, summary))
}

fn count_block(run: &mut Run, now: i64) {
    run.window_blocks += 1;
    run.total_blocks += 1;
    run.first_block_at.get_or_insert(now);
}

fn handoff_reason(db: &Db, since: i64, input: &StopInput) -> Result<Option<String>> {
    if let Some(b) = db.blockers(true)?.first() {
        return Ok(Some(format!(
            "open {} #{}: {}",
            b.kind,
            b.id,
            crate::util::cut_chars(&b.text, 200)
        )));
    }
    if let Some(m) = &input.last_message {
        if is_question(m) {
            return Ok(Some(
                "the last message ends with a question to the human (heuristic)".into(),
            ));
        }
    }
    if let Some((_, tool, err)) = db.denied_since(since)?.first() {
        return Ok(Some(format!(
            "a {tool} call was refused: {}",
            crate::util::cut_chars(err, 160)
        )));
    }
    Ok(None)
}

fn budget_hit(run: &Run, c: &Contract, now: i64) -> Option<String> {
    let b = &c.budget;
    if run.window_blocks >= b.max_blocks {
        return Some(format!(
            "max_blocks reached ({} of {})",
            run.window_blocks, b.max_blocks
        ));
    }
    if let Some(t) = run.first_block_at {
        let minutes = (now - t).max(0) / 60;
        if minutes >= i64::from(b.max_minutes) {
            return Some(format!(
                "max_minutes reached ({minutes} of {})",
                b.max_minutes
            ));
        }
    }
    if run.no_progress >= b.max_no_progress {
        return Some(format!(
            "max_no_progress reached ({} of {})",
            run.no_progress, b.max_no_progress
        ));
    }
    None
}

/// The per-iteration alignment signals, stored as JSON.
fn signals_json(db: &Db, ev: &Evaluation, n: u32) -> Result<String> {
    let wrong_way: Vec<&str> = ev
        .kpis
        .iter()
        .filter(|k| match (k.prev, k.value, contract::Op::parse(&k.op)) {
            (Some(p), Some(v), Some(op)) => op.goodness(v, k.target) < op.goodness(p, k.target),
            _ => false,
        })
        .map(|k| k.id.as_str())
        .collect();
    Ok(serde_json::json!({
        "scope_violations": ev.scope.violations,
        "undeclared_files": ev.undeclared,
        "kpi_moved_wrong_way": wrong_way,
        "uncovered_specs": ev.uncovered,
        "amendments_this_iteration": db.amendments_in_iteration(n.saturating_sub(1))?,
        "git": ev.git_ok,
    })
    .to_string())
}

// ------------------------------------------------------------ keel check

pub struct CheckOutcome {
    pub evaluation: Evaluation,
    pub run: Run,
    pub contract: Contract,
}

/// `keel check`: the same evaluation as a Stop, without counting toward the
/// budget. Its KPI samples are flagged manual. The hash check applies here
/// too: a contract that differs from the approval is never executed.
pub fn manual_check(
    paths: &Paths,
    clock: &dyn Clock,
    runner: &dyn CheckRunner,
    eval_budget: Duration,
) -> Result<CheckOutcome> {
    let now = clock.now();
    let store = ApprovedStore::open_existing(paths, BUSY_MS)?.ok_or_else(|| {
        Error("no approved contract: run `keel review`, then a human runs `keel approve`".into())
    })?;
    let approval = store
        .latest()?
        .ok_or_else(|| Error("no approved contract".into()))?;
    let contract =
        match verify_contract(paths, &approval)? {
            Integrity::Match(c) => c,
            Integrity::Mismatch(_) => return Err(Error(
                "keel.toml differs from the approved contract; nothing was run. Use `keel restore`"
                    .into(),
            )),
        };
    let mut db = Db::open(paths, BUSY_MS)?;
    let run = open_run(&db, &approval, now)?;
    let steps = db.steps()?;
    let prior = db.kpi_history(run.id)?;
    let event_paths = db.written_paths_since(run.opened_at)?;
    let ev = checks::evaluate(&EvalCtx {
        root: &paths.root,
        contract: &contract,
        base_commit: approval.base_commit.as_deref(),
        uncommitted: &approval.uncommitted,
        runner,
        budget: eval_budget,
        prior: &prior,
        steps: &steps,
        event_paths: &event_paths,
    });
    let summary = if ev.all_met() {
        "everything met".to_string()
    } else {
        report::render_unmet_summary(&ev)
    };
    let signals = signals_json(&db, &ev, run.iteration + 1)?;
    let run = db.record_evaluation(&Recording {
        run: run.id,
        manual: true,
        ts: now,
        verdict: "manual",
        last_message: None,
        signals: &signals,
        report: &summary,
        evaluation: &ev,
        update: None,
    })?;
    Ok(CheckOutcome {
        evaluation: ev,
        run,
        contract,
    })
}
