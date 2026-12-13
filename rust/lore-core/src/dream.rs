//! Reconciliation uses a frozen belief snapshot and short database
//! transactions. Model promotions remain proposals for human review.
use crate::{beliefs, config::Config, files, gate::Authority, review, store, Error, Result};
use rusqlite::{params, TransactionBehavior};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    path::Path,
};

#[derive(Clone, PartialEq)]
struct Belief {
    id: i64,
    uid: String,
    subject: String,
    claim: String,
    confidence: f64,
    /// When it was said first and last, by its evidence.
    first: String,
    last: String,
}
const LAST: &str = "coalesce((SELECT max(created) FROM belief_evidence WHERE belief_id=beliefs.id),created)";
pub struct Job {
    prompt: String,
    rows: BTreeMap<i64, Belief>,
    slug: String,
    authority: Authority,
    _lock: File,
}
impl Job {
    pub fn prompt(&self) -> &str {
        &self.prompt
    }
}

fn tokens(claim: &str) -> BTreeSet<String> {
    const STOP: &str =
        "the a an in on at to for of and or is was are with my i we it do did that this from not";
    let stop = STOP.split_whitespace().collect::<BTreeSet<_>>();
    claim
        .to_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|s| !s.is_empty() && !stop.contains(*s))
        .map(str::to_owned)
        .collect()
}
fn lock(cfg: &Config) -> Result<Option<File>> {
    use std::os::unix::fs::MetadataExt;
    files::private_dir(&cfg.root)?;
    let directory = files::open_directory(&cfg.root)?;
    let file = files::create_private_file(&directory, std::ffi::OsStr::new("dream.lock"), false)?;
    let meta = file.metadata()?;
    if !meta.is_file() || meta.uid() != unsafe { libc::geteuid() } || meta.nlink() != 1 {
        return Err(Error::UnsafePath);
    }
    use std::os::fd::AsRawFd;
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
        return Ok(Some(file));
    }
    if std::io::Error::last_os_error().raw_os_error() == Some(libc::EWOULDBLOCK) {
        Ok(None)
    } else {
        Err(Error::Unavailable)
    }
}
fn read(conn: &rusqlite::Connection) -> Result<BTreeMap<i64, Belief>> {
    let mut stmt=conn.prepare(&format!("SELECT id,uid,subject,claim,confidence,coalesce((SELECT min(created) FROM belief_evidence WHERE belief_id=beliefs.id),created),{LAST} FROM beliefs WHERE status='active' ORDER BY subject,id LIMIT 4097"))?;
    let mut rows = BTreeMap::new();
    let mut budget = crate::MAX_FRAME_BYTES;
    let mut cursor = stmt.query([])?;
    while let Some(row) = cursor.next()? {
        if rows.len() >= 4096 {
            return Err(Error::TooLarge);
        }
        let row = Belief {
            id: row.get(0)?,
            uid: crate::graph::db_text(row, 1, 128, &mut budget)?,
            subject: crate::graph::db_text(row, 2, 1024, &mut budget)?,
            claim: crate::graph::db_text(row, 3, 65536, &mut budget)?,
            confidence: row.get(4)?,
            first: crate::graph::db_text(row, 5, 64, &mut budget)?,
            last: crate::graph::db_text(row, 6, 64, &mut budget)?,
        };
        rows.insert(row.id, row);
    }
    Ok(rows)
}
fn seen(row: &Belief) -> String {
    let minute = |time: &str| time.chars().take(16).collect::<String>().replace('T', " ");
    match (minute(&row.first), minute(&row.last)) {
        (first, last) if first == last => format!("seen {last}"),
        (first, last) => format!("seen {first} to {last}"),
    }
}
pub fn build(cfg: &Config, cwd: &Path, authority: &Authority) -> Result<Option<Job>> {
    if !matches!(authority, Authority::Derived { .. }) {
        return Err(Error::Untrusted);
    }
    if cfg.disabled("LORE_DISABLE_BELIEFS") {
        return Ok(None);
    }
    let Some(lock) = lock(cfg)? else {
        return Ok(None);
    };
    let authority = Authority::Derived {
        agent: "doxa-dreamer".into(),
        engine: authority.engine().into(),
    };
    let days = std::env::var("LORE_BELIEF_DORMANT_DAYS")
        .ok()
        .map_or(Some(45), |s| s.parse::<u64>().ok())
        .filter(|n| *n <= 36500)
        .ok_or(Error::InvalidRequest)?;
    beliefs::dormant(cfg, &json!({"days":days}), &authority)?;
    let conn = store::connect(cfg)?;
    let rows = read(&conn)?;
    let mut stmt = conn.prepare("SELECT a,b FROM dream_reviewed LIMIT 100001")?;
    let mut reviewed = BTreeSet::new();
    for row in stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))? {
        if reviewed.len() >= 100000 {
            return Err(Error::TooLarge);
        }
        reviewed.insert(row?);
    }
    let mut groups = BTreeMap::<String, Vec<&Belief>>::new();
    for row in rows.values() {
        groups.entry(row.subject.clone()).or_default().push(row);
    }
    let sets = rows
        .values()
        .map(|row| (row.id, tokens(&row.claim)))
        .collect::<BTreeMap<_, _>>();
    // What the deriver called a contradiction comes first, in any wording.
    let mut stmt = conn.prepare("SELECT src,dst FROM belief_edges WHERE rel='contradicts'")?;
    let contradictions = stmt
        .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))?
        .collect::<std::result::Result<BTreeSet<_>, _>>()?;
    let threshold = review::threshold()?;
    let words = rows
        .values()
        .map(|row| (row.id, crate::skills::overlap_tokens(&row.claim)))
        .collect::<BTreeMap<_, _>>();
    let mut pairs = Vec::<(f64, i64, i64)>::new();
    for group in groups.values() {
        for (i, a) in group.iter().enumerate() {
            for b in group.iter().skip(i + 1) {
                let pair = (a.id.min(b.id), a.id.max(b.id));
                if reviewed.contains(&pair) {
                    continue;
                }
                let ta = &sets[&a.id];
                let tb = &sets[&b.id];
                let union = ta.union(tb).count().max(1);
                let alike = ta.intersection(tb).count() as f64 / union as f64;
                let (wa, wb) = (&words[&a.id], &words[&b.id]);
                let covered = crate::skills::containment(wa, wb)
                    .max(crate::skills::containment(wb, wa));
                let contradicts = contradictions.contains(&pair);
                if contradicts || alike >= 0.4 || (covered > 0. && covered >= threshold) {
                    let score = if contradicts { 2. } else { alike.max(covered) };
                    pairs.push((score, a.id, b.id));
                    pairs.sort_by(|a, b| {
                        b.0.total_cmp(&a.0)
                            .then_with(|| (a.1, a.2).cmp(&(b.1, b.2)))
                    });
                    pairs.truncate(12);
                }
            }
        }
    }
    if pairs.is_empty() && rows.len() < 3 {
        return Ok(None);
    }
    let pair_text = if pairs.is_empty() {
        "(none — only consider promotions)".into()
    } else {
        pairs
            .iter()
            .map(|(_, a, b)| {
                Ok(format!(
                    "pair: [{a}] ({}) {}  <->  [{b}] ({}) {}",
                    seen(&rows[a]),
                    crate::scrub::scrub(&rows[a].claim)?,
                    seen(&rows[b]),
                    crate::scrub::scrub(&rows[b].claim)?
                ))
            })
            .collect::<Result<Vec<_>>>()?
            .join("\n")
    };
    let belief_text = rows
        .values()
        .map(|r| {
            Ok(format!(
                "[{}] ({}, conf {:.2}) {}",
                r.id,
                crate::scrub::scrub(&r.subject)?,
                r.confidence,
                crate::scrub::scrub(&r.claim)?
            ))
        })
        .collect::<Result<Vec<_>>>()?
        .join("\n");
    // Parse placeholders before adding data: a claim containing braces or a
    // placeholder cannot rewrite another part of the trusted template.
    let template = include_str!("dream_prompt.txt");
    let chars = template.chars().collect::<Vec<_>>();
    let mut prompt = String::new();
    let mut at = 0;
    while at < chars.len() {
        match chars[at] {
            '{' if chars.get(at + 1) == Some(&'{') => {
                prompt.push('{');
                at += 2;
            }
            '}' if chars.get(at + 1) == Some(&'}') => {
                prompt.push('}');
                at += 2;
            }
            '{' => {
                let end = (at + 1..chars.len())
                    .find(|i| chars[*i] == '}')
                    .ok_or(Error::Unavailable)?;
                let key = chars[at + 1..end].iter().collect::<String>();
                prompt.push_str(match key.as_str() {
                    "pairs" => &pair_text,
                    "beliefs" => &belief_text,
                    _ => return Err(Error::Unavailable),
                });
                at = end + 1;
            }
            c => {
                prompt.push(c);
                at += 1;
            }
        }
    }
    if prompt.len() > crate::MAX_FRAME_BYTES {
        return Err(Error::TooLarge);
    }
    Ok(Some(Job {
        prompt,
        rows,
        slug: crate::config::project_slug(cwd),
        authority,
        _lock: lock,
    }))
}

pub fn process(cfg: &Config, job: &Job, output: &str) -> Result<Value> {
    let data = review::extract_json(output)?;
    for key in ["resolutions", "promotions"] {
        if data
            .get(key)
            .is_some_and(|v| !v.is_null() && !v.as_array().is_some_and(|rows| rows.len() <= 1000))
        {
            return Err(Error::InvalidRequest);
        }
    }
    let mut conn = store::connect(cfg)?;
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let mut consumed = BTreeSet::new();
    let mut changed = 0;
    for result in data["resolutions"]
        .as_array()
        .into_iter()
        .flatten()
        .take(20)
    {
        let Some((a, b)) = result["a"].as_i64().zip(result["b"].as_i64()) else {
            continue;
        };
        if a == b || consumed.contains(&a) || consumed.contains(&b) {
            continue;
        }
        let Some((ra, rb)) = job.rows.get(&a).zip(job.rows.get(&b)) else {
            continue;
        };
        if ra.subject != rb.subject {
            continue;
        }
        let mut said_again = false;
        for row in [ra, rb] {
            let mut query = tx.prepare(&format!(
                "SELECT uid,subject,claim,{LAST} FROM beliefs WHERE id=? AND status='active'"
            ))?;
            let mut cursor = query.query([row.id])?;
            let mut budget = crate::MAX_FRAME_BYTES;
            let current = match cursor.next()? {
                Some(found) => {
                    said_again |= found.get::<_, String>(3)? != row.last;
                    Some((
                    crate::graph::db_text(found, 0, 128, &mut budget)?,
                    crate::graph::db_text(found, 1, 1024, &mut budget)?,
                    crate::graph::db_text(found, 2, 65536, &mut budget)?,
                ))
                }
                None => None,
            };
            if current != Some((row.uid.clone(), row.subject.clone(), row.claim.clone())) {
                return Err(Error::Changed);
            }
        }
        // The decision rests on the dates. The pair comes again next time.
        if said_again {
            continue;
        }
        let reason = beliefs::crop(
            &crate::gate::one_line(&crate::scrub::scrub(
                result["reason"].as_str().unwrap_or(""),
            )?),
            300,
        );
        let claim = beliefs::crop(
            &crate::gate::one_line(&crate::scrub::scrub(
                result["claim"].as_str().unwrap_or(""),
            )?),
            300,
        );
        let confidence = result["confidence"]
            .as_f64()
            .filter(|n| n.is_finite() && *n != 0.)
            .unwrap_or(0.7)
            .clamp(0., 1.);
        match result["decision"].as_str() {
            Some("merge") if !claim.is_empty() => {
                let (id, _) = beliefs::insert_in_transaction(
                    cfg,
                    &tx,
                    &json!({"subject":ra.subject,"claim":claim,"confidence":confidence,"project":job.slug,"observed":ra.last.clone().max(rb.last.clone()),"note":format!("merge of {a}+{b}: {reason}"),"exclude_ids":[a,b]}),
                    &job.authority,
                )?;
                beliefs::supersede_in_transaction(cfg, &tx, a, Some(id), &reason, &job.authority)?;
                beliefs::supersede_in_transaction(cfg, &tx, b, Some(id), &reason, &job.authority)?;
                beliefs::outcome_in_transaction(
                    cfg,
                    &tx,
                    id,
                    "confirmed",
                    "dream",
                    None,
                    Some("doxa-dreamer"),
                    Some(&format!(
                        "independent duplicates [{a}]+[{b}] merged: {reason}"
                    )),
                    None,
                    &job.authority,
                )?;
                consumed.extend([a, b]);
                changed += 1;
            }
            Some(decision @ ("supersede_a" | "supersede_b")) => {
                let (loser, winner) = if decision == "supersede_a" {
                    (a, b)
                } else {
                    (b, a)
                };
                // A corrected statement gets a new attributed row. Keep the
                // previous statement's history and use canonical wire ops.
                let winner = if !claim.is_empty() && claim != job.rows[&winner].claim {
                    let (corrected, _) = beliefs::insert_in_transaction(
                        cfg,
                        &tx,
                        &json!({"subject":ra.subject,"claim":claim,"confidence":confidence,"project":job.slug,"observed":job.rows[&winner].last,"note":format!("refinement of {winner}: {reason}"),"exclude_ids":[a,b]}),
                        &job.authority,
                    )?;
                    beliefs::supersede_in_transaction(
                        cfg,
                        &tx,
                        winner,
                        Some(corrected),
                        &reason,
                        &job.authority,
                    )?;
                    corrected
                } else {
                    winner
                };
                beliefs::supersede_in_transaction(
                    cfg,
                    &tx,
                    loser,
                    Some(winner),
                    &reason,
                    &job.authority,
                )?;
                beliefs::outcome_in_transaction(
                    cfg,
                    &tx,
                    loser,
                    "contradicted",
                    "dream",
                    None,
                    Some("doxa-dreamer"),
                    Some(&format!("superseded by [{winner}]: {reason}")),
                    None,
                    &job.authority,
                )?;
                consumed.extend([a, b]);
                changed += 1;
            }
            _ => {
                if tx.execute(
                    "INSERT OR IGNORE INTO dream_reviewed(a,b) VALUES(?,?)",
                    params![a.min(b), a.max(b)],
                )? > 0
                {
                    let pk = beliefs::key(&tx, &ra.subject)?;
                    store::append_op(
                        cfg,
                        &tx,
                        "belief",
                        "dream_reviewed",
                        pk.as_deref(),
                        &json!({"a_uid":ra.uid,"b_uid":rb.uid}),
                    )?;
                }
            }
        }
    }
    tx.commit().map_err(|_| Error::MayHaveApplied)?;
    let promotions = data["promotions"]
        .as_array()
        .into_iter()
        .flatten()
        .take(2)
        .map(|row| json!({"scope":row["scope"],"action":"add","text":row["text"]}))
        .collect::<Vec<_>>();
    let staged = review::stage_proposals(
        cfg,
        &json!({"memory":promotions}),
        &job.slug,
        "dream",
        &job.authority,
    )
    .map_err(|_| Error::MayHaveApplied)?;
    Ok(json!({"changed":changed,"promotions":staged}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn contradictory_duplicate_results_cannot_supersede_every_survivor() {
        let temp = tempfile::tempdir().unwrap();
        let cfg = Config::for_root(temp.path().join("lore"));
        let auth = Authority::Derived {
            agent: "fixture".into(),
            engine: "claude".into(),
        };
        let mut ids = Vec::new();
        for claim in [
            "parser verifies every input boundary",
            "parser checks every input boundary",
        ] {
            ids.push(
                beliefs::insert(
                    &cfg,
                    &json!({"subject":"user","claim":claim,"confidence":0.8}),
                    &auth,
                )
                .unwrap()["id"]
                    .as_i64()
                    .unwrap(),
            );
        }
        let job = build(&cfg, temp.path(), &auth).unwrap().unwrap();
        process(&cfg,&job,&json!({"resolutions":[{"a":ids[0],"b":ids[1],"decision":"supersede_a"},{"a":ids[0],"b":ids[1],"decision":"supersede_b"}],"promotions":[{"scope":"user","text":"A durable reviewed candidate"}]}).to_string()).unwrap();
        let conn = store::connect(&cfg).unwrap();
        let active = conn
            .query_row(
                "SELECT count(*) FROM beliefs WHERE status='active'",
                [],
                |r| r.get::<_, i64>(0),
            )
            .unwrap();
        assert_eq!(active, 1);
        assert!(!cfg.root.join("USER.md").exists());
        assert_eq!(crate::pending::ids(&cfg).unwrap().len(), 1);
    }
    #[test]
    fn the_dreamer_is_shown_contradictions_and_dates() {
        let temp = tempfile::tempdir().unwrap();
        let cfg = Config::for_root(temp.path().join("lore"));
        let auth = Authority::Derived { agent: "fixture".into(), engine: "claude".into() };
        let mut ids = Vec::new();
        for (session, claim) in [("old", "The deploy branch is main"), ("new", "Releases start from trunk"), ("other", "Tests need a database")] {
            let observed = if session == "old" { "2026-01-02T04:04:05.678+01:00" } else { "2026-02-01T00:00:00Z" };
            let row = json!({"subject":"project:x","claim":claim,"confidence":0.8,"session_id":session,"observed":observed});
            ids.push(beliefs::insert(&cfg, &row, &auth).unwrap()["id"].as_i64().unwrap());
        }
        let prompt = |cfg: &Config| build(cfg, temp.path(), &auth).unwrap().unwrap().prompt().to_owned();
        assert!(prompt(&cfg).contains("(none"), "different words alone make no pair");
        crate::graph::edge_insert(&cfg, &json!({"src":ids[1],"dst":ids[0],"rel":"contradicts","source":"derived","session_id":"new"}), &auth).unwrap();
        let text = prompt(&cfg);
        assert!(text.contains(&format!("pair: [{}] (seen 2026-01-02 03:04) The deploy branch is main  <->  [{}] (seen 2026-02-01 00:00) Rel", ids[0], ids[1])), "{text}");
    }
    #[test]
    fn decisions_keep_the_dates_and_yield_to_newer_evidence() {
        let temp = tempfile::tempdir().unwrap();
        let cfg = Config::for_root(temp.path().join("lore"));
        let auth = Authority::Derived { agent: "fixture".into(), engine: "claude".into() };
        let say = |claim: &str, day: &str| beliefs::insert(&cfg, &json!({"subject":"project:x","claim":claim,"confidence":0.8,"session_id":day,"observed":format!("{day}T00:00:00Z")}), &auth).unwrap()["id"].as_i64().unwrap();
        let (a, b) = (say("The deploy branch is main", "2026-01-01"), say("The branch to deploy is main", "2026-01-03"));
        let (c, d) = (say("Tests need port 80", "2026-01-01"), say("Tests need port 81", "2026-01-04"));
        let job = build(&cfg, temp.path(), &auth).unwrap().unwrap();
        say("Tests need port 80", "2026-01-09");
        let answer = json!({"resolutions":[{"a":a,"b":b,"decision":"merge","claim":"Deploys go out from main"},{"a":c,"b":d,"decision":"supersede_a"}],"promotions":[]}).to_string();
        process(&cfg, &job, &answer).unwrap();
        let rows = read(&store::connect(&cfg).unwrap()).unwrap();
        let shown = rows.values().map(|row| format!("{}: {}", row.claim, seen(row))).collect::<Vec<_>>();
        assert_eq!(shown, ["Tests need port 80: seen 2026-01-01 00:00 to 2026-01-09 00:00", "Tests need port 81: seen 2026-01-04 00:00", "Deploys go out from main: seen 2026-01-01 00:00 to 2026-01-03 00:00"]);
    }
    #[test]
    fn pairs_need_no_latin_words_and_no_order() {
        let temp = tempfile::tempdir().unwrap();
        let cfg = Config::for_root(temp.path().join("lore"));
        let auth = Authority::Derived { agent: "fixture".into(), engine: "claude".into() };
        let claims = ["部署分支是主干", "部署分支是发布", "Use WAL mode for SQLite", "Always enable WAL mode for SQLite databases before opening concurrent readers"];
        for claim in claims {
            beliefs::insert(&cfg, &json!({"subject":"project:x","claim":claim,"confidence":0.8,"session_id":"s"}), &auth).unwrap();
        }
        crate::graph::edge_insert(&cfg, &json!({"src":2,"dst":1,"rel":"contradicts","source":"derived","session_id":"s"}), &auth).unwrap();
        let job = build(&cfg, temp.path(), &auth).unwrap().unwrap();
        let pairs = job.prompt().lines().filter(|line| line.starts_with("pair: ")).collect::<Vec<_>>();
        assert_eq!(pairs.len(), 2, "{pairs:?}");
        assert!(pairs[0].contains("[1]") && pairs[0].contains("[2]"), "{pairs:?}");
        assert!(pairs[1].contains("[3]") && pairs[1].contains("[4]"), "{pairs:?}");
    }
    #[test]
    fn changed_snapshot_rolls_back_all_reconciliation_and_promotions() {
        let temp = tempfile::tempdir().unwrap();
        let cfg = Config::for_root(temp.path().join("lore"));
        let auth = Authority::Derived {
            agent: "fixture".into(),
            engine: "codex".into(),
        };
        let mut ids = Vec::new();
        for claim in [
            "parser verifies every input boundary",
            "parser checks every input boundary",
        ] {
            ids.push(
                beliefs::insert(
                    &cfg,
                    &json!({"subject":"user","claim":claim,"confidence":0.8}),
                    &auth,
                )
                .unwrap()["id"]
                    .as_i64()
                    .unwrap(),
            );
        }
        let job = build(&cfg, temp.path(), &auth).unwrap().unwrap();
        let conn = store::connect(&cfg).unwrap();
        conn.execute("UPDATE beliefs SET claim='changed' WHERE id=?", [ids[0]])
            .unwrap();
        drop(conn);
        assert_eq!(process(&cfg,&job,&json!({"resolutions":[{"a":ids[0],"b":ids[1],"decision":"merge","claim":"merged"}],"promotions":[]}).to_string()),Err(Error::Changed));
        assert!(crate::pending::ids(&cfg).unwrap().is_empty());
    }
}
