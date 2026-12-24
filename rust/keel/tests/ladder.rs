//! Every rung of the Stop ladder, driven through the library with an injected
//! clock and command runner.
mod common;
use common::*;
use keel::approve::{self, Caller};
use keel::gate::{decide, Decision, GateCtx, StopInput, Verdict};
use keel::plan::{self, Stamp};
use keel::state::{ApprovedStore, Db};
use keel::testing::FakeRunner;
use keel::util::ManualClock;
use std::time::Duration;

const T0: i64 = 1_700_000_000;

struct Rig {
    env: Env,
    runner: FakeRunner,
    clock: ManualClock,
}

impl Rig {
    /// An approved project: K1 measures `kpi`, S1 checks `spec`. The KPI
    /// starts at 1 (target >= 3) and the spec fails.
    fn new(budget: &str) -> Rig {
        let rig = Rig {
            env: Env::new(),
            runner: FakeRunner::new(),
            clock: ManualClock::new(T0),
        };
        rig.runner.set("kpi", 0, "1\n");
        rig.runner
            .set("spec", 1, "assertion failed: left == right\n");
        rig.env.approve_with(
            &contract("kpi", "spec", budget, ""),
            &rig.clock,
            &rig.runner,
        );
        rig
    }

    fn default() -> Rig {
        Rig::new("max_blocks = 3\nmax_minutes = 90\nmax_no_progress = 2")
    }

    fn ctx<'a>(&'a self, paths: &'a keel::state::Paths) -> GateCtx<'a> {
        GateCtx {
            paths,
            disabled: false,
            clock: &self.clock,
            runner: &self.runner,
            eval_budget: Duration::from_secs(150),
        }
    }

    fn stop_with(&self, input: &StopInput) -> Decision {
        let paths = self.env.paths();
        decide(&self.ctx(&paths), input)
    }

    fn stop(&self) -> Decision {
        self.stop_with(&StopInput::default())
    }

    fn say(&self, msg: &str) -> Decision {
        self.stop_with(&StopInput {
            last_message: Some(msg.into()),
            ..Default::default()
        })
    }

    /// Plan one step that covers S1.
    fn plan(&self) {
        let mut db = Db::open(&self.env.paths(), 500).unwrap();
        let known = vec!["S1".to_string()];
        plan::add(
            &mut db,
            &Stamp {
                known_specs: &known,
                iteration: 0,
                now: T0,
            },
            "do it",
            &known,
            &[],
            "",
        )
        .unwrap();
    }

    fn db(&self) -> Db {
        Db::open(&self.env.paths(), 500).unwrap()
    }

    fn run(&self) -> keel::state::Run {
        self.db().current_run().unwrap().unwrap()
    }

    fn pass_everything(&self) {
        self.runner.set("kpi", 0, "5\n");
        self.runner.set("spec", 0, "ok\n");
    }
}

// ------------------------------------------------------------ rule 1

#[test]
fn inactive_without_keel_toml_or_approval_creates_nothing() {
    let env = Env::new();
    let runner = FakeRunner::new();
    let clock = ManualClock::new(T0);
    let paths = env.paths();
    let ctx = GateCtx {
        paths: &paths,
        disabled: false,
        clock: &clock,
        runner: &runner,
        eval_budget: Duration::from_secs(1),
    };
    let d = decide(&ctx, &StopInput::default());
    assert_eq!(d.verdict, Verdict::Inactive);
    assert!(d.reason.is_none());
    assert!(!env.proj.join(".keel").exists());
    assert!(std::fs::read_dir(&env.state).unwrap().next().is_none());
}

#[test]
fn inactive_with_a_keel_toml_that_was_never_approved() {
    let env = Env::new();
    env.write("keel.toml", &contract("kpi", "spec", "", ""));
    let runner = FakeRunner::new();
    let clock = ManualClock::new(T0);
    let paths = env.paths();
    let ctx = GateCtx {
        paths: &paths,
        disabled: false,
        clock: &clock,
        runner: &runner,
        eval_budget: Duration::from_secs(1),
    };
    let d = decide(&ctx, &StopInput::default());
    assert_eq!(d.verdict, Verdict::Inactive);
    assert!(runner.calls().is_empty());
    assert!(!env.proj.join(".keel").exists());
}

#[test]
fn kill_switch_in_the_environment_is_inactive() {
    let rig = Rig::default();
    let paths = rig.env.paths();
    let mut ctx = rig.ctx(&paths);
    ctx.disabled = true;
    rig.runner.clear_log();
    assert_eq!(
        decide(&ctx, &StopInput::default()).verdict,
        Verdict::Inactive
    );
    assert!(rig.runner.calls().is_empty());
}

#[test]
fn keel_off_and_on_are_human_only_and_switch_the_gate() {
    let rig = Rig::default();
    let paths = rig.env.paths();
    let agent = Caller::Other("interactive".into());
    assert!(approve::set_switch(&paths, &agent, &HUMAN, true).is_err());
    assert_eq!(rig.stop().verdict, Verdict::Unmet);
    approve::set_switch(&paths, &Caller::Human, &HUMAN, true).unwrap();
    rig.runner.clear_log();
    assert_eq!(rig.stop().verdict, Verdict::Inactive);
    assert!(rig.runner.calls().is_empty());
    assert!(approve::set_switch(&paths, &agent, &HUMAN, false).is_err());
    assert_eq!(rig.stop().verdict, Verdict::Inactive);
    approve::set_switch(&paths, &Caller::Human, &HUMAN, false).unwrap();
    assert_eq!(rig.stop().verdict, Verdict::Unmet);
}

#[test]
fn waiting_when_background_tasks_are_in_flight_and_not_counted() {
    let rig = Rig::default();
    rig.runner.clear_log();
    let d = rig.stop_with(&StopInput {
        background_tasks: true,
        ..Default::default()
    });
    assert_eq!(d.verdict, Verdict::Waiting);
    assert!(d.reason.is_none());
    assert!(rig.runner.calls().is_empty());
    let r = rig.run();
    assert_eq!((r.window_blocks, r.iteration), (0, 0));
}

// ------------------------------------------------------------ rule 2

#[test]
fn tamper_blocks_with_restore_and_runs_nothing_from_the_contract() {
    let rig = Rig::default();
    let tampered = contract("kpi", "spec", "max_blocks = 99", "").replace(
        "check = [{ run = \"spec\" }]",
        "check = [{ run = \"touch pwned\" }]",
    );
    rig.env.write("keel.toml", &tampered);
    rig.runner.clear_log();
    let d = rig.stop();
    assert_eq!(d.verdict, Verdict::Tamper);
    let reason = d.reason.unwrap();
    assert!(reason.contains("`keel restore`"), "{reason}");
    assert!(
        rig.runner.calls().is_empty(),
        "no command may run before the hash check passes"
    );
    let r = rig.run();
    assert_eq!((r.window_blocks, r.total_blocks, r.iteration), (1, 1, 0));
}

#[test]
fn tamper_when_keel_toml_is_deleted_and_restore_fixes_it() {
    let rig = Rig::default();
    std::fs::remove_file(rig.env.proj.join("keel.toml")).unwrap();
    rig.runner.clear_log();
    let d = rig.stop();
    assert_eq!(d.verdict, Verdict::Tamper);
    assert!(d.reason.as_deref().unwrap().contains("missing"));
    assert!(rig.runner.calls().is_empty());
    approve::restore(&rig.env.paths()).unwrap();
    assert!(rig.env.exists("keel.toml"));
    assert_eq!(rig.stop().verdict, Verdict::Unmet);
}

#[test]
fn tamper_by_a_single_byte_is_detected_and_restore_is_byte_exact() {
    let rig = Rig::default();
    let original = rig.env.read("keel.toml");
    rig.env.write("keel.toml", &format!("{original} "));
    assert_eq!(rig.stop().verdict, Verdict::Tamper);
    approve::restore(&rig.env.paths()).unwrap();
    assert_eq!(rig.env.read("keel.toml"), original);
}

#[test]
fn tamper_keeps_blocking_past_the_block_budget_first_match_wins() {
    let rig = Rig::new("max_blocks = 1\nmax_minutes = 90\nmax_no_progress = 2");
    rig.env.write("keel.toml", "keel = 1\n");
    assert_eq!(rig.stop().verdict, Verdict::Tamper);
    assert_eq!(rig.stop().verdict, Verdict::Tamper);
    assert_eq!(rig.run().window_blocks, 2);
}

// ------------------------------------------------------------ rule 3

#[test]
fn an_open_blocker_hands_off_until_a_human_closes_it() {
    let rig = Rig::default();
    let id = rig
        .db()
        .add_blocker(T0, 0, "proposal", "K1 target is wrong")
        .unwrap();
    rig.runner.clear_log();
    let d = rig.stop();
    assert_eq!(d.verdict, Verdict::Handoff);
    assert!(d.detail.contains("K1 target is wrong"));
    assert!(rig.runner.calls().is_empty());
    assert_eq!(rig.run().window_blocks, 0);
    let paths = rig.env.paths();
    assert!(approve::close_blocker(
        &paths,
        &Caller::Other("interactive".into()),
        &HUMAN,
        id,
        "n",
        &rig.clock
    )
    .is_err());
    assert_eq!(rig.stop().verdict, Verdict::Handoff);
    approve::close_blocker(
        &paths,
        &Caller::Human,
        &HUMAN,
        id,
        "kept the target",
        &rig.clock,
    )
    .unwrap();
    assert_eq!(rig.stop().verdict, Verdict::Unmet);
}

#[test]
fn a_question_in_the_last_line_hands_off_but_one_earlier_does_not() {
    let rig = Rig::default();
    assert_eq!(
        rig.say("I changed the retry code.\nShould I also touch the config?")
            .verdict,
        Verdict::Handoff
    );
    assert_eq!(
        rig.say("I wondered whether to touch the config? I did not.\nDone for now.")
            .verdict,
        Verdict::Unmet
    );
    assert_eq!(
        rig.say("Ready to continue?\n\n  \n").verdict,
        Verdict::Handoff
    );
    assert_eq!(rig.say("**Shall I go on?**").verdict, Verdict::Handoff);
    assert_eq!(rig.say("No question here.").verdict, Verdict::Unmet);
}

#[test]
fn a_permission_denial_since_the_last_evaluation_hands_off_once() {
    let rig = Rig::default();
    let db = rig.db();
    let denied = keel::state::EventRow {
        ts: T0,
        tool: "Bash".into(),
        outcome: "fail".into(),
        denied: true,
        error: "Permission to use Bash has been denied".into(),
        ..Default::default()
    };
    db.insert_event(&denied, 0).unwrap();
    // a failure that is not a denial does not count
    db.insert_event(
        &keel::state::EventRow {
            denied: false,
            error: "exit status 1".into(),
            ..denied.clone()
        },
        0,
    )
    .unwrap();
    assert_eq!(rig.stop().verdict, Verdict::Handoff);
    // the watermark moved: the same denial does not hand off again
    assert_eq!(rig.stop().verdict, Verdict::Unmet);
    db.insert_event(&denied, 1).unwrap();
    assert_eq!(rig.stop().verdict, Verdict::Handoff);
}

// ------------------------------------------------------------ rule 4

#[test]
fn max_blocks_ends_the_loop_and_runs_no_more_commands() {
    let rig = Rig::default(); // max_blocks = 3
    rig.plan();
    for i in 1..=3 {
        let d = rig.stop();
        assert_eq!(d.verdict, Verdict::Unmet, "block {i}");
        // change the output each time so no-progress does not fire first
        rig.runner.set("spec", 1, &format!("failure number {i}\n"));
    }
    rig.runner.clear_log();
    let d = rig.stop();
    assert_eq!(d.verdict, Verdict::Budget);
    assert!(d.reason.is_none());
    assert!(d.detail.contains("max_blocks"), "{}", d.detail);
    assert!(rig.runner.calls().is_empty());
    assert_eq!(
        rig.stop().verdict,
        Verdict::Budget,
        "budget is sticky until a new approval"
    );
}

#[test]
fn max_minutes_counts_from_the_first_block_with_the_injected_clock() {
    let rig = Rig::new("max_blocks = 20\nmax_minutes = 30\nmax_no_progress = 20");
    rig.plan();
    assert_eq!(rig.stop().verdict, Verdict::Unmet);
    rig.clock.advance(29 * 60);
    assert_eq!(rig.stop().verdict, Verdict::Unmet);
    rig.clock.advance(60);
    let d = rig.stop();
    assert_eq!(d.verdict, Verdict::Budget);
    assert!(d.detail.contains("max_minutes"));
}

#[test]
fn time_before_the_first_block_does_not_count() {
    let rig = Rig::new("max_blocks = 20\nmax_minutes = 30\nmax_no_progress = 20");
    rig.plan();
    rig.clock.advance(24 * 3600);
    assert_eq!(rig.stop().verdict, Verdict::Unmet);
}

#[test]
fn max_no_progress_uses_the_fingerprint_and_resets_when_it_changes() {
    let rig = Rig::new("max_blocks = 20\nmax_minutes = 90\nmax_no_progress = 2");
    rig.plan();
    assert_eq!(rig.stop().verdict, Verdict::Unmet); // fp A, np 0
    assert_eq!(rig.stop().verdict, Verdict::Unmet); // fp A again, np 1
    assert_eq!(rig.run().no_progress, 1);
    rig.runner.set("spec", 1, "a different failure\n"); // progress of a sort
    assert_eq!(rig.stop().verdict, Verdict::Unmet);
    assert_eq!(rig.run().no_progress, 0);
    assert_eq!(rig.stop().verdict, Verdict::Unmet); // np 1
    assert_eq!(rig.stop().verdict, Verdict::Unmet); // np 2
    let d = rig.stop();
    assert_eq!(d.verdict, Verdict::Budget);
    assert!(d.detail.contains("max_no_progress"));
}

// --------------------------------------------------------- rules 5 and 6

#[test]
fn unmet_blocks_with_evidence_kpis_and_the_budget_line() {
    let rig = Rig::default();
    let d = rig.stop();
    assert_eq!(d.verdict, Verdict::Unmet);
    let r = d.reason.unwrap();
    assert!(
        r.starts_with("Keel: unmet (block 1 of 3, iteration 1)."),
        "{r}"
    );
    assert!(r.contains("no step for S1"));
    assert!(
        r.contains("K1 lines: 1 (target >= 3), +1 since")
            || r.contains("K1 lines: 1 (target >= 3)"),
        "{r}"
    );
    assert!(r.contains("S1 FAIL spec (exit 1)"));
    assert!(r.contains("assertion failed: left == right"));
    assert!(r.contains("Budget: blocks 1/3"));
    assert!(r.contains("keel blocker add --propose"));
    assert!(r.chars().count() <= 1500);
}

#[test]
fn pass_marks_the_run_done_and_later_stops_allow_with_done() {
    let rig = Rig::default();
    rig.plan();
    rig.pass_everything();
    let d = rig.stop();
    assert_eq!(d.verdict, Verdict::Pass);
    assert!(d.reason.is_none());
    assert_eq!(rig.run().status, "done");
    rig.runner.clear_log();
    rig.runner.set("spec", 1, "now broken\n");
    let again = rig.stop();
    assert_eq!(again.verdict, Verdict::Done);
    assert!(rig.runner.calls().is_empty());
    // a new approval opens a new window and the gate is live again
    rig.env
        .approve_with(&rig.env.read("keel.toml"), &rig.clock, &rig.runner);
    assert_eq!(rig.run().status, "active");
    assert_eq!(rig.stop().verdict, Verdict::Unmet);
}

#[test]
fn every_counted_iteration_writes_one_sample_per_kpi_and_a_check_never_counts() {
    let rig = Rig::default();
    rig.plan();
    let paths = rig.env.paths();
    rig.stop();
    rig.runner.set("kpi", 0, "2\n");
    rig.stop();
    // baseline n=0, plus iterations 1 and 2
    let c = rig.env.db();
    let samples = |manual: i64| {
        scalar_i64(
            &c,
            &format!("SELECT COUNT(*) FROM kpi_samples WHERE kpi_id='K1' AND manual={manual}"),
        )
    };
    assert_eq!(samples(0), 3);
    assert_eq!(
        scalar_i64(&c, "SELECT COUNT(*) FROM kpi_samples WHERE n=0"),
        1
    );
    let before = rig.run();
    rig.runner.set("kpi", 0, "4\n");
    let out =
        keel::gate::manual_check(&paths, &rig.clock, &rig.runner, Duration::from_secs(30)).unwrap();
    assert!(!out.evaluation.all_met());
    let after = rig.run();
    assert_eq!(
        (before.iteration, before.window_blocks, before.total_blocks),
        (after.iteration, after.window_blocks, after.total_blocks)
    );
    assert_eq!(before.last_fp, after.last_fp);
    assert_eq!(samples(0), 3, "a manual check adds no counted sample");
    assert_eq!(samples(1), 1);
    let manual_value: f64 = c
        .query_row("SELECT value FROM kpi_samples WHERE manual=1", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(manual_value, 4.0);
    // the next real Stop is iteration 3
    rig.stop();
    assert_eq!(rig.run().iteration, 3);
    assert_eq!(samples(0), 4);
}

#[test]
fn the_agents_last_message_is_stored_scrubbed_and_capped() {
    let rig = Rig::default();
    let msg = format!(
        "{} I used Authorization: Bearer abcdefghijklmnopqrstuvwxyz123456 to test. End.",
        "\u{e4}".repeat(2500)
    );
    rig.say(&msg);
    let stored: String = rig
        .env
        .db()
        .query_row("SELECT last_message FROM iterations WHERE n=1", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert!(stored.chars().count() <= 2000);
    assert!(!stored.contains("abcdefghijklmnopqrstuvwxyz123456"));
    assert!(stored.ends_with("End."));
}

#[test]
fn an_uncovered_spec_blocks_even_when_every_check_passes_until_a_step_covers_it() {
    let rig = Rig::default();
    rig.pass_everything();
    let d = rig.stop();
    assert_eq!(d.verdict, Verdict::Unmet);
    assert!(d.reason.as_deref().unwrap().contains("no step for S1"));
    rig.plan();
    assert_eq!(rig.stop().verdict, Verdict::Pass);
}

#[test]
fn dropping_the_only_step_uncovers_the_spec_again() {
    let rig = Rig::default();
    rig.plan();
    rig.pass_everything();
    let mut db = rig.db();
    let known = vec!["S1".to_string()];
    plan::drop_step(
        &mut db,
        &Stamp {
            known_specs: &known,
            iteration: 0,
            now: T0,
        },
        "T1",
        "no longer needed",
    )
    .unwrap();
    let d = rig.stop();
    assert_eq!(d.verdict, Verdict::Unmet);
    assert!(d.reason.unwrap().contains("no step for S1"));
}

#[test]
fn a_step_is_done_only_when_its_specs_pass_at_the_latest_evaluation() {
    let rig = Rig::default();
    rig.plan();
    rig.stop(); // spec fails
    let db = rig.db();
    let latest = db.latest_spec_status(rig.run().id).unwrap();
    let step = db.step("T1").unwrap().unwrap();
    assert_eq!(plan::step_state(&step, &latest), "open");
    rig.runner.set("spec", 0, "ok\n");
    rig.stop(); // spec passes, KPI still 1: unmet
    let latest = db.latest_spec_status(rig.run().id).unwrap();
    assert_eq!(plan::step_state(&step, &latest), "done");
}

#[test]
fn no_regress_blocks_a_kpi_that_meets_its_target_but_fell_from_its_best() {
    let rig = Rig::default();
    rig.plan();
    rig.runner.set("spec", 0, "ok\n");
    rig.runner.set("kpi", 0, "10\n");
    assert_eq!(rig.stop().verdict, Verdict::Pass);
    // a fresh window: baseline sample is 8 here, then it falls to 5
    rig.runner.set("kpi", 0, "8\n");
    rig.env
        .approve_with(&rig.env.read("keel.toml"), &rig.clock, &rig.runner);
    rig.runner.set("kpi", 0, "9\n");
    rig.runner.set("spec", 1, "broken\n");
    assert_eq!(rig.stop().verdict, Verdict::Unmet); // sample 9
    rig.runner.set("spec", 0, "ok\n");
    rig.runner.set("kpi", 0, "5\n"); // target >= 3 holds, but 9 was reached before
    let d = rig.stop();
    assert_eq!(d.verdict, Verdict::Unmet);
    assert!(d.reason.unwrap().contains("REGRESSED"));
    rig.runner.set("kpi", 0, "9\n");
    assert_eq!(rig.stop().verdict, Verdict::Pass);
}

#[test]
fn a_command_that_cannot_run_is_unmet_not_an_internal_error() {
    let rig = Rig::default();
    rig.plan();
    rig.runner.set_full(
        "kpi",
        keel::checks::RunOutput {
            spawn_error: Some("could not start: no such file".into()),
            ..Default::default()
        },
    );
    rig.runner.set_full(
        "spec",
        keel::checks::RunOutput {
            timed_out: true,
            exit: None,
            ..Default::default()
        },
    );
    let d = rig.stop();
    assert_eq!(d.verdict, Verdict::Unmet);
    let r = d.reason.unwrap();
    assert!(r.contains("not measured"));
    assert!(r.contains("timed out"));
}

#[test]
fn the_gate_time_budget_marks_unstarted_commands_as_unmet() {
    let rig = Rig::default();
    rig.plan();
    rig.pass_everything();
    rig.runner.clear_log();
    let paths = rig.env.paths();
    let mut ctx = rig.ctx(&paths);
    ctx.eval_budget = Duration::ZERO;
    let d = decide(&ctx, &StopInput::default());
    assert_eq!(d.verdict, Verdict::Unmet);
    assert!(rig.runner.calls().is_empty());
    assert!(d
        .reason
        .unwrap()
        .contains("not run: the gate time budget is used up"));
}

#[test]
fn each_command_gets_at_most_the_remaining_budget() {
    let rig = Rig::default();
    rig.plan();
    rig.stop();
    let t = rig.runner.timeouts();
    assert!(t.iter().all(|d| *d <= Duration::from_secs(60)), "{t:?}");
}

// ------------------------------------------------------------- rule 0

#[test]
fn a_corrupt_working_database_fails_open() {
    let rig = Rig::default();
    std::fs::write(
        rig.env.proj.join(".keel/keel.db"),
        b"not a database, just some bytes that are long enough to look odd",
    )
    .unwrap();
    for ext in ["-wal", "-shm"] {
        let _ = std::fs::remove_file(rig.env.proj.join(format!(".keel/keel.db{ext}")));
    }
    let d = rig.stop();
    assert_eq!(d.verdict, Verdict::Error);
    assert!(d.reason.is_none());
}

#[test]
fn a_corrupt_approved_store_fails_open() {
    let rig = Rig::default();
    let p = rig.env.paths().approved_db();
    std::fs::write(
        &p,
        b"garbage garbage garbage garbage garbage garbage garbage",
    )
    .unwrap();
    for ext in ["-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{ext}", p.display()));
    }
    let d = rig.stop();
    assert_eq!(d.verdict, Verdict::Error);
    assert!(d.reason.is_none());
}

// ------------------------------------------------------- re-approval

#[test]
fn re_approval_keeps_the_cumulative_block_count_and_opens_a_new_window() {
    let rig = Rig::default();
    rig.plan();
    rig.stop();
    rig.runner.set("spec", 1, "second failure\n");
    rig.stop();
    let first = rig.run();
    assert_eq!((first.window_blocks, first.total_blocks), (2, 2));
    let revised = contract(
        "kpi",
        "spec",
        "max_blocks = 5\nmax_minutes = 90\nmax_no_progress = 2",
        "",
    );
    let a = rig.env.approve_with(&revised, &rig.clock, &rig.runner);
    let second = rig.run();
    assert_ne!(second.id, first.id);
    assert_eq!(
        (second.window_blocks, second.total_blocks, second.iteration),
        (0, 2, 0)
    );
    assert_eq!(a.run.total_blocks, 2);
    let c = rig.env.db();
    assert_eq!(
        scalar_i64(
            &c,
            &format!(
                "SELECT COUNT(*) FROM kpi_samples WHERE run_id={} AND n=0",
                second.id
            )
        ),
        1
    );
    let store = ApprovedStore::open(&rig.env.paths(), 500).unwrap();
    assert_eq!(store.count().unwrap(), 2);
    assert_eq!(store.latest().unwrap().unwrap().contract, revised);
    // blocks keep adding to the cumulative count
    rig.stop();
    assert_eq!(rig.run().total_blocks, 3);
}

/// Runs the commands of one Stop. Before the first of them, another session of
/// the same project comes to its own Stop.
struct Meanwhile<'a, F: Fn()> {
    rig: &'a Rig,
    other: std::cell::Cell<Option<F>>,
}
impl<F: Fn()> keel::checks::CheckRunner for Meanwhile<'_, F> {
    fn run(&self, command: &str, cwd: &std::path::Path, timeout: Duration) -> keel::checks::RunOutput {
        if let Some(other) = self.other.take() {
            other();
        }
        self.rig.runner.run(command, cwd, timeout)
    }
}

#[test]
fn stops_of_two_sessions_at_once_are_both_counted_and_a_pass_stays() {
    let rig = Rig::new("max_blocks = 9\nmax_minutes = 90\nmax_no_progress = 9");
    rig.plan();
    let paths = rig.env.paths();
    let stop_while = |other: &dyn Fn()| {
        let runner = Meanwhile { rig: &rig, other: std::cell::Cell::new(Some(other)) };
        decide(&GateCtx { runner: &runner, ..rig.ctx(&paths) }, &StopInput::default())
    };
    let d = stop_while(&|| assert_eq!(rig.stop().verdict, Verdict::Unmet));
    assert_eq!(d.verdict, Verdict::Unmet);
    let run = rig.run();
    assert_eq!((run.iteration, run.window_blocks, run.total_blocks, run.no_progress), (2, 2, 2, 1));
    let numbers: String = rig
        .db()
        .conn()
        .query_row("SELECT group_concat(n) FROM iterations WHERE verdict='unmet'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(numbers, "1,2");
    let told = d.reason.unwrap();
    assert!(told.contains("2 of 9"), "{told}");

    // The other session passes while this one still looks at what was before.
    let d = stop_while(&|| {
        rig.pass_everything();
        assert_eq!(rig.stop().verdict, Verdict::Pass);
        rig.runner.set("spec", 1, "still failing\n");
    });
    assert_eq!((d.verdict, d.reason), (Verdict::Done, None));
    assert_eq!((rig.run().status.as_str(), rig.run().window_blocks), ("done", 2));
    let (n, verdict, _) = rig.db().last_iteration_report(run.id).unwrap().unwrap();
    assert_eq!((n, verdict.as_str()), (3, "pass"));
}
