//! Approval through the library, with the caller and terminal state injected.
mod common;
use common::*;
use keel::approve::{self, Caller, Tty};
use keel::checks::ShellRunner;
use keel::state::ApprovedStore;
use keel::util::SystemClock;

fn good(env: &Env) -> (String, String) {
    let text = contract("echo 4", "true", "max_blocks = 5", "");
    env.write("keel.toml", &text);
    let sha = keel::contract::hash(text.as_bytes());
    (text, sha[..8].to_string())
}

fn try_approve(
    env: &Env,
    caller: &Caller,
    tty: &Tty,
    typed: &str,
) -> keel::Result<approve::Approved> {
    approve::approve(&env.paths(), caller, tty, typed, &SystemClock, &ShellRunner)
}

#[test]
fn refused_unless_the_caller_is_a_human_and_both_streams_are_terminals() {
    let env = Env::git_repo();
    let (_, prefix) = good(&env);
    let cases = [
        (
            Caller::Other("interactive".into()),
            Tty {
                stdin: true,
                stdout: true,
            },
        ),
        (
            Caller::Other("hook".into()),
            Tty {
                stdin: true,
                stdout: true,
            },
        ),
        (
            Caller::Other("detached".into()),
            Tty {
                stdin: true,
                stdout: true,
            },
        ),
        (
            Caller::Human,
            Tty {
                stdin: false,
                stdout: true,
            },
        ),
        (
            Caller::Human,
            Tty {
                stdin: true,
                stdout: false,
            },
        ),
        (
            Caller::Human,
            Tty {
                stdin: false,
                stdout: false,
            },
        ),
    ];
    for (caller, tty) in &cases {
        let e = try_approve(&env, caller, tty, &prefix).unwrap_err();
        assert!(e.0.contains("refused"), "{caller:?} {tty:?}: {e}");
    }
    assert!(
        !env.paths().approved_db().exists(),
        "a refusal must store nothing"
    );
    assert!(!env.proj.join(".keel").exists());
}

#[test]
fn the_confirmation_must_be_the_first_eight_digits_of_the_hash() {
    let env = Env::git_repo();
    let (_, prefix) = good(&env);
    for wrong in [
        "",
        "y",
        "yes",
        "00000000",
        &prefix[..7],
        &format!("{prefix}0"),
    ] {
        let e = try_approve(&env, &Caller::Human, &HUMAN, wrong).unwrap_err();
        assert!(
            e.0.contains("confirmation does not match"),
            "{wrong:?}: {e}"
        );
    }
    assert!(!env.paths().approved_db().exists());
    // case and surrounding whitespace do not matter
    let upper = format!("  {}\n", prefix.to_uppercase());
    try_approve(&env, &Caller::Human, &HUMAN, &upper).unwrap();
}

#[test]
fn an_invalid_contract_cannot_be_approved_and_the_error_lists_every_problem() {
    let env = Env::git_repo();
    env.write(
        "keel.toml",
        r#"keel = 1
title = "bad"
[scope]
allow = ["src/["]
[[objective]]
id = "O1"
text = "no kpi here"
[[spec]]
id = "S1"
origin = "derived"
text = "no objective, no check"
[[spec]]
id = "S2"
origin = "ticket"
text = "unhashed"
check = [{ run = "" }]
"#,
    );
    let sha = keel::contract::hash(env.read("keel.toml").as_bytes());
    let e = try_approve(&env, &Caller::Human, &HUMAN, &sha[..8]).unwrap_err();
    for needle in [
        "bad glob",
        "objective O1 has no KPI",
        "spec S1: a derived spec names an objective",
        "spec S1 has no deterministic check",
        "spec S2: a ticket spec carries ref and ref_sha256",
        "run is empty",
    ] {
        assert!(e.0.contains(needle), "missing {needle:?} in:\n{e}");
    }
    assert!(!env.paths().approved_db().exists());
}

#[test]
fn a_ticket_edited_after_import_no_longer_validates() {
    let env = Env::git_repo();
    let text = "Original ticket text";
    let h = keel::contract::ticket_text_hash(text);
    let base = contract("echo 4", "true", "", "");
    let toml = format!(
        "{base}\n[[spec]]\nid = \"S2\"\norigin = \"ticket\"\nref = \"gh:o/r#1\"\nref_sha256 = \"{h}\"\ntext = \"Original ticket text, quietly weakened\"\ncheck = [{{ run = \"true\" }}]\n"
    );
    env.write("keel.toml", &toml);
    let sha = keel::contract::hash(toml.as_bytes());
    let e = try_approve(&env, &Caller::Human, &HUMAN, &sha[..8]).unwrap_err();
    assert!(e.0.contains("ref_sha256 does not match the text"), "{e}");
}

#[test]
fn approval_stores_the_text_hash_base_commit_and_baseline_samples() {
    let env = Env::git_repo();
    let head = env.git(&["rev-parse", "HEAD"]).trim().to_string();
    let (text, prefix) = good(&env);
    let a = try_approve(&env, &Caller::Human, &HUMAN, &prefix).unwrap();
    assert_eq!(a.base_commit.as_deref(), Some(head.as_str()));
    assert_eq!(a.baseline.len(), 1);
    assert_eq!(a.baseline[0].value, Some(4.0));
    let store = ApprovedStore::open_existing(&env.paths(), 500)
        .unwrap()
        .unwrap();
    let ap = store.latest().unwrap().unwrap();
    assert_eq!(ap.contract, text);
    assert_eq!(ap.sha256, keel::contract::hash(text.as_bytes()));
    assert_eq!(ap.base_commit.as_deref(), Some(head.as_str()));
    assert_eq!(ap.by, "human-terminal");
    let c = env.db();
    assert_eq!(
        scalar_i64(
            &c,
            "SELECT COUNT(*) FROM kpi_samples WHERE n=0 AND manual=0"
        ),
        1
    );
    assert_eq!(scalar_i64(&c, "SELECT COUNT(*) FROM run"), 1);
    // the approval lives outside the repository, under the state directory
    assert!(env.paths().approved_db().starts_with(&env.state));
    assert!(!env.paths().approved_db().starts_with(&env.proj));
    let id = keel::util::project_id(&env.proj);
    assert!(env.state.join(&id).join("approved.db").is_file());
}

#[test]
fn a_project_that_is_not_a_git_repository_is_approved_with_a_warning() {
    let env = Env::new();
    let (_, prefix) = good(&env);
    let a = try_approve(&env, &Caller::Human, &HUMAN, &prefix).unwrap();
    assert_eq!(a.base_commit, None);
    assert!(
        a.warnings
            .iter()
            .any(|w| w.contains("not a git repository")),
        "{:?}",
        a.warnings
    );
}

#[test]
fn a_kpi_that_cannot_be_measured_at_baseline_is_a_warning_not_a_refusal() {
    let env = Env::git_repo();
    let text = contract("exit 7", "true", "", "");
    env.write("keel.toml", &text);
    let sha = keel::contract::hash(text.as_bytes());
    let a = try_approve(&env, &Caller::Human, &HUMAN, &sha[..8]).unwrap();
    assert_eq!(a.baseline[0].value, None);
    assert!(a
        .warnings
        .iter()
        .any(|w| w.contains("KPI K1 could not be measured")));
    let v: Option<f64> = env
        .db()
        .query_row("SELECT value FROM kpi_samples WHERE n=0", [], |r| r.get(0))
        .unwrap();
    assert_eq!(v, None);
}

#[test]
fn restore_is_allowed_for_anyone_and_needs_an_approval() {
    let env = Env::git_repo();
    assert!(approve::restore(&env.paths()).is_err());
    let (text, prefix) = good(&env);
    try_approve(&env, &Caller::Human, &HUMAN, &prefix).unwrap();
    std::fs::remove_file(env.proj.join("keel.toml")).unwrap();
    approve::restore(&env.paths()).unwrap();
    assert_eq!(env.read("keel.toml"), text);
}

#[test]
fn an_unapproved_keel_toml_is_not_changed_by_failed_approvals() {
    let env = Env::git_repo();
    let (text, _) = good(&env);
    let _ = try_approve(
        &env,
        &Caller::Other("interactive".into()),
        &HUMAN,
        "anything",
    );
    assert_eq!(env.read("keel.toml"), text);
}

#[test]
fn the_approval_stores_the_bytes_the_human_was_shown_not_a_later_file() {
    let env = Env::git_repo();
    let (shown, prefix) = good(&env);
    // keel.toml changes on disk after the review was rendered
    env.write(
        "keel.toml",
        &shown.replace("echo 4", "touch SWAPPED; echo 4"),
    );
    approve::approve_bytes(
        &env.paths(),
        &Caller::Human,
        &HUMAN,
        &prefix,
        &SystemClock,
        &ShellRunner,
        shown.as_bytes(),
    )
    .unwrap();
    let store = ApprovedStore::open_existing(&env.paths(), 500)
        .unwrap()
        .unwrap();
    let ap = store.latest().unwrap().unwrap();
    assert_eq!(ap.contract, shown);
    assert_eq!(ap.sha256, keel::contract::hash(shown.as_bytes()));
    assert!(
        !env.exists("SWAPPED"),
        "the swapped command must not have run"
    );
    // the file on disk differs from the approval, so the gate calls it tamper
    let (_, out) = env.stop(None);
    assert!(out.contains("keel restore"), "{out}");
}
