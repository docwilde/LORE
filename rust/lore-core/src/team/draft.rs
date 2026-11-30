//! Build an explicitly selected, reviewable draft from the local LORE store.
use super::{encode, review_text, Batch, Destination, Record, BATCH_BYTES, PAGE_RECORDS};
use crate::{config, files, store, Error, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Deserialize;
use serde_json::Value;
use std::{collections::BTreeMap, env, path::Path, time::Duration};
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Selection {
    #[serde(default)]
    sessions: Vec<Session>,
    #[serde(default)]
    beliefs: Vec<String>,
    #[serde(default)]
    skills: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Session {
    session_id: String,
    title: String,
    summary: String,
    #[serde(default)]
    messages: Vec<u32>,
}

fn session_record(conn: &Connection, session: &Session, slug: &str) -> Result<Record> {
    let exists = conn
        .query_row(
            "SELECT 1 FROM sessions WHERE session_id=? AND project=?",
            params![session.session_id, slug],
            |_| Ok(()),
        )
        .optional()?
        .is_some();
    if !exists {
        return Err(Error::NoMatch);
    }
    review_text(&session.summary, 4096)?;
    let mut summary = session.summary.clone();
    let mut offsets = session.messages.clone();
    offsets.sort_unstable();
    offsets.dedup();
    if offsets.len() != session.messages.len() || offsets.len() > 8 {
        return Err(Error::InvalidRequest);
    }
    let mut stmt = conn.prepare(
        "SELECT project, role, CASE WHEN length(CAST(content AS BLOB)) <= 4096 THEN content END
         FROM msg WHERE session_id=? ORDER BY rowid LIMIT 1 OFFSET ?",
    )?;
    for offset in offsets {
        let (project, role, content): (String, String, Option<String>) = stmt
            .query_row(params![session.session_id, offset], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .optional()?
            .ok_or(Error::NoMatch)?;
        if project != slug || !matches!(role.as_str(), "user" | "assistant") {
            return Err(Error::Untrusted);
        }
        let content = content.ok_or(Error::TooLarge)?;
        review_text(&content, 4096)?;
        summary.push_str(&format!("\n\n{role}: {content}"));
        review_text(&summary, 4096)?;
    }
    Ok(Record::Session {
        id: Uuid::new_v4().to_string(),
        title: session.title.clone(),
        summary,
    })
}

fn belief_record(
    conn: &Connection,
    uid: &str,
    slug: &str,
    sessions: &BTreeMap<&str, String>,
) -> Result<Record> {
    review_text(uid, 128)?;
    let (id, claim): (i64, String) = conn
        .query_row(
            "SELECT id,claim FROM beliefs WHERE uid=? AND subject=? AND status='active'",
            params![uid, format!("project:{slug}")],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?
        .ok_or(Error::NoMatch)?;
    let mut stmt = conn.prepare(
        "SELECT 1 FROM belief_evidence WHERE belief_id=? AND session_id=? AND project=? LIMIT 1",
    )?;
    let mut evidence = Vec::new();
    for (session, record) in sessions {
        if stmt.exists(params![id, session, slug])? {
            evidence.push(record.clone());
        }
    }
    Ok(Record::Belief {
        id: Uuid::new_v4().to_string(),
        claim,
        evidence,
    })
}

pub(super) fn build(destination: &Destination, path: &Path) -> Result<Value> {
    let cwd = env::current_dir()?;
    let raw = files::read_regular(&cwd.join(path), BATCH_BYTES)?;
    let selection: Selection = serde_json::from_slice(&raw).map_err(|_| Error::InvalidRequest)?;
    let count = selection.sessions.len() + selection.beliefs.len() + selection.skills.len();
    if !(1..=PAGE_RECORDS).contains(&count) {
        return Err(Error::InvalidRequest);
    }
    let cfg = config::Config::from_env(Duration::from_secs(3))?;
    let mut records = Vec::with_capacity(count);
    if !selection.sessions.is_empty() || !selection.beliefs.is_empty() {
        let mut conn = store::read_only(&cfg)?;
        let tx = conn.transaction()?;
        let slug = config::project_slug(&cwd);
        let mut sessions = BTreeMap::new();
        for session in &selection.sessions {
            review_text(&session.session_id, 128)?;
            let record = session_record(&tx, session, &slug)?;
            if sessions
                .insert(session.session_id.as_str(), record.id().to_owned())
                .is_some()
            {
                return Err(Error::InvalidRequest);
            }
            records.push(record);
        }
        let mut beliefs = std::collections::BTreeSet::new();
        for uid in &selection.beliefs {
            if !beliefs.insert(uid) {
                return Err(Error::InvalidRequest);
            }
            records.push(belief_record(&tx, uid, &slug, &sessions)?);
        }
        tx.commit()?;
    }
    let mut skills = std::collections::BTreeSet::new();
    for name in selection.skills {
        if name.len() > 64 || !config::valid_skill_name(&name) || !skills.insert(name.clone()) {
            return Err(Error::InvalidRequest);
        }
        let raw = files::read_regular(&cfg.skills.join(&name).join("SKILL.md"), 8192)?;
        let body = String::from_utf8(raw).map_err(|_| Error::InvalidRequest)?;
        records.push(Record::Skill {
            id: Uuid::new_v4().to_string(),
            name,
            body,
        });
    }
    let batch = Batch {
        version: 1,
        project_key: destination.project_key.clone(),
        records,
    };
    batch.validate(&destination.project_key)?;
    if encode(&batch)?.len() > BATCH_BYTES {
        return Err(Error::TooLarge);
    }
    serde_json::to_value(batch).map_err(|_| Error::InvalidRequest)
}
