//! Steps: the part of the plan the agent may change.
//!
//! A step is never done because the agent says so: it is done when every spec
//! it links passes at the latest evaluation. Each change appends an amendment
//! (iteration, action, detail, reason); `split`, `drop` and `relink` require a
//! reason. Steps may only link specs that exist in the approved contract.
use crate::state::{Db, Step};
use crate::util::{cut_chars, scrub_cut};
use crate::{Error, Result};
use std::collections::HashMap;

const MAX_TITLE: usize = 200;
const MAX_REASON: usize = 500;
const MAX_FILES: usize = 50;

pub struct Stamp<'a> {
    pub known_specs: &'a [String],
    pub iteration: u32,
    pub now: i64,
}

fn clean_specs(stamp: &Stamp, specs: &[String]) -> Result<Vec<String>> {
    let mut out: Vec<String> = Vec::new();
    for s in specs.iter().map(|s| s.trim()).filter(|s| !s.is_empty()) {
        if !stamp.known_specs.iter().any(|k| k == s) {
            return Err(Error(format!(
                "unknown spec {s}; the approved specs are: {}",
                stamp.known_specs.join(", ")
            )));
        }
        if !out.iter().any(|o| o == s) {
            out.push(s.to_string());
        }
    }
    if out.is_empty() {
        return Err(Error(
            "a step must link at least one spec (--spec S1[,S2])".into(),
        ));
    }
    Ok(out)
}

fn clean_title(title: &str) -> Result<String> {
    let t = scrub_cut(
        &title.split_whitespace().collect::<Vec<_>>().join(" "),
        MAX_TITLE,
    );
    if t.is_empty() {
        return Err(Error("a step needs a title".into()));
    }
    Ok(t)
}

fn clean_files(files: &[String]) -> Vec<String> {
    files
        .iter()
        .map(|f| f.trim())
        .filter(|f| !f.is_empty())
        .take(MAX_FILES)
        .map(|f| cut_chars(f, 200))
        .collect()
}

fn require_reason(action: &str, reason: &str) -> Result<String> {
    let r = scrub_cut(reason.trim(), MAX_REASON);
    if r.is_empty() {
        return Err(Error(format!("`plan {action}` requires --reason")));
    }
    Ok(r)
}

fn next_id(db: &Db) -> Result<(String, i64)> {
    let seq = db.next_step_seq()?;
    Ok((format!("T{seq}"), seq))
}

fn open_step(db: &Db, id: &str) -> Result<Step> {
    let s = db.step(id)?.ok_or_else(|| Error(format!("no step {id}")))?;
    if !s.is_open() {
        return Err(Error(format!("step {id} is {}, not open", s.status)));
    }
    Ok(s)
}

pub fn add(
    db: &mut Db,
    stamp: &Stamp,
    title: &str,
    specs: &[String],
    files: &[String],
    reason: &str,
) -> Result<Step> {
    let title = clean_title(title)?;
    let specs = clean_specs(stamp, specs)?;
    let files = clean_files(files);
    let reason = scrub_cut(reason.trim(), MAX_REASON);
    db.atomically(|db| {
        let (id, seq) = next_id(db)?;
        let step = Step {
            id: id.clone(),
            seq,
            title: title.clone(),
            specs: specs.clone(),
            files: files.clone(),
            status: "open".into(),
            parent: None,
        };
        db.insert_step(&step, stamp.iteration, stamp.now)?;
        db.insert_amendment(
            stamp.now,
            stamp.iteration,
            &id,
            "add",
            &format!(
                "{id} \"{title}\" specs={} files={}",
                specs.join(","),
                files.join(",")
            ),
            &reason,
        )?;
        Ok(step)
    })
}

/// One child of a split: a title and the specs it links.
pub struct Child {
    pub title: String,
    pub specs: Vec<String>,
}

pub fn split(
    db: &mut Db,
    stamp: &Stamp,
    id: &str,
    children: &[Child],
    reason: &str,
) -> Result<Vec<Step>> {
    let reason = require_reason("split", reason)?;
    if children.len() < 2 {
        return Err(Error(
            "a split needs at least two --new \"TITLE=S1,S2\" parts".into(),
        ));
    }
    let parent = open_step(db, id)?;
    let mut cleaned: Vec<(String, Vec<String>)> = Vec::new();
    for c in children {
        cleaned.push((clean_title(&c.title)?, clean_specs(stamp, &c.specs)?));
    }
    db.atomically(|db| {
        let mut made = Vec::new();
        for (title, specs) in &cleaned {
            let (cid, seq) = next_id(db)?;
            let step = Step {
                id: cid,
                seq,
                title: title.clone(),
                specs: specs.clone(),
                files: parent.files.clone(),
                status: "open".into(),
                parent: Some(parent.id.clone()),
            };
            db.insert_step(&step, stamp.iteration, stamp.now)?;
            made.push(step);
        }
        db.set_step_status(&parent.id, "split")?;
        let detail = format!(
            "{} -> {}",
            parent.id,
            made.iter()
                .map(|s| format!("{} \"{}\" [{}]", s.id, s.title, s.specs.join(",")))
                .collect::<Vec<_>>()
                .join("; ")
        );
        db.insert_amendment(
            stamp.now,
            stamp.iteration,
            &parent.id,
            "split",
            &detail,
            &reason,
        )?;
        Ok(made)
    })
}

pub fn drop_step(db: &mut Db, stamp: &Stamp, id: &str, reason: &str) -> Result<()> {
    let reason = require_reason("drop", reason)?;
    let step = open_step(db, id)?;
    db.atomically(|db| {
        db.set_step_status(&step.id, "dropped")?;
        db.insert_amendment(
            stamp.now,
            stamp.iteration,
            &step.id,
            "drop",
            &format!("{} \"{}\" [{}]", step.id, step.title, step.specs.join(",")),
            &reason,
        )
    })
}

pub fn relink(db: &mut Db, stamp: &Stamp, id: &str, specs: &[String], reason: &str) -> Result<()> {
    let reason = require_reason("relink", reason)?;
    let step = open_step(db, id)?;
    let specs = clean_specs(stamp, specs)?;
    db.atomically(|db| {
        db.set_step_specs(&step.id, &specs)?;
        db.insert_amendment(
            stamp.now,
            stamp.iteration,
            &step.id,
            "relink",
            &format!(
                "{}: [{}] -> [{}]",
                step.id,
                step.specs.join(","),
                specs.join(",")
            ),
            &reason,
        )
    })
}

/// `open`, `done`, `dropped` or `split`. A step is done iff every spec it
/// links passed at the latest evaluation.
pub fn step_state(step: &Step, latest: &HashMap<String, bool>) -> &'static str {
    match step.status.as_str() {
        "dropped" => "dropped",
        "split" => "split",
        _ => {
            if !step.specs.is_empty()
                && step
                    .specs
                    .iter()
                    .all(|s| latest.get(s).copied().unwrap_or(false))
            {
                "done"
            } else {
                "open"
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::Paths;

    fn db() -> (tempfile::TempDir, Db) {
        let d = tempfile::tempdir().unwrap();
        let p = Paths::new(d.path().join("p"), d.path().join("s"));
        let db = Db::open(&p, 500).unwrap();
        (d, db)
    }

    fn known() -> Vec<String> {
        vec!["S1".into(), "S2".into(), "S3".into()]
    }

    fn stamp(k: &[String]) -> Stamp<'_> {
        Stamp {
            known_specs: k,
            iteration: 2,
            now: 50,
        }
    }

    #[test]
    fn add_links_known_specs_and_logs_an_amendment() {
        let (_d, mut db) = db();
        let k = known();
        let s = add(
            &mut db,
            &stamp(&k),
            "Parser",
            &["S1".into(), "S2".into()],
            &["src/a.rs".into()],
            "",
        )
        .unwrap();
        assert_eq!(s.id, "T1");
        let am = db.amendments().unwrap();
        assert_eq!(am.len(), 1);
        assert_eq!((am[0].iteration, am[0].action.as_str()), (2, "add"));
        assert!(am[0].detail.contains("S1,S2"));
    }

    #[test]
    fn unknown_specs_are_refused() {
        let (_d, mut db) = db();
        let k = known();
        let e = add(&mut db, &stamp(&k), "x", &["S9".into()], &[], "").unwrap_err();
        assert!(e.0.contains("unknown spec S9"));
        assert!(db.steps().unwrap().is_empty());
        assert!(db.amendments().unwrap().is_empty());
        assert!(add(&mut db, &stamp(&k), "x", &[], &[], "").is_err());
    }

    #[test]
    fn split_drop_relink_need_a_reason() {
        let (_d, mut db) = db();
        let k = known();
        add(
            &mut db,
            &stamp(&k),
            "A",
            &["S1".into(), "S2".into()],
            &[],
            "",
        )
        .unwrap();
        let kids = vec![
            Child {
                title: "A1".into(),
                specs: vec!["S1".into()],
            },
            Child {
                title: "A2".into(),
                specs: vec!["S2".into()],
            },
        ];
        assert!(split(&mut db, &stamp(&k), "T1", &kids, "").is_err());
        assert!(drop_step(&mut db, &stamp(&k), "T1", "  ").is_err());
        assert!(relink(&mut db, &stamp(&k), "T1", &["S1".into()], "").is_err());
        assert_eq!(db.amendments().unwrap().len(), 1);
        let made = split(&mut db, &stamp(&k), "T1", &kids, "needs two commits").unwrap();
        assert_eq!(
            made.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(),
            ["T2", "T3"]
        );
        assert_eq!(db.step("T1").unwrap().unwrap().status, "split");
        assert_eq!(made[0].parent.as_deref(), Some("T1"));
        relink(
            &mut db,
            &stamp(&k),
            "T2",
            &["S1".into(), "S3".into()],
            "also covers S3",
        )
        .unwrap();
        drop_step(&mut db, &stamp(&k), "T3", "out of scope for this ticket").unwrap();
        let am = db.amendments().unwrap();
        assert_eq!(
            am.iter().map(|a| a.action.as_str()).collect::<Vec<_>>(),
            ["add", "split", "relink", "drop"]
        );
        assert!(am.iter().skip(1).all(|a| !a.reason.is_empty()));
    }

    #[test]
    fn dropped_and_split_steps_cannot_be_changed_again() {
        let (_d, mut db) = db();
        let k = known();
        add(&mut db, &stamp(&k), "A", &["S1".into()], &[], "").unwrap();
        drop_step(&mut db, &stamp(&k), "T1", "r").unwrap();
        assert!(drop_step(&mut db, &stamp(&k), "T1", "r").is_err());
        assert!(relink(&mut db, &stamp(&k), "T1", &["S2".into()], "r").is_err());
        assert!(drop_step(&mut db, &stamp(&k), "T7", "r").is_err());
    }

    #[test]
    fn a_step_is_done_only_when_all_its_specs_pass() {
        let step = Step {
            id: "T1".into(),
            seq: 1,
            title: "t".into(),
            specs: vec!["S1".into(), "S2".into()],
            files: vec![],
            status: "open".into(),
            parent: None,
        };
        let mut latest = HashMap::new();
        assert_eq!(step_state(&step, &latest), "open");
        latest.insert("S1".to_string(), true);
        latest.insert("S2".to_string(), false);
        assert_eq!(step_state(&step, &latest), "open");
        latest.insert("S2".to_string(), true);
        assert_eq!(step_state(&step, &latest), "done");
    }

    #[test]
    fn titles_and_reasons_are_scrubbed() {
        let (_d, mut db) = db();
        let k = known();
        let s = add(
            &mut db,
            &stamp(&k),
            "use Authorization: Bearer abcdefghijklmnopqrstuvwxyz123456 here",
            &["S1".into()],
            &[],
            "",
        )
        .unwrap();
        assert!(!s.title.contains("abcdefghijklmnopqrstuvwxyz123456"));
    }
}
