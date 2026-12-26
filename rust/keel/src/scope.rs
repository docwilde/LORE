//! Scope: which files the agent changed, and whether they are allowed.
//!
//! Changed files come from three places: `git diff --name-only <base>`
//! (tracked changes since the approved base commit), untracked files from
//! `git status --porcelain`, and the paths of successful Write/Edit events.
//! `keel.toml` (guarded by the hash check) and `.keel/**` are never counted.
//!
//! Event paths are resolved when the event arrives (symlinks and `..`
//! followed, then made absolute) and stored only if the scrubber leaves them
//! unchanged. At evaluation an event path counts when the file still exists
//! and git does not already report it: that is a file git ignores, or any
//! file when the project is not a git work tree. A write that was reverted to
//! the base content is not a change.
use crate::contract::Scope;
use globset::{GlobBuilder, GlobMatcher, GlobSet, GlobSetBuilder};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// The empty tree object, the diff base for a repository with no commits.
pub const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";

/// Compile one glob with path semantics: `*` and `?` do not cross `/`, `**` does.
pub fn compile_glob(pattern: &str) -> Result<GlobMatcher, String> {
    GlobBuilder::new(pattern)
        .literal_separator(true)
        .build()
        .map(|g| g.compile_matcher())
        .map_err(|e| format!("bad glob {pattern:?}: {e}"))
}

fn compile_set(patterns: &[String]) -> Result<GlobSet, String> {
    let mut b = GlobSetBuilder::new();
    for p in patterns {
        let g = GlobBuilder::new(p)
            .literal_separator(true)
            .build()
            .map_err(|e| format!("bad glob {p:?}: {e}"))?;
        b.add(g);
    }
    b.build().map_err(|e| e.to_string())
}

pub struct CompiledScope {
    allow: GlobSet,
    has_allow: bool,
    deny: GlobSet,
}

impl CompiledScope {
    pub fn new(scope: &Scope) -> Result<Self, String> {
        Ok(Self {
            allow: compile_set(&scope.allow)?,
            has_allow: !scope.allow.is_empty(),
            deny: compile_set(&scope.deny)?,
        })
    }

    /// `None` when the path is fine, else why it is not.
    pub fn violation(&self, path: &str) -> Option<&'static str> {
        if self.deny.is_match(path) {
            Some("denied")
        } else if self.has_allow && !self.allow.is_match(path) {
            Some("outside allow")
        } else {
            None
        }
    }
}

/// Paths that are never counted as changes.
pub fn is_ignored(path: &str) -> bool {
    path == "keel.toml"
        || path == ".keel"
        || path.starts_with(".keel/")
        || path.starts_with(".git/")
}

/// What git says changed since the base.
#[derive(Debug, Default, Clone)]
pub struct Changes {
    /// Sorted, deduplicated, relative to the project root, ignore rules applied.
    pub files: Vec<String>,
    /// Hash of the full diff against the base plus the content of untracked
    /// files. Feeds the progress fingerprint.
    pub digest: String,
    /// False when the project is not in a git repository or git failed.
    pub git_ok: bool,
}

fn git(root: &Path, args: &[&str]) -> Option<Vec<u8>> {
    let out = Command::new("git")
        .args(args)
        .current_dir(root)
        .env("LC_ALL", "C")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if out.status.success() {
        Some(out.stdout)
    } else {
        None
    }
}

/// The current HEAD commit, or the empty tree when there is none.
/// `None` when `root` is not inside a git work tree.
pub fn base_commit(root: &Path) -> Option<String> {
    let inside = git(root, &["rev-parse", "--is-inside-work-tree"])?;
    if String::from_utf8_lossy(&inside).trim() != "true" {
        return None;
    }
    match git(root, &["rev-parse", "--verify", "-q", "HEAD^{commit}"]) {
        Some(h) => Some(String::from_utf8_lossy(&h).trim().to_string()),
        None => Some(EMPTY_TREE.to_string()),
    }
}

fn split_z(bytes: &[u8]) -> Vec<String> {
    bytes
        .split(|b| *b == 0)
        .filter(|s| !s.is_empty())
        .map(|s| String::from_utf8_lossy(s).into_owned())
        .collect()
}

pub fn changes_since(root: &Path, base: Option<&str>) -> Changes {
    let Some(base) = base else {
        return Changes::default();
    };
    let Some(prefix_raw) = git(root, &["rev-parse", "--show-prefix"]) else {
        return Changes::default();
    };
    let prefix = String::from_utf8_lossy(&prefix_raw).trim().to_string();
    let mut files: Vec<String> = Vec::new();
    let Some(tracked) = git(
        root,
        &[
            "diff",
            "--name-only",
            "-z",
            "--no-renames",
            "--relative",
            base,
            "--",
        ],
    ) else {
        return Changes::default();
    };
    files.extend(split_z(&tracked));

    // Untracked files: `git status --porcelain` lists them as `?? path`.
    // `-z` keeps paths verbatim and `-uall` lists files, not collapsed dirs.
    let mut untracked: Vec<String> = Vec::new();
    let Some(status) = git(
        root,
        &[
            "status",
            "--porcelain",
            "-z",
            "--untracked-files=all",
            "--no-renames",
        ],
    ) else {
        return Changes::default();
    };
    for entry in split_z(&status) {
        if let Some(path) = entry.strip_prefix("?? ") {
            // Porcelain v1 paths are relative to the repository root.
            let rel = if prefix.is_empty() {
                Some(path)
            } else {
                path.strip_prefix(prefix.as_str())
            };
            if let Some(rel) = rel {
                untracked.push(rel.to_string());
            }
        }
    }
    files.extend(untracked.iter().cloned());

    let mut hasher = Sha256::new();
    let Some(full) = git(
        root,
        &[
            "diff",
            "--no-renames",
            "--relative",
            "--no-color",
            base,
            "--",
        ],
    ) else {
        return Changes::default();
    };
    let cap = 8 * 1024 * 1024;
    hasher.update(&full[..full.len().min(cap)]);
    hasher.update(full.len().to_le_bytes());
    untracked.sort();
    for rel in untracked.iter().filter(|p| !is_ignored(p)).take(500) {
        hasher.update(rel.as_bytes());
        if let Ok(meta) = std::fs::metadata(root.join(rel)) {
            if meta.is_file() && meta.len() <= 1024 * 1024 {
                if let Ok(bytes) = std::fs::read(root.join(rel)) {
                    hasher.update(&bytes);
                }
            } else {
                hasher.update(meta.len().to_le_bytes());
            }
        }
    }
    let digest = hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();

    files.retain(|p| !is_ignored(p));
    files.sort();
    files.dedup();
    Changes {
        files,
        digest,
        git_ok: true,
    }
}

/// The files that already differed from the base commit when the human approved,
/// with what they held: `None` for one that was absent. They are the human's,
/// and count as changes only once they hold something else.
pub type Uncommitted = BTreeMap<String, Option<String>>;

/// What is at `path`: a hash of a file and its executable bit, the target of a
/// symlink, or `None` when nothing is there. Empty when it cannot be told.
fn content(path: &Path) -> Option<String> {
    let meta = path.symlink_metadata().ok()?;
    if meta.file_type().is_symlink() {
        let target = std::fs::read_link(path).unwrap_or_default();
        return Some(format!("link:{}", target.to_string_lossy()));
    }
    if !meta.is_file() {
        return Some(String::new());
    }
    use std::os::unix::fs::PermissionsExt;
    let mut hasher = Sha256::new();
    hasher.update([u8::from(meta.permissions().mode() & 0o111 != 0)]);
    let read = std::fs::File::open(path).and_then(|mut f| std::io::copy(&mut f, &mut hasher));
    if read.is_err() {
        return Some(String::new());
    }
    Some(hasher.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

pub fn uncommitted(root: &Path, base: Option<&str>) -> Uncommitted {
    changes_since(root, base)
        .files
        .into_iter()
        // A name that is not text cannot be looked up again.
        .filter(|file| !file.contains(char::REPLACEMENT_CHARACTER))
        .map(|file| {
            let content = content(&root.join(&file));
            (file, content)
        })
        // What cannot be compared later goes on counting as a change.
        .filter(|(_, content)| content.as_deref() != Some(""))
        .collect()
}

impl Changes {
    /// Leave out what the human had changed before approving and nobody touched
    /// since. A file of theirs that git no longer lists, because it was put back
    /// to the base, has changed too.
    pub fn since_approval(mut self, root: &Path, approved: &Uncommitted) -> Self {
        if !self.git_ok {
            return self;
        }
        self.files.extend(approved.keys().cloned());
        self.files.sort();
        self.files.dedup();
        self.files
            .retain(|file| approved.get(file) != Some(&content(&root.join(file))));
        self
    }
}

/// Is `rel` ignored by git? `None` when `root` is not in a git work tree.
pub fn git_ignores(root: &Path, rel: &str) -> Option<bool> {
    let out = Command::new("git")
        .args(["check-ignore", "-q", "--", rel])
        .current_dir(root)
        .env("LC_ALL", "C")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .ok()?;
    match out.code() {
        Some(0) => Some(true),
        Some(1) => Some(false),
        _ => None,
    }
}

/// Make an absolute path relative to the project root. `None` when the path
/// is not under the root, or contains `..` or `.` components (callers pass
/// paths that are already resolved).
pub fn relative_to_root(root: &Path, path: &str) -> Option<String> {
    let p = Path::new(path);
    if !p.is_absolute() {
        return None;
    }
    let rel = p.strip_prefix(root).ok()?;
    if rel
        .components()
        .any(|c| !matches!(c, std::path::Component::Normal(_)))
    {
        return None;
    }
    Some(rel.to_string_lossy().replace('\\', "/"))
}

/// Where a written file landed, relative to the project.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Located {
    /// The resolved absolute path, or empty when the scrubber would alter it
    /// (a long segment with digits mixed in reads as a token), it is not text,
    /// or it could not be resolved. An empty path is not used for scope.
    pub abs: String,
    /// The resolved path is not under the project root.
    pub outside: bool,
}

/// Longest path kept for scope checking.
const MAX_SCOPE_PATH: usize = 4096;

/// Resolve the path of a Write/Edit event the way the operating system will:
/// relative to the payload's working directory, `..` and symlinks followed.
/// The file normally exists (the tool succeeded); when it no longer does, the
/// nearest existing ancestor is resolved and the rest appended.
pub fn locate(root: &Path, cwd: &Path, raw: &str) -> Located {
    use std::path::Component;
    let joined = if Path::new(raw).is_absolute() {
        Path::new(raw).to_path_buf()
    } else {
        cwd.join(raw)
    };
    let comps: Vec<Component> = joined.components().collect();
    // The longest prefix that exists is resolved by the operating system
    // (symlinks and `..` included). Whatever follows does not exist, so it
    // holds no symlinks and is resolved lexically.
    let resolved = (1..=comps.len()).rev().find_map(|k| {
        let prefix: PathBuf = comps[..k].iter().collect();
        std::fs::canonicalize(&prefix).ok().map(|c| (c, k))
    });
    let Some((mut abs, used)) = resolved else {
        return Located::default();
    };
    for c in &comps[used..] {
        match c {
            Component::Normal(name) => abs.push(name),
            Component::ParentDir => {
                abs.pop();
            }
            _ => {}
        }
    }
    let outside = !abs.starts_with(root);
    let text = abs.to_string_lossy().into_owned();
    let stable = text.len() <= MAX_SCOPE_PATH
        && !text.chars().any(char::is_control)
        && crate::util::scrub_text(&text) == text;
    Located {
        abs: if stable { text } else { String::new() },
        outside,
    }
}

/// One successful file-writing event, as stored: only events whose resolved
/// path was kept.
#[derive(Debug, Clone, Default)]
pub struct EventPath {
    pub abs: String,
    pub outside: bool,
}

#[derive(Debug, Clone)]
pub struct ScopeReport {
    pub configured: bool,
    /// `path (reason)` lines.
    pub violations: Vec<String>,
    pub changed: Vec<String>,
}

/// Which of `paths` does git ignore? `None` when git failed. One process for
/// all paths; NUL-separated in and out so odd names survive.
fn git_ignored_among(root: &Path, paths: &[String]) -> Option<std::collections::HashSet<String>> {
    use std::io::Write;
    if paths.is_empty() {
        return Some(Default::default());
    }
    let mut child = Command::new("git")
        .args(["check-ignore", "-z", "--stdin"])
        .current_dir(root)
        .env("LC_ALL", "C")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut stdin = child.stdin.take()?;
    let input: Vec<u8> = paths
        .iter()
        .flat_map(|p| p.as_bytes().iter().copied().chain(std::iter::once(0)))
        .collect();
    // A writer thread keeps a large input from blocking against the output.
    let writer = std::thread::spawn(move || {
        let _ = stdin.write_all(&input);
    });
    let out = child.wait_with_output().ok()?;
    let _ = writer.join();
    // Exit 0: some ignored. 1: none ignored. Anything else: git failed.
    match out.status.code() {
        Some(0) | Some(1) => Some(split_z(&out.stdout).into_iter().collect()),
        _ => None,
    }
}

/// Merge git changes with the paths written by Write/Edit events and check
/// them against the scope.
///
/// `git_required` is true when the approval recorded a git base commit: a
/// failing git then makes the scope unverifiable, which is a violation (an
/// empty change list would let everything through).
pub fn check(
    root: &Path,
    scope: Option<&Scope>,
    changes: &Changes,
    event_paths: &[EventPath],
    git_required: bool,
) -> Result<ScopeReport, String> {
    let mut changed: Vec<String> = changes.files.clone();
    let mut outside: Vec<String> = Vec::new();
    let mut candidates: Vec<String> = Vec::new();
    for ep in event_paths {
        if ep.outside {
            if Path::new(&ep.abs).symlink_metadata().is_ok() {
                outside.push(ep.abs.clone());
            }
            continue;
        }
        let Some(rel) = relative_to_root(root, &ep.abs) else {
            continue;
        };
        if rel.is_empty() || is_ignored(&rel) || changes.files.binary_search(&rel).is_ok() {
            continue;
        }
        if root.join(&rel).symlink_metadata().is_err() {
            continue; // gone again; a tracked deletion is in the git list
        }
        candidates.push(rel);
    }
    candidates.sort();
    candidates.dedup();
    if changes.git_ok {
        // Git knows the base: an existing file that git does not list is
        // either reverted to the base (not a change) or git-ignored (which
        // git cannot see, so the event is the only evidence).
        match git_ignored_among(root, &candidates) {
            Some(ignored) => {
                changed.extend(candidates.into_iter().filter(|c| ignored.contains(c)));
            }
            None => changed.extend(candidates),
        }
    } else {
        changed.extend(candidates);
    }
    changed.sort();
    changed.dedup();
    outside.sort();
    outside.dedup();
    let Some(scope) = scope else {
        return Ok(ScopeReport {
            configured: false,
            violations: Vec::new(),
            changed,
        });
    };
    let compiled = CompiledScope::new(scope)?;
    let mut violations: Vec<String> = Vec::new();
    if git_required && !changes.git_ok {
        violations.push(
            "git could not compare the work tree with the approved base commit, so changed files are unverified (a human must fix git or re-approve)"
                .to_string(),
        );
    }
    violations.extend(
        changed
            .iter()
            .filter_map(|p| compiled.violation(p).map(|why| format!("{p} ({why})"))),
    );
    for p in outside {
        violations.push(format!("{p} (outside the project)"));
    }
    Ok(ScopeReport {
        configured: true,
        violations,
        changed,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scope(allow: &[&str], deny: &[&str]) -> Scope {
        Scope {
            allow: allow.iter().map(|s| s.to_string()).collect(),
            deny: deny.iter().map(|s| s.to_string()).collect(),
        }
    }

    #[test]
    fn allow_and_deny_globs() {
        let s = CompiledScope::new(&scope(&["src/**", "tests/**"], &["tests/golden/**"])).unwrap();
        assert_eq!(s.violation("src/a/b.rs"), None);
        assert_eq!(s.violation("tests/x.rs"), None);
        assert_eq!(s.violation("tests/golden/a.json"), Some("denied"));
        assert_eq!(s.violation("README.md"), Some("outside allow"));
    }

    #[test]
    fn star_does_not_cross_a_slash() {
        let s = CompiledScope::new(&scope(&["*.md"], &[])).unwrap();
        assert_eq!(s.violation("a.md"), None);
        assert_eq!(s.violation("docs/a.md"), Some("outside allow"));
    }

    #[test]
    fn empty_allow_permits_everything_but_deny() {
        let s = CompiledScope::new(&scope(&[], &["secret/**"])).unwrap();
        assert_eq!(s.violation("anything.txt"), None);
        assert_eq!(s.violation("secret/k"), Some("denied"));
    }

    #[test]
    fn keel_files_are_ignored() {
        assert!(is_ignored("keel.toml"));
        assert!(is_ignored(".keel/keel.db"));
        assert!(!is_ignored("src/keel.toml"));
    }

    #[test]
    fn bad_glob_is_an_error() {
        assert!(compile_glob("src/[").is_err());
    }

    fn event(abs: &str, outside: bool) -> EventPath {
        EventPath {
            abs: abs.to_string(),
            outside,
        }
    }

    #[test]
    fn event_paths_outside_the_root_are_violations() {
        let d = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(d.path()).unwrap();
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/a.rs"), "x").unwrap();
        std::fs::write(root.join("doc.md"), "x").unwrap();
        let other = tempfile::tempdir().unwrap();
        let outside_file = std::fs::canonicalize(other.path())
            .unwrap()
            .join("keel-scope-unit-outside.txt");
        std::fs::write(&outside_file, "x").unwrap();
        let ep = |p: &Path, outside| event(&p.to_string_lossy(), outside);
        let events = [
            ep(&root.join("src/a.rs"), false),
            ep(&root.join("doc.md"), false),
            ep(&outside_file, true),
        ];
        // not a git work tree: existing event paths count
        let r = check(
            &root,
            Some(&scope(&["src/**"], &[])),
            &Changes::default(),
            &events,
            false,
        )
        .unwrap();
        assert_eq!(r.violations.len(), 2, "{:?}", r.violations);
        assert!(r.violations.iter().any(|v| v.starts_with("doc.md")));
        assert!(r
            .violations
            .iter()
            .any(|v| v.ends_with("keel-scope-unit-outside.txt (outside the project)")));
    }

    #[test]
    fn an_event_path_that_was_not_stored_is_not_checked() {
        let root = Path::new("/p");
        let events = [EventPath {
            abs: String::new(),
            outside: true,
        }];
        let r = check(
            root,
            Some(&scope(&["src/**"], &[])),
            &Changes {
                git_ok: true,
                ..Changes::default()
            },
            &events,
            true,
        )
        .unwrap();
        assert!(r.violations.is_empty(), "{:?}", r.violations);
    }

    #[test]
    fn a_vanished_event_path_does_not_count() {
        let d = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(d.path()).unwrap();
        let events = [event(&root.join("gone.md").to_string_lossy(), false)];
        let r = check(
            &root,
            Some(&scope(&["src/**"], &[])),
            &Changes::default(),
            &events,
            false,
        )
        .unwrap();
        assert!(r.violations.is_empty(), "{:?}", r.violations);
    }

    #[test]
    fn a_failing_git_with_a_base_is_a_violation_only_when_a_scope_is_set() {
        let root = Path::new("/p");
        let failed = Changes::default();
        let with = check(root, Some(&scope(&["src/**"], &[])), &failed, &[], true).unwrap();
        assert_eq!(with.violations.len(), 1);
        assert!(with.violations[0].contains("git could not compare"));
        let no_base = check(root, Some(&scope(&["src/**"], &[])), &failed, &[], false).unwrap();
        assert!(no_base.violations.is_empty());
        let no_scope = check(root, None, &failed, &[], true).unwrap();
        assert!(no_scope.violations.is_empty());
    }

    #[test]
    fn relative_paths_refuse_dots_and_foreign_roots() {
        let root = Path::new("/p");
        assert_eq!(
            relative_to_root(root, "/p/src/a.rs").as_deref(),
            Some("src/a.rs")
        );
        assert_eq!(relative_to_root(root, "/p/src/../../x"), None);
        assert_eq!(relative_to_root(root, "/q/src/a.rs"), None);
        assert_eq!(relative_to_root(root, "src/a.rs"), None);
        assert_eq!(relative_to_root(root, "/p").as_deref(), Some(""));
    }

    #[test]
    fn locate_follows_symlinks_and_dotdot_and_flags_outside() {
        let d = tempfile::tempdir().unwrap();
        let base = std::fs::canonicalize(d.path()).unwrap();
        let root = base.join("proj");
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/a.rs"), "x").unwrap();
        std::os::unix::fs::symlink(&root, base.join("link")).unwrap();
        let at = locate(&root, &root, &base.join("link/src/a.rs").to_string_lossy());
        assert_eq!(at.abs, root.join("src/a.rs").to_string_lossy());
        assert!(!at.outside);
        let at = locate(&root, &root.join("src"), "../src/a.rs");
        assert_eq!(at.abs, root.join("src/a.rs").to_string_lossy());
        let at = locate(
            &root,
            &root,
            &root.join("src/../../x.txt").to_string_lossy(),
        );
        assert!(at.outside);
        // a missing directory followed by `..` escapes lexically
        let at = locate(
            &root,
            &root,
            &root.join("nodir/../../x.txt").to_string_lossy(),
        );
        assert_eq!(at.abs, base.join("x.txt").to_string_lossy());
        assert!(at.outside);
        // a file that no longer exists resolves through its parent
        let at = locate(
            &root,
            &root,
            &base.join("link/src/new.rs").to_string_lossy(),
        );
        assert_eq!(at.abs, root.join("src/new.rs").to_string_lossy());
        // a symlink inside the project that points out is outside
        std::os::unix::fs::symlink(base.join("elsewhere"), root.join("src/out")).unwrap();
        std::fs::write(base.join("elsewhere"), "x").unwrap();
        assert!(locate(&root, &root, "src/out").outside);
    }
}
