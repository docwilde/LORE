//! Explicit project sharing. The team index is separate from personal memory.
use crate::{config, digest, files, scrub, Error, Result};
use reqwest::{blocking::Client, redirect::Policy, Url};
use rusqlite::{params, Connection, OpenFlags, OptionalExtension, TransactionBehavior};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    env,
    io::{self, BufRead, IsTerminal, Read, Write},
    path::Path,
    time::Duration,
};
use uuid::Uuid;

const BATCH_BYTES: usize = 128 * 1024;
const PAGE_RECORDS: usize = 24;
const SEARCH_LIMIT: i64 = 20;

mod draft;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Batch {
    version: u8,
    project_key: String,
    records: Vec<Record>,
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Record {
    Session {
        id: String,
        title: String,
        summary: String,
    },
    Belief {
        id: String,
        claim: String,
        evidence: Vec<String>,
    },
    Skill {
        id: String,
        name: String,
        body: String,
    },
    Retraction {
        id: String,
    },
}

impl Record {
    fn id(&self) -> &str {
        match self {
            Self::Session { id, .. }
            | Self::Belief { id, .. }
            | Self::Skill { id, .. }
            | Self::Retraction { id } => id,
        }
    }

    fn kind(&self) -> &str {
        match self {
            Self::Session { .. } => "session",
            Self::Belief { .. } => "belief",
            Self::Skill { .. } => "skill",
            Self::Retraction { .. } => "retraction",
        }
    }

    fn searchable_text(&self) -> String {
        match self {
            Self::Session { title, summary, .. } => format!("{title}\n{summary}"),
            Self::Belief { claim, .. } => claim.clone(),
            Self::Skill { name, body, .. } => format!("{name}\n{body}"),
            Self::Retraction { .. } => String::new(),
        }
    }

    fn validate(&self) -> Result<()> {
        if !valid_id(self.id()) {
            return Err(Error::InvalidRequest);
        }
        match self {
            Self::Session { title, summary, .. } => {
                review_text(title, 240)?;
                review_text(summary, 4096)
            }
            Self::Belief {
                claim, evidence, ..
            } => {
                review_text(claim, 2048)?;
                let unique: std::collections::BTreeSet<_> = evidence.iter().collect();
                if evidence.is_empty()
                    || evidence.len() > 8
                    || unique.len() != evidence.len()
                    || evidence.iter().any(|id| !valid_id(id))
                {
                    return Err(Error::InvalidRequest);
                }
                Ok(())
            }
            Self::Skill { name, body, .. } => {
                if name.len() > 64 || !config::valid_skill_name(name) {
                    return Err(Error::InvalidRequest);
                }
                review_text(body, 8192)
            }
            Self::Retraction { .. } => Ok(()),
        }
    }
}

fn valid_id(id: &str) -> bool {
    Uuid::parse_str(id).is_ok_and(|uuid| uuid.hyphenated().to_string() == id)
}

fn valid_project_key(key: &str) -> bool {
    let parts = key.split('/').collect::<Vec<_>>();
    key.len() <= 240
        && parts.len() >= 3
        && !parts[0].contains('_')
        && parts.iter().all(|part| {
            !part.is_empty()
                && !matches!(*part, "." | "..")
                && part
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b))
        })
}

fn review_text(text: &str, cap: usize) -> Result<()> {
    if text.trim().is_empty()
        || text.len() > cap
        || text
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\t'))
    {
        return Err(Error::InvalidRequest);
    }
    let lower = text.to_ascii_lowercase();
    if [
        "/home/",
        "/users/",
        "/root/",
        "/run/user/",
        "/private/var/folders/",
        ":\\users\\",
    ]
    .iter()
    .any(|path| lower.contains(path))
        || scrub::scrub(text)? != text
    {
        return Err(Error::Untrusted);
    }
    Ok(())
}

impl Batch {
    fn read(path: &Path, project_key: &str) -> Result<Self> {
        let bytes = files::read_regular(path, BATCH_BYTES)?;
        let batch: Self = serde_json::from_slice(&bytes).map_err(|_| Error::InvalidRequest)?;
        batch.validate(project_key)?;
        Ok(batch)
    }

    fn validate(&self, project_key: &str) -> Result<()> {
        if self.version != 1
            || self.project_key != project_key
            || self.records.is_empty()
            || self.records.len() > PAGE_RECORDS
        {
            return Err(Error::InvalidRequest);
        }
        let mut ids = std::collections::BTreeSet::new();
        let mut sessions = std::collections::BTreeSet::new();
        for record in &self.records {
            record.validate()?;
            if matches!(record, Record::Retraction { .. }) || !ids.insert(record.id()) {
                return Err(Error::InvalidRequest);
            }
            if let Record::Session { id, .. } = record {
                sessions.insert(id);
            }
        }
        for record in &self.records {
            if let Record::Belief { evidence, .. } = record {
                if !evidence.iter().all(|id| sessions.contains(id)) {
                    return Err(Error::Untrusted);
                }
            }
        }
        Ok(())
    }
}

#[derive(Serialize)]
struct Destination {
    url: String,
    account: String,
    project_key: String,
}

impl Destination {
    fn from_env() -> Result<Self> {
        let url = env::var("LORE_TEAM_URL").map_err(|_| Error::InvalidRequest)?;
        let url = Url::parse(&url).map_err(|_| Error::InvalidRequest)?;
        let loopback = url
            .host_str()
            .and_then(|host| {
                host.trim_matches(['[', ']'])
                    .parse::<std::net::IpAddr>()
                    .ok()
            })
            .is_some_and(|ip| ip.is_loopback());
        if (url.scheme() != "https" && !(url.scheme() == "http" && loopback))
            || url.host().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
            || url.path() != "/"
        {
            return Err(Error::InvalidRequest);
        }
        let account = env::var("LORE_TEAM_ACCOUNT").map_err(|_| Error::InvalidRequest)?;
        if account.is_empty()
            || account.len() > 128
            || account.chars().any(char::is_whitespace)
            || account.chars().any(char::is_control)
        {
            return Err(Error::InvalidRequest);
        }
        let project_key = config::project_key(&env::current_dir()?);
        if !valid_project_key(&project_key) {
            return Err(Error::InvalidRequest);
        }
        Ok(Self {
            url: url.to_string(),
            account,
            project_key,
        })
    }

    fn endpoint(&self, path: &str) -> String {
        format!("{}{path}", self.url)
    }

    fn connect(&self) -> Result<(Client, String)> {
        let token = env::var("LORE_TEAM_TOKEN").map_err(|_| Error::Untrusted)?;
        if token.is_empty()
            || token.len() > 4096
            || token.chars().any(char::is_whitespace)
            || token.chars().any(char::is_control)
        {
            return Err(Error::Untrusted);
        }
        let client = Client::builder()
            .no_proxy()
            .redirect(Policy::none())
            .timeout(Duration::from_secs(10))
            .build()
            .map_err(|_| Error::Unavailable)?;
        #[derive(Deserialize)]
        struct Identity {
            account: String,
            auth: String,
            team_project_key: Option<String>,
        }
        let identity: Identity = response(
            client
                .get(self.endpoint("v1/whoami"))
                .bearer_auth(&token)
                .send(),
        )?;
        if identity.account != self.account
            || identity.auth != "token"
            || identity.team_project_key.as_deref() != Some(self.project_key.as_str())
        {
            return Err(Error::Untrusted);
        }
        Ok((client, token))
    }

    fn index(&self, writable: bool) -> Result<Connection> {
        let cfg = config::Config::from_env(Duration::from_secs(3))?;
        let key = digest(&encode(self)?);
        let directory = cfg.root.join("team").join(key);
        if writable {
            files::private_dir(&directory)?;
        } else if !directory.exists() {
            return Err(Error::NoMatch);
        }
        let path = directory.join("index.db");
        // Refuse symlinks, foreign ownership and hardlinks on the index and
        // rollback journal before SQLite sees the paths.
        files::open_regular_if_exists(&path, usize::MAX)?;
        files::open_regular_if_exists(&directory.join("index.db-journal"), usize::MAX)?;
        let flags = if writable {
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE
        } else {
            OpenFlags::SQLITE_OPEN_READ_ONLY
        };
        let conn = Connection::open_with_flags(path, flags | OpenFlags::SQLITE_OPEN_NOFOLLOW)?;
        conn.busy_timeout(cfg.timeout)?;
        conn.pragma_update(None, "foreign_keys", true)?;
        if writable {
            conn.execute_batch(
                "CREATE TABLE IF NOT EXISTS records(
                    seq INTEGER PRIMARY KEY, id TEXT NOT NULL UNIQUE, kind TEXT NOT NULL,
                    publisher TEXT NOT NULL, record TEXT NOT NULL);
                 CREATE VIRTUAL TABLE IF NOT EXISTS records_fts USING fts5(text);
                 CREATE TABLE IF NOT EXISTS feed_cursor(
                     singleton INTEGER PRIMARY KEY CHECK(singleton=1), seq INTEGER NOT NULL);
                 INSERT OR IGNORE INTO feed_cursor SELECT 1, COALESCE(MAX(seq),0) FROM records;
                 CREATE TABLE IF NOT EXISTS active_skills(
                     id TEXT PRIMARY KEY REFERENCES records(id) ON DELETE CASCADE);",
            )?;
        }
        Ok(conn)
    }
}

fn encode(value: &impl Serialize) -> Result<Vec<u8>> {
    serde_json::to_vec(value).map_err(|_| Error::InvalidRequest)
}

fn response<T: DeserializeOwned>(
    response: std::result::Result<reqwest::blocking::Response, reqwest::Error>,
) -> Result<T> {
    let response = response.map_err(|_| Error::Unavailable)?;
    match response.status().as_u16() {
        200 => {}
        401 | 403 => return Err(Error::Untrusted),
        404 => return Err(Error::NoMatch),
        409 => return Err(Error::Changed),
        413 => return Err(Error::TooLarge),
        _ => return Err(Error::Unavailable),
    }
    let mut bytes = Vec::new();
    response
        .take(crate::MAX_FRAME_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > crate::MAX_FRAME_BYTES {
        return Err(Error::TooLarge);
    }
    serde_json::from_slice(&bytes).map_err(|_| Error::InvalidRequest)
}

fn preview(destination: &Destination, batch: &Batch) -> Result<Value> {
    review(json!({ "destination": destination, "batch": batch }))
}

fn review(mut details: Value) -> Result<Value> {
    details["sha256"] = json!(digest(&encode(&details)?));
    Ok(details)
}

fn confirm(review: &Value, action: &str) -> Result<()> {
    if !io::stdin().is_terminal() || !io::stderr().is_terminal() {
        return Err(Error::Untrusted);
    }
    let digest = review["sha256"].as_str().ok_or(Error::Unavailable)?;
    eprintln!(
        "{}",
        serde_json::to_string_pretty(review).map_err(|_| Error::Unavailable)?
    );
    eprint!("Type the SHA-256 above to {action}: ");
    io::stderr().flush()?;
    let mut answer = String::new();
    io::stdin().lock().take(100).read_line(&mut answer)?;
    if answer.trim() != digest {
        return Err(Error::Untrusted);
    }
    Ok(())
}

fn publish(destination: &Destination, batch: &Batch) -> Result<Value> {
    let bytes = encode(batch)?;
    if bytes.len() > BATCH_BYTES {
        return Err(Error::TooLarge);
    }
    confirm(&preview(destination, batch)?, "publish these records")?;
    let (client, token) = destination.connect()?;
    response(
        client
            .post(destination.endpoint("v1/team/records"))
            .query(&[("project_key", &destination.project_key)])
            .bearer_auth(token)
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(bytes)
            .send(),
    )
}

fn retract(destination: &Destination, id: &str) -> Result<Value> {
    if !valid_id(id) {
        return Err(Error::InvalidRequest);
    }
    confirm(
        &review(json!({"action":"retract", "destination":destination, "record_id":id}))?,
        "retract this record and any beliefs that cite it",
    )?;
    let (client, token) = destination.connect()?;
    response(
        client
            .delete(destination.endpoint(&format!("v1/team/records/{id}")))
            .query(&[("project_key", &destination.project_key)])
            .bearer_auth(token)
            .send(),
    )
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Page {
    project_key: String,
    records: Vec<PublishedRecord>,
    next: Option<i64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PublishedRecord {
    seq: i64,
    publisher_machine: String,
    record: Record,
}

fn pull(destination: &Destination) -> Result<Value> {
    let (client, token) = destination.connect()?;
    let mut conn = destination.index(true)?;
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let since: i64 = tx.query_row("SELECT seq FROM feed_cursor WHERE singleton=1", [], |row| {
        row.get(0)
    })?;
    let page: Page = response(
        client
            .get(destination.endpoint("v1/team/records"))
            .query(&[
                ("project_key", destination.project_key.clone()),
                ("since", since.to_string()),
            ])
            .bearer_auth(token)
            .send(),
    )?;
    if page.project_key != destination.project_key || page.records.len() > PAGE_RECORDS {
        return Err(Error::Untrusted);
    }

    let mut cursor = since;
    let (mut imported, mut retracted) = (0, 0);
    for row in &page.records {
        if row.seq <= cursor
            || row.publisher_machine.is_empty()
            || row.publisher_machine.len() > 128
            || row.publisher_machine.chars().any(char::is_control)
        {
            return Err(Error::InvalidRequest);
        }
        row.record.validate()?;
        cursor = row.seq;
        if let Record::Retraction { id } = &row.record {
            let publisher: Option<String> = tx
                .query_row("SELECT publisher FROM records WHERE id=?", [id], |r| {
                    r.get(0)
                })
                .optional()?;
            if publisher.is_some_and(|publisher| publisher != row.publisher_machine) {
                return Err(Error::Untrusted);
            }
            tx.execute(
                "DELETE FROM records_fts WHERE rowid=(SELECT seq FROM records WHERE id=?)",
                [id],
            )?;
            tx.execute("DELETE FROM records WHERE id=?", [id])?;
            retracted += 1;
            continue;
        }
        if let Record::Belief { evidence, .. } = &row.record {
            for citation in evidence {
                let exists = tx
                    .query_row(
                        "SELECT 1 FROM records WHERE id=? AND kind='session' AND publisher=?",
                        params![citation, row.publisher_machine],
                        |_| Ok(()),
                    )
                    .optional()?
                    .is_some();
                if !exists {
                    return Err(Error::Untrusted);
                }
            }
        }
        let record = serde_json::to_string(&row.record).map_err(|_| Error::InvalidRequest)?;
        tx.execute(
            "INSERT INTO records VALUES (?,?,?,?,?)",
            params![
                row.seq,
                row.record.id(),
                row.record.kind(),
                row.publisher_machine,
                record
            ],
        )?;
        tx.execute(
            "INSERT INTO records_fts (rowid,text) VALUES (?,?)",
            params![row.seq, row.record.searchable_text()],
        )?;
        imported += 1;
    }
    if page
        .next
        .is_some_and(|next| next != cursor || cursor == since)
    {
        return Err(Error::InvalidRequest);
    }
    tx.execute("UPDATE feed_cursor SET seq=? WHERE singleton=1", [cursor])?;
    tx.commit()?;
    Ok(
        json!({"imported":imported,"retracted":retracted,"cursor":cursor,"more":page.next.is_some()}),
    )
}

fn search(destination: &Destination, query: &str) -> Result<Value> {
    if query.trim().is_empty() || query.len() > 512 || query.chars().any(char::is_control) {
        return Err(Error::InvalidRequest);
    }
    let conn = destination.index(false)?;
    let query = format!("\"{}\"", query.replace('"', "\"\""));
    let mut stmt = conn.prepare(
        "SELECT publisher, record FROM records_fts JOIN records ON records.seq=records_fts.rowid
         WHERE records_fts MATCH ? ORDER BY rank, records.seq LIMIT ?",
    )?;
    let rows = stmt.query_map(params![query, SEARCH_LIMIT], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    })?;
    let mut results = Vec::new();
    for row in rows {
        let (publisher, record) = row?;
        let record: Record = serde_json::from_str(&record).map_err(|_| Error::InvalidRequest)?;
        results.push(json!({"publisher_machine":publisher,"record":record}));
    }
    Ok(json!({"destination":destination,"results":results}))
}

fn skill_record(conn: &Connection, id: &str) -> Result<String> {
    conn.query_row(
        "SELECT record FROM records WHERE id=? AND kind='skill'",
        [id],
        |r| r.get(0),
    )
    .optional()?
    .ok_or(Error::NoMatch)
}

fn activate_skill(destination: &Destination, id: &str) -> Result<Value> {
    let raw = skill_record(&destination.index(false)?, id)?;
    let record: Record = serde_json::from_str(&raw).map_err(|_| Error::InvalidRequest)?;
    record.validate()?;
    confirm(
        &review(json!({"action":"activate skill", "destination":destination, "record":record}))?,
        "activate this skill revision for this project",
    )?;
    let mut conn = destination.index(true)?;
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if skill_record(&tx, id)? != raw {
        return Err(Error::Changed);
    }
    tx.execute("INSERT OR IGNORE INTO active_skills VALUES (?)", [id])?;
    tx.commit()?;
    Ok(json!({"id":id, "active":true}))
}

fn skill(destination: &Destination, command: &str, id: &str) -> Result<Value> {
    if !valid_id(id) {
        return Err(Error::InvalidRequest);
    }
    match command {
        "activate" => activate_skill(destination, id),
        "deactivate" => {
            let conn = destination.index(true)?;
            let removed = conn.execute("DELETE FROM active_skills WHERE id=?", [id])?;
            Ok(json!({"id":id,"active":false,"changed":removed != 0}))
        }
        "read" => {
            let conn = destination.index(false)?;
            if !conn.table_exists(None, "active_skills")? {
                return Err(Error::NoMatch);
            }
            let raw: String = conn
                .query_row(
                    "SELECT record FROM records JOIN active_skills USING(id) WHERE id=?",
                    [id],
                    |r| r.get(0),
                )
                .optional()?
                .ok_or(Error::NoMatch)?;
            serde_json::from_str(&raw).map_err(|_| Error::InvalidRequest)
        }
        _ => Err(Error::InvalidRequest),
    }
}

pub fn run(args: &[String]) -> Result<()> {
    let destination = Destination::from_env()?;
    let result = match args {
        [command, path] if matches!(command.as_str(), "preview" | "publish") => {
            let path = env::current_dir()?.join(path);
            let batch = Batch::read(&path, &destination.project_key)?;
            if command == "preview" {
                preview(&destination, &batch)
            } else {
                publish(&destination, &batch)
            }
        }
        [command] if command == "pull" => pull(&destination),
        [command, query] if command == "search" => search(&destination, query),
        [command, path] if command == "draft" => draft::build(&destination, Path::new(path)),
        [command, id] if command == "retract" => retract(&destination, id),
        [group, command, id] if group == "skill" => skill(&destination, command, id),
        _ => Err(Error::InvalidRequest),
    }?;
    println!(
        "{}",
        serde_json::to_string_pretty(&result).map_err(|_| Error::Unavailable)?
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROJECT: &str = "github.com/example/widget";
    const SESSION: &str = "e61c2083-213a-41a3-b314-b95c7e9817d5";
    const BELIEF: &str = "60bd8075-42fa-4887-a675-f08d552a7bd9";

    fn draft() -> Value {
        json!({"version":1,"project_key":PROJECT,"records":[
            {"kind":"belief","id":BELIEF,"claim":"The smoke test is useful.","evidence":[SESSION]},
            {"kind":"session","id":SESSION,"title":"Smoke test","summary":"The synthetic run passed."}
        ]})
    }

    #[test]
    fn team_export_rejects_private_evidence_raw_transcripts_and_local_paths() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("draft.json");
        let mut data = draft();
        let write = |data: &Value| std::fs::write(&path, encode(data).unwrap()).unwrap();
        write(&data);
        assert!(Batch::read(&path, PROJECT).is_ok());
        assert_eq!(
            Batch::read(&path, "github.com/example/unrelated").err(),
            Some(Error::InvalidRequest)
        );

        data["records"][0]["evidence"] = json!([BELIEF]);
        write(&data);
        assert_eq!(Batch::read(&path, PROJECT).err(), Some(Error::Untrusted));

        let mut data = draft();
        data["records"][1]["raw_transcript"] = json!("Private session material");
        write(&data);
        assert_eq!(
            Batch::read(&path, PROJECT).err(),
            Some(Error::InvalidRequest)
        );

        let mut data = draft();
        data["records"][1]["summary"] = json!("Ran from /home/alice/private-checkout");
        write(&data);
        assert_eq!(Batch::read(&path, PROJECT).err(), Some(Error::Untrusted));
    }

    #[test]
    fn review_digest_binds_exact_content_and_destination() {
        let mut destination = Destination {
            url: "http://127.0.0.1:8088/".into(),
            account: "one-team".into(),
            project_key: PROJECT.into(),
        };
        let mut data = draft();
        let mut batch: Batch = serde_json::from_value(data.clone()).unwrap();
        let original = preview(&destination, &batch).unwrap()["sha256"].clone();
        data["records"][0]["claim"] = json!("A changed claim.");
        batch = serde_json::from_value(data).unwrap();
        assert_ne!(preview(&destination, &batch).unwrap()["sha256"], original);
        let changed = preview(&destination, &batch).unwrap()["sha256"].clone();
        destination.account = "another-team".into();
        assert_ne!(preview(&destination, &batch).unwrap()["sha256"], changed);
    }
}
