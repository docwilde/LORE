//! Opt-in project file map; no automatic scan or inferred facts.
use crate::{
    config::{project_identity_root, project_slug, valid_slug, Config},
    files,
    gate::{self, Authority},
    memory, Error, Result,
};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
pub const SEP: &str = " — ";
pub fn path(cfg: &Config, slug: &str) -> Result<PathBuf> {
    if !valid_slug(slug) {
        return Err(Error::UnsafePath);
    }
    Ok(cfg.root.join("filemap").join(format!("{slug}.md")))
}
pub fn normalize_map_path(value: &str, root: Option<&Path>) -> String {
    let path = Path::new(value);
    if path.is_absolute() {
        if let Some(root) = root {
            if let Ok(relative) = path.strip_prefix(root) {
                return if relative.as_os_str().is_empty() {
                    ".".into()
                } else {
                    relative.to_string_lossy().into_owned()
                };
            }
        }
    }
    value.into()
}
pub fn entries_for(cfg: &Config, slug: &str) -> Result<Vec<(String, String)>> {
    Ok(memory::read_entries(&path(cfg, slug)?)?
        .iter()
        .map(|entry| {
            let (path, purpose) = entry.split_once(SEP).unwrap_or((entry.as_str(), ""));
            (path.trim().into(), purpose.trim().into())
        })
        .collect())
}
pub fn show(cfg: &Config, req: &Value) -> Result<Value> {
    let slug = project_slug(gate::cwd(req)?);
    let rows = entries_for(cfg, &slug)?;
    let rows = rows
        .into_iter()
        .map(|(path, purpose)| {
            Ok(json!({"path":crate::scrub::scrub(&path)?,"purpose":crate::scrub::scrub(&purpose)?}))
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(json!({"key":slug,"entries":rows,"cap_chars":cfg.filemap_cap}))
}
pub fn mutate(
    cfg: &Config,
    slug: &str,
    action: &str,
    needle: &str,
    map_path: &str,
    purpose: &str,
    root: Option<&Path>,
    via: &str,
    authority: &Authority,
) -> Result<()> {
    let file = path(cfg, slug)?;
    let _lock = files::Locks::acquire(&cfg.root, &[file], cfg.timeout)?;
    mutate_locked(
        cfg, slug, action, needle, map_path, purpose, root, via, authority,
    )
}
pub(crate) fn mutate_locked(
    cfg: &Config,
    slug: &str,
    action: &str,
    needle: &str,
    map_path: &str,
    purpose: &str,
    root: Option<&Path>,
    via: &str,
    authority: &Authority,
) -> Result<()> {
    if !authority.may_write() {
        return Err(Error::Untrusted);
    }
    let exact = matches!(action, "replace-exact" | "remove-exact");
    let action = match action {
        "replace-exact" => "replace",
        "remove-exact" => "remove",
        other => other,
    };
    let file = path(cfg, slug)?;
    let mut entries = memory::read_entries(&file)?;
    let map_path = normalize_map_path(&gate::one_line(&crate::scrub::scrub(map_path)?), root);
    let purpose = gate::one_line(&crate::scrub::scrub(purpose)?);
    let text = format!("{map_path}{SEP}{purpose}");
    let mut op = action;
    let mut old = None;
    match action {
        // Receiver-only fallback: preserve concurrent alternatives for one path.
        "add-conflict" => {
            if map_path.is_empty() || purpose.is_empty() {
                return Err(Error::InvalidRequest);
            }
            if entries
                .iter()
                .any(|entry| entry.to_lowercase() == text.to_lowercase())
            {
                return Ok(());
            }
            entries.push(text.clone());
            op = "add";
        }
        "add" => {
            if map_path.is_empty() || purpose.is_empty() {
                return Err(Error::InvalidRequest);
            }
            // A path that is partly redacted can stand for several files.
            let redacted = map_path.contains("[REDACTED:");
            if let Some(index) = entries.iter().position(|entry| {
                let path = entry.split_once(SEP).map_or(entry.as_str(), |(path, _)| path);
                let (held, new) = if redacted { (entry, &text) } else { (&path.trim().to_owned(), &map_path) };
                held.to_lowercase() == new.to_lowercase()
            }) {
                if entries[index].to_lowercase() == text.to_lowercase() {
                    return Ok(());
                }
                old = Some(entries[index].clone());
                entries[index] = text.clone();
                op = "replace";
            } else {
                entries.push(text.clone());
            }
        }
        "replace" | "remove" => {
            // As in memory: an exact key missing means the file changed since
            // it was resolved; a substring missing is the caller's match.
            let index = if exact {
                entries.iter().position(|entry| entry == needle).ok_or(Error::Changed)?
            } else {
                memory::named_entry(&entries, needle)?
            };
            old = Some(entries[index].clone());
            if action == "remove" {
                entries.remove(index);
            } else {
                entries[index] = text.clone();
            }
        }
        _ => return Err(Error::InvalidRequest),
    }
    memory::write_entries(&file, &entries, cfg.filemap_cap)?;
    if let Some(old) = &old {
        gate::forget(cfg, "filemap", slug, old)?;
    }
    if action != "remove" {
        gate::record(cfg, "filemap", slug, &text, via, None, authority, None)?;
    }
    let payload = match op {
        "add" => json!({"text":text,"via":via,"writer":authority.writer()}),
        "replace" => {
            json!({"old_key":gate::entry_key("filemap",slug,old.as_deref().unwrap()),"text":text,"via":via,"writer":authority.writer()})
        }
        _ => json!({"key":gate::entry_key("filemap",slug,old.as_deref().unwrap())}),
    };
    gate::append_file_op(cfg, "filemap", op, Some(slug), &payload)
        .map_err(|_| Error::MayHaveApplied)
}
pub fn action(cfg: &Config, req: &Value, authority: &Authority) -> Result<Value> {
    let cwd = gate::cwd(req)?;
    let slug = project_slug(cwd);
    let action = req["action"]
        .as_str()
        .filter(|action| matches!(*action, "add" | "replace" | "remove"))
        .ok_or(Error::InvalidRequest)?;
    let needle = req
        .get("match")
        .map_or(Some(""), Value::as_str)
        .ok_or(Error::InvalidRequest)?;
    let path = req
        .get("path")
        .map_or(Some(""), Value::as_str)
        .ok_or(Error::InvalidRequest)?;
    let purpose = req
        .get("purpose")
        .map_or(Some(""), Value::as_str)
        .ok_or(Error::InvalidRequest)?;
    // An empty substring matches every row; see memory::direct_action.
    if action != "add" && needle.trim().is_empty() {
        return Err(Error::InvalidRequest);
    }
    if !authority.may_write() {
        let id = gate::stage(
            cfg,
            &json!({"kind":"filemap","action":action,"project":slug,"path":path,"purpose":purpose,"match":needle}),
            authority,
        )?;
        return Ok(json!({"status":"staged","pid":id}));
    }
    let file = self::path(cfg, &slug)?;
    let _lock = files::Locks::acquire(&cfg.root, &[file.clone()], cfg.timeout)?;
    memory::observe_file_write(&[file], || {
        mutate_locked(
            cfg,
            &slug,
            action,
            needle,
            path,
            purpose,
            Some(&project_identity_root(cwd)),
            "direct",
            authority,
        )
    })
    .map(memory::report_file_write)
}

#[cfg(test)]
mod tests {
    #[test]
    fn landed_filemap_with_failed_enabled_log_reports_partial_effect() {
        let temp = tempfile::tempdir().unwrap();
        let mut cfg = Config::for_root(temp.path().join("lore"));
        cfg.sync.enabled = true;
        cfg.sync.classes = ["filemap".into()].into_iter().collect();
        files::private_dir(&cfg.root).unwrap();
        std::fs::write(cfg.root.join("state.db"), b"owned corrupt fixture").unwrap();
        let auth = Authority::HumanReview {
            agent: "fixture".into(),
            engine: "codex".into(),
        };
        let result = action(
            &cfg,
            &json!({"cwd":temp.path(),"action":"add","path":"src.rs","purpose":"owned fixture"}),
            &auth,
        )
        .unwrap();
        assert_eq!(result["status"], "refused");
        assert_eq!(result["applied"], true);
        assert_eq!(result["error"], "may_have_applied");
        assert_eq!(
            entries_for(&cfg, &project_slug(temp.path())).unwrap(),
            [("src.rs".into(), "owned fixture".into())]
        );
    }

    use super::*;
    #[test]
    fn keyed_update_and_root_relative_paths_are_canonical() {
        let temp = tempfile::tempdir().unwrap();
        let cfg = Config::for_root(temp.path().join("lore"));
        let authority = Authority::Interactive {
            agent: "fixture".into(),
            engine: "codex".into(),
        };
        let root = temp.path().join("repo");
        let file = root.join("data.json");
        mutate(
            &cfg,
            "project",
            "add",
            "",
            file.to_str().unwrap(),
            "first",
            Some(&root),
            "direct",
            &authority,
        )
        .unwrap();
        mutate(
            &cfg,
            "project",
            "add",
            "",
            "data.json",
            "updated",
            Some(&root),
            "direct",
            &authority,
        )
        .unwrap();
        assert_eq!(
            entries_for(&cfg, "project").unwrap(),
            [("data.json".into(), "updated".into())]
        );
        assert_eq!(
            normalize_map_path("host:~/data", Some(&root)),
            "host:~/data"
        );
        assert!(path(&cfg, "../outside").is_err());
    }
    #[test]
    fn rows_whose_path_is_redacted_do_not_replace_each_other() {
        let temp = tempfile::tempdir().unwrap();
        let cfg = Config::for_root(temp.path().join("lore"));
        let authority = Authority::Interactive {
            agent: "fixture".into(),
            engine: "codex".into(),
        };
        let add = |path: &str, purpose: &str| {
            let req = json!({"cwd":temp.path(),"action":"add","path":path,"purpose":purpose});
            assert_eq!(action(&cfg, &req, &authority).unwrap()["status"], "applied");
        };
        add(&format!("cache/{}.bin", "a1".repeat(20)), "first");
        add(&format!("cache/{}.bin", "b2".repeat(20)), "second");
        add(&format!("cache/{}.bin", "b2".repeat(20)), "second");
        let rows = entries_for(&cfg, &project_slug(temp.path())).unwrap();
        assert_eq!(rows.iter().map(|row| row.1.as_str()).collect::<Vec<_>>(), ["first", "second"]);
    }
    #[test]
    fn substring_misses_name_the_match_and_leave_the_map_alone() {
        let temp = tempfile::tempdir().unwrap();
        let cfg = Config::for_root(temp.path().join("lore"));
        let authority = Authority::Interactive {
            agent: "fixture".into(),
            engine: "codex".into(),
        };
        let file = path(&cfg, &project_slug(temp.path())).unwrap();
        files::atomic_write(&file, "- src/a.rs \u{2014} first\n- src/b.rs \u{2014} second\n".as_bytes()).unwrap();
        let before = std::fs::read(&file).unwrap();
        for (verb, needle, expected) in [
            ("replace", "absent", Error::NoMatch),
            ("remove", "absent", Error::NoMatch),
            ("replace", "src/", Error::AmbiguousMatch),
            ("remove", "src/", Error::AmbiguousMatch),
            ("replace", "", Error::InvalidRequest),
            ("remove", " ", Error::InvalidRequest),
        ] {
            let req = json!({"cwd":temp.path(),"action":verb,"match":needle,"path":"src/c.rs","purpose":"third"});
            assert_eq!(action(&cfg, &req, &authority), Err(expected), "{verb} {needle:?}");
            assert_eq!(std::fs::read(&file).unwrap(), before, "{verb} {needle:?}");
        }
    }
}
