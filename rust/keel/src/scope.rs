//! Scope: which files the agent changed, and whether they are allowed.
//!
//! Changed files come from three places: `git diff --name-only <base>`
//! (tracked changes since the approved base commit), untracked files from
//! `git status --porcelain`, and the paths of successful Write/Edit events.
//! `keel.toml` (guarded by the hash check) and `.keel/**` are never counted.
use crate::contract::Scope;
use globset::{GlobBuilder, GlobMatcher, GlobSet, GlobSetBuilder};
use sha2::{Digest, Sha256};
use std::path::Path;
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
    if let Some(status) = git(
        root,
        &[
            "status",
            "--porcelain",
            "-z",
            "--untracked-files=all",
            "--no-renames",
        ],
    ) {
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
    }
    files.extend(untracked.iter().cloned());

    let mut hasher = Sha256::new();
    if let Some(full) = git(
        root,
        &[
            "diff",
            "--no-renames",
            "--relative",
            "--no-color",
            base,
            "--",
        ],
    ) {
        let cap = 8 * 1024 * 1024;
        hasher.update(&full[..full.len().min(cap)]);
        hasher.update(full.len().to_le_bytes());
    }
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

/// Make an event path relative to the project root. `None` when the path is
/// outside the root (outside paths are reported as they are by the caller).
pub fn relative_to_root(root: &Path, path: &str) -> Option<String> {
    let p = Path::new(path);
    if p.is_absolute() {
        p.strip_prefix(root)
            .ok()
            .map(|r| r.to_string_lossy().replace('\\', "/"))
    } else {
        let s = path.trim_start_matches("./").replace('\\', "/");
        if s == ".." || s.starts_with("../") {
            None
        } else {
            Some(s)
        }
    }
}

#[derive(Debug, Clone)]
pub struct ScopeReport {
    pub configured: bool,
    /// `path (reason)` lines.
    pub violations: Vec<String>,
    pub changed: Vec<String>,
}

/// Merge git changes with the paths written by Write/Edit events and check
/// them against the scope. Event paths outside the root count as violations
/// when a scope is configured.
pub fn check(
    root: &Path,
    scope: Option<&Scope>,
    changes: &Changes,
    event_paths: &[String],
) -> Result<ScopeReport, String> {
    let mut changed: Vec<String> = changes.files.clone();
    let mut outside: Vec<String> = Vec::new();
    for p in event_paths {
        match relative_to_root(root, p) {
            Some(rel) if !is_ignored(&rel) && !rel.is_empty() => changed.push(rel),
            Some(_) => {}
            None => outside.push(p.clone()),
        }
    }
    changed.sort();
    changed.dedup();
    let Some(scope) = scope else {
        return Ok(ScopeReport {
            configured: false,
            violations: Vec::new(),
            changed,
        });
    };
    let compiled = CompiledScope::new(scope)?;
    let mut violations: Vec<String> = changed
        .iter()
        .filter_map(|p| compiled.violation(p).map(|why| format!("{p} ({why})")))
        .collect();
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

    #[test]
    fn event_paths_outside_the_root_are_violations() {
        let root = Path::new("/p");
        let r = check(
            root,
            Some(&scope(&["src/**"], &[])),
            &Changes::default(),
            &[
                "/p/src/a.rs".into(),
                "/etc/passwd".into(),
                "/p/doc.md".into(),
            ],
        )
        .unwrap();
        assert_eq!(r.violations.len(), 2);
        assert!(r.violations.iter().any(|v| v.starts_with("doc.md")));
        assert!(r.violations.iter().any(|v| v.starts_with("/etc/passwd")));
    }
}
