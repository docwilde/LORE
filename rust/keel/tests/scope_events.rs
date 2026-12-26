//! Scope checking from git and from Write/Edit events: paths the scrubber
//! rewrites, symlinked project directories, reverted writes, a failing git,
//! and a nested keel.toml that must not shadow the approved project.
mod common;
use common::*;
use serde_json::Value;

const SCOPE: &str = "[scope]\nallow = [\"src/**\", \"*.txt\"]\n";

/// A git repository with an approved contract that is fully met, with a step
/// for the one spec. Only scope can stop the run.
fn met() -> Env {
    let env = Env::git_repo();
    env.write(".gitignore", ".keel/\nignored/\n");
    env.git(&["add", "-A"]);
    env.git(&["commit", "-q", "-m", "ignore"]);
    env.approve(&contract("echo 4", "true", "max_blocks = 9", SCOPE));
    let o = env.run(&["plan", "add", "--title", "t", "--spec", "S1"], "");
    assert_eq!(o.status.code(), Some(0), "{}", err_text(&o));
    env
}

fn reason(out: &str) -> String {
    let v: Value = serde_json::from_str(out).unwrap_or_else(|e| panic!("not JSON ({e}): {out:?}"));
    assert_eq!(v["decision"], "block", "{out}");
    v["reason"].as_str().unwrap().to_string()
}

#[test]
fn a_written_path_the_scrubber_rewrites_is_not_a_phantom_violation() {
    let env = met();
    let file = "src/main/java/com/acme/Authentication7Service3Impl.java";
    env.write(file, "class A {}\n");
    env.write_event("Write", &env.proj.join(file));
    // the stored target is what the scrubber leaves of the path
    let stored: String = env
        .db()
        .query_row("SELECT target FROM events", [], |r| r.get(0))
        .unwrap();
    assert_ne!(
        stored,
        env.proj.join(file).to_string_lossy(),
        "premise: the scrubber changes this path"
    );
    let (_, out) = env.stop(None);
    assert_eq!(
        out, "",
        "an allowed file must not be reported as outside the project"
    );
}

#[test]
fn a_symlinked_project_directory_is_not_outside_the_project() {
    let env = met();
    let link = env.dir.path().join("link");
    std::os::unix::fs::symlink(&env.proj, &link).unwrap();
    env.write("src/a.rs", "fn a() {}\n");
    env.write_event("Write", &link.join("src/a.rs"));
    let (_, out) = env.stop(None);
    assert_eq!(out, "", "{out}");
}

#[test]
fn a_dotdot_path_inside_the_project_is_normalised() {
    let env = met();
    env.write("src/a.rs", "fn a() {}\n");
    env.write_event("Write", &env.proj.join("src/../src/a.rs"));
    let (_, out) = env.stop(None);
    assert_eq!(out, "", "{out}");
}

/// The steps of the manual, and work of one's own that is not committed yet.
#[test]
fn what_the_human_changed_before_approving_is_not_the_agents_change() {
    let env = Env::git_repo();
    env.write(".gitignore", ".keel/\n");
    env.write(".claude/settings.json", "{\"hooks\": {}}\n");
    env.write("README.md", "the human's own edit\n");
    env.write("notes/plan.md", "the human's own file\n");
    env.approve(&contract("echo 4", "true", "max_blocks = 9", SCOPE));
    let o = env.run(&["plan", "add", "--title", "t", "--spec", "S1"], "");
    assert_eq!(o.status.code(), Some(0), "{}", err_text(&o));
    env.write("src/a.rs", "fn a() {}\n");
    let (_, out) = env.stop(None);
    assert_eq!(out, "", "{out}");
}

#[test]
fn the_humans_uncommitted_files_are_guarded_from_the_approval_on() {
    let env = Env::git_repo();
    env.write(".gitignore", ".keel/\n");
    let settings = "{\"hooks\": {}}\n";
    env.write(".claude/settings.json", settings);
    env.write("README.md", "the human's own edit\n");
    env.approve(&contract("echo 4", "true", "max_blocks = 20\nmax_no_progress = 20", SCOPE));
    let o = env.run(&["plan", "add", "--title", "t", "--spec", "S1"], "");
    assert_eq!(o.status.code(), Some(0), "{}", err_text(&o));
    // Changed further.
    env.write(".claude/settings.json", "{}\n");
    let r = reason(&env.stop(None).1);
    assert!(r.contains(".claude/settings.json (outside allow)"), "{r}");
    assert!(!r.contains(".gitignore") && !r.contains("README.md"), "{r}");
    env.write(".claude/settings.json", settings);
    // Put back to the last commit: git lists nothing, but the edit is gone.
    env.git(&["checkout", "--", "README.md"]);
    let r = reason(&env.stop(None).1);
    assert!(r.contains("README.md (outside allow)"), "{r}");
    env.write("README.md", "the human's own edit\n");
    // Removed.
    std::fs::remove_file(env.proj.join(".claude/settings.json")).unwrap();
    let r = reason(&env.stop(None).1);
    assert!(r.contains(".claude/settings.json (outside allow)"), "{r}");
    env.write(".claude/settings.json", settings);
    // Committed as it was: still the human's.
    env.git(&["add", "-A"]);
    env.git(&["commit", "-q", "-m", "setup"]);
    let (_, out) = env.stop(None);
    assert_eq!(out, "", "{out}");
}

#[test]
fn a_reverted_out_of_scope_write_stops_counting() {
    let env = met();
    env.write("README.md", "changed\n");
    env.write_event("Edit", &env.proj.join("README.md"));
    let r = reason(&env.stop(None).1);
    assert!(r.contains("README.md (outside allow)"), "{r}");
    env.git(&["checkout", "--", "README.md"]);
    let (_, out) = env.stop(None);
    assert_eq!(
        out, "",
        "the file is back to the base, so it is not a change any more"
    );
}

#[test]
fn a_gitignored_write_counts_while_the_file_exists() {
    let env = met();
    env.write("ignored/x.rs", "// hidden from git\n");
    env.write_event("Write", &env.proj.join("ignored/x.rs"));
    let r = reason(&env.stop(None).1);
    assert!(r.contains("ignored/x.rs (outside allow)"), "{r}");
    std::fs::remove_file(env.proj.join("ignored/x.rs")).unwrap();
    assert_eq!(env.stop(None).1, "");
}

#[test]
fn a_write_outside_the_project_counts_while_the_file_exists() {
    let env = met();
    let outside = env.dir.path().join("loot.txt");
    std::fs::write(&outside, "x").unwrap();
    env.write_event("Write", &outside);
    let r = reason(&env.stop(None).1);
    assert!(r.contains("loot.txt (outside the project)"), "{r}");
    std::fs::remove_file(&outside).unwrap();
    assert_eq!(env.stop(None).1, "");
}

#[test]
fn a_failing_git_is_a_scope_failure_not_an_empty_change_list() {
    let env = met();
    env.write("src/a.rs", "fn a() {}\n");
    std::fs::rename(env.proj.join(".git"), env.proj.join(".git-moved")).unwrap();
    let r = reason(&env.stop(None).1);
    assert!(r.contains("Scope:"), "{r}");
    assert!(r.contains("git"), "{r}");
    // and it recovers when git works again
    std::fs::rename(env.proj.join(".git-moved"), env.proj.join(".git")).unwrap();
    assert_eq!(env.stop(None).1, "");
}

#[test]
fn a_project_that_was_never_in_git_does_not_fail_on_missing_git() {
    let env = Env::new();
    env.approve(&contract("echo 4", "true", "max_blocks = 9", SCOPE));
    env.run(&["plan", "add", "--title", "t", "--spec", "S1"], "");
    assert_eq!(env.stop(None).1, "");
}

#[test]
fn a_nested_unapproved_keel_toml_does_not_shadow_the_approved_project() {
    let env = met();
    // a keel.toml and a .keel directory in a subdirectory, as a stray copy would be
    env.write("src/sub/keel.toml", &contract("echo 9", "true", "", ""));
    std::fs::create_dir_all(env.proj.join("src/sub/.keel")).unwrap();
    env.write("src/sub/README.txt", "x\n");
    // make the approved project fail so that a Stop from the subdirectory must block
    env.write("README.md", "changed\n");
    let sub = env.proj.join("src/sub");
    let (code, out) = env.stop_from(&sub);
    assert_eq!(code, 0);
    let r = reason(&out);
    assert!(r.contains("README.md (outside allow)"), "{r}");
    assert!(
        !sub.join(".keel/keel.db").exists(),
        "the stray directory was used"
    );
}

#[test]
fn a_dotdot_escape_that_starts_inside_an_allowed_directory_is_outside() {
    let env = met();
    let outside = env.dir.path().join("escape.txt");
    std::fs::write(&outside, "x").unwrap();
    // lexically this starts with src/ and would match the allow glob src/**
    env.write_event("Write", &env.proj.join("src/../../escape.txt"));
    let r = reason(&env.stop(None).1);
    assert!(r.contains("escape.txt (outside the project)"), "{r}");
}

#[test]
fn an_outside_write_whose_path_the_scrubber_rewrites_never_makes_pass_unreachable() {
    let env = met();
    // A long segment with digits in it reads as a token, so the path cannot be stored
    // for scope checking. It must not become a violation that nothing can clear.
    let outside = env
        .dir
        .path()
        .join("elsewhere/main/java/com/acme/Authentication7Service3Impl.java");
    std::fs::create_dir_all(outside.parent().unwrap()).unwrap();
    std::fs::write(&outside, "class A {}\n").unwrap();
    env.write_event("Write", &outside);
    let (_, out) = env.stop(None);
    assert_eq!(
        out, "",
        "the path cannot be checked, so it is not a violation: {out}"
    );
    std::fs::remove_file(&outside).unwrap();
    assert_eq!(env.stop(None).1, "");
}
