//! Bounded native sync transports. Networking conveys data, never write authority.
use crate::{config::Config, files, store, sync_apply, Error, Result};
use reqwest::{blocking::Client, Url};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    path::Path,
    time::{Duration, Instant},
};
const RESPONSE_BYTES: usize = 32 * 1024 * 1024;
const DRAIN_BYTES: usize = 128 * 1024 * 1024;
const MAX_OPS: usize = 100_000;
const BUNDLE_BYTES: usize = 128 * 1024 * 1024;
const PORTABLE: &[&str] = &["memory", "filemap", "belief", "pending", "skill", "skill_usage"];

pub struct TransportError {
    pub status: u16,
    pub code: String,
    pub body: Value,
}
impl TransportError {
    fn fixed(status: u16, code: &str) -> Self {
        Self {
            status,
            code: code.into(),
            body: json!({"error":code}),
        }
    }
}
// Deliberately excludes URL, credential and arbitrary remote diagnostic text.
impl std::fmt::Display for TransportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "sync {} ({})", self.code, self.status)
    }
}
impl std::fmt::Debug for TransportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TransportError")
            .field("status", &self.status)
            .field("code", &self.code)
            .finish()
    }
}
impl std::error::Error for TransportError {}
pub struct Transport {
    client: Client,
    base: Url,
    credential: Option<String>,
    cursor_key: String,
    pub peer: String,
}
fn timeout(settings: &crate::config::ResolvedSettings) -> Duration {
    Duration::from_secs_f64(
        settings
            .get("LORE_SYNC_TIMEOUT")
            .ok()
            .and_then(|x| x.parse::<f64>().ok())
            .filter(|n| n.is_finite() && *n > 0.)
            .unwrap_or(15.)
            .min(120.),
    )
}
fn port(settings: &crate::config::ResolvedSettings) -> u16 {
    settings
        .get("LORE_SYNC_PEER_PORT")
        .ok()
        .and_then(|x| x.parse().ok())
        .filter(|n| *n > 0)
        .unwrap_or(8765)
}
fn normalized_base(base: &str) -> Result<Url> {
    let mut base = Url::parse(base.trim()).map_err(|_| Error::InvalidRequest)?;
    if !matches!(base.scheme(), "http" | "https")
        || base.host_str().is_none()
        || !base.username().is_empty()
        || base.password().is_some()
        || base.query().is_some()
        || base.fragment().is_some()
    {
        return Err(Error::InvalidRequest);
    }
    let path = base.path().trim_end_matches('/');
    let path = if path.ends_with("/v1") {
        path.to_owned()
    } else {
        format!("{path}/v1")
    };
    base.set_path(&format!("{path}/"));
    Ok(base)
}
fn cursor_identity(base: &Url, credential: Option<&str>, peer: &str) -> Result<String> {
    let owner = store::canonical_bytes(&json!([base.as_str(), credential]))?;
    let cursor_key = format!(
        "transport:v1:{}:{}",
        if peer == "hub" { "hub" } else { "peer" },
        crate::digest(&owner)
    );
    Ok(cursor_key)
}
fn hub_settings(settings: &crate::config::ResolvedSettings) -> Result<(String, Option<String>)> {
    let url = settings
        .get("LORE_SYNC_URL")
        .map_err(|_| Error::InvalidRequest)?;
    let auth = settings
        .get("LORE_SYNC_AUTH")
        .unwrap_or_default()
        .trim()
        .to_lowercase();
    let auth = if auth.is_empty() { "token" } else { &auth };
    let token = if auth == "token" {
        Some(
            settings
                .get("LORE_SYNC_TOKEN")
                .ok()
                .filter(|s| !s.is_empty())
                .ok_or(Error::Untrusted)?,
        )
    } else if auth == "tailscale" {
        None
    } else {
        return Err(Error::InvalidRequest);
    };
    Ok((url, token))
}
fn peer_settings(
    settings: &crate::config::ResolvedSettings,
    spec: &str,
) -> Result<(String, Option<String>, String)> {
    let spec = spec.trim();
    if spec.is_empty() {
        return Err(Error::InvalidRequest);
    }
    let raw = if spec.contains("://") {
        spec.to_owned()
    } else if spec.starts_with('[') {
        if spec.contains("]:") {
            format!("http://{spec}")
        } else {
            format!("http://{spec}:{}", port(settings))
        }
    } else if spec.matches(':').count() > 1 {
        format!("http://[{spec}]:{}", port(settings))
    } else if spec
        .rsplit_once(':')
        .is_some_and(|(_, p)| p.parse::<u16>().is_ok())
    {
        format!("http://{spec}")
    } else {
        format!("http://{spec}:{}", port(settings))
    };
    let url = Url::parse(&raw).map_err(|_| Error::InvalidRequest)?;
    let host = url
        .host_str()
        .ok_or(Error::InvalidRequest)?
        .trim_matches(['[', ']'])
        .to_lowercase();
    let host = if host.contains(':') {
        format!("[{host}]")
    } else {
        host
    };
    let p = url.port_or_known_default().ok_or(Error::InvalidRequest)?;
    // Legacy host keys depend on mutable default-port configuration and
    // cannot prove which endpoint owns their opaque cursor. Leave those
    // rows intact and replay into an unambiguous endpoint namespace.
    let path = url.path().trim_end_matches('/');
    let path = path.strip_suffix("/v1").unwrap_or(path);
    let key = format!("peer:v1:{}://{host}:{p}{path}/v1", url.scheme());
    Ok((
        raw,
        settings
            .get("LORE_SYNC_PEER_SECRET")
            .ok()
            .filter(|s| !s.is_empty()),
        key,
    ))
}
/// Local status identity lookup: no HTTP clients, network calls or store writes.
pub fn configured_cursor_keys() -> Result<(Option<String>, BTreeSet<String>)> {
    configured_cursor_keys_with_settings(&crate::config::ResolvedSettings::from_env()?)
}
pub fn configured_cursor_keys_with_settings(
    settings: &crate::config::ResolvedSettings,
) -> Result<(Option<String>, BTreeSet<String>)> {
    let mut hub = None;
    let mut pull = BTreeSet::new();
    if settings
        .get("LORE_SYNC_URL")
        .is_ok_and(|s| !s.trim().is_empty())
    {
        let (url, credential) = hub_settings(settings)?;
        let key = cursor_identity(&normalized_base(&url)?, credential.as_deref(), "hub")?;
        pull.insert(key.clone());
        hub = Some(key);
    }
    for peer in settings
        .get("LORE_SYNC_PEER")
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let (url, credential, label) = peer_settings(settings, peer)?;
        pull.insert(cursor_identity(
            &normalized_base(&url)?,
            credential.as_deref(),
            &label,
        )?);
    }
    if pull.is_empty() {
        return Err(Error::InvalidRequest);
    }
    Ok((hub, pull))
}
impl Transport {
    pub fn new(base: &str, credential: Option<String>, peer: String) -> Result<Self> {
        Self::new_with_settings(
            &crate::config::ResolvedSettings::from_env()?,
            base,
            credential,
            peer,
        )
    }
    fn new_with_settings(
        settings: &crate::config::ResolvedSettings,
        base: &str,
        credential: Option<String>,
        peer: String,
    ) -> Result<Self> {
        let base = normalized_base(base)?;
        let cursor_key = cursor_identity(&base, credential.as_deref(), &peer)?;
        let client = Client::builder()
            .timeout(timeout(settings))
            .connect_timeout(timeout(settings))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|_| Error::Unavailable)?;
        Ok(Self {
            client,
            base,
            credential,
            cursor_key,
            peer,
        })
    }
    /// Private persistence identity; `peer` remains the report/transport role.
    pub fn cursor_key(&self) -> &str {
        &self.cursor_key
    }
    pub fn hub() -> Result<Self> {
        Self::hub_with_settings(&crate::config::ResolvedSettings::from_env()?)
    }
    pub fn hub_with_settings(settings: &crate::config::ResolvedSettings) -> Result<Self> {
        let (url, token) = hub_settings(settings)?;
        Self::new_with_settings(settings, &url, token, "hub".into())
    }
    pub fn peer(spec: &str) -> Result<Self> {
        Self::peer_with_settings(&crate::config::ResolvedSettings::from_env()?, spec)
    }
    pub fn peer_with_settings(
        settings: &crate::config::ResolvedSettings,
        spec: &str,
    ) -> Result<Self> {
        let (url, credential, key) = peer_settings(settings, spec)?;
        Self::new_with_settings(settings, &url, credential, key)
    }
    pub fn request(
        &self,
        method: &str,
        path: &str,
        query: &[(&str, String)],
        body: Option<&Value>,
    ) -> std::result::Result<Value, TransportError> {
        if !matches!(
            (method, path),
            ("GET", "ops" | "health" | "whoami") | ("POST", "ops")
        ) || path == "ops" && method == "POST" && self.peer != "hub"
        {
            return Err(TransportError::fixed(0, "unavailable_operation"));
        }
        let url = self
            .base
            .join(path)
            .map_err(|_| TransportError::fixed(0, "bad_url"))?;
        for attempt in 0..4 {
            let mut request = self
                .client
                .request(
                    if method == "POST" {
                        reqwest::Method::POST
                    } else {
                        reqwest::Method::GET
                    },
                    url.clone(),
                )
                .query(query);
            if path != "health" {
                if let Some(secret) = &self.credential {
                    request = request.bearer_auth(secret);
                }
            }
            if let Some(body) = body {
                request = request.json(body);
            }
            let response = request
                .send()
                .map_err(|_| TransportError::fixed(0, "unreachable"))?;
            let status = response.status().as_u16();
            let mut raw = Vec::new();
            response
                .take(RESPONSE_BYTES as u64 + 1)
                .read_to_end(&mut raw)
                .map_err(|_| TransportError::fixed(status, "unreachable"))?;
            if raw.len() > RESPONSE_BYTES {
                return Err(TransportError::fixed(status, "response_too_large"));
            }
            let answer: Value = serde_json::from_slice(&raw)
                .ok()
                .filter(Value::is_object)
                .ok_or_else(|| TransportError::fixed(status, "protocol_error"))?;
            if (200..300).contains(&status) {
                return Ok(answer);
            }
            let code = answer["error"]
                .as_str()
                .filter(|s| {
                    matches!(
                        *s,
                        "bad_request"
                            | "unauthenticated"
                            | "forbidden"
                            | "machine_seq_gap"
                            | "machine_seq_conflict"
                            | "op_id_conflict"
                            | "payload_too_large"
                            | "busy"
                            | "not_implemented"
                            | "not_found"
                            | "method_not_allowed"
                    )
                })
                .unwrap_or("protocol_error")
                .to_owned();
            if status == 503 && code == "busy" && attempt < 3 {
                std::thread::sleep(Duration::from_millis([200, 500, 1000][attempt]));
                continue;
            }
            return Err(TransportError {
                status,
                code,
                body: answer,
            });
        }
        unreachable!()
    }
}
/// Discover transports in configured order and collapse aliases of one stream.
/// Explicit `only_peer` is usable without changing saved configuration.
pub fn configured_targets(only_peer: Option<&str>) -> Result<Vec<Transport>> {
    configured_targets_with_settings(&crate::config::ResolvedSettings::from_env()?, only_peer)
}
pub fn configured_targets_with_settings(
    settings: &crate::config::ResolvedSettings,
    only_peer: Option<&str>,
) -> Result<Vec<Transport>> {
    let mut targets = Vec::new();
    let mut seen = BTreeSet::new();
    if let Some(peer) = only_peer {
        targets.push(Transport::peer_with_settings(settings, peer)?);
    } else {
        if settings
            .get("LORE_SYNC_URL")
            .is_ok_and(|s| !s.trim().is_empty())
        {
            targets.push(Transport::hub_with_settings(settings)?);
            seen.insert("hub".to_owned());
        }
        for peer in settings
            .get("LORE_SYNC_PEER")
            .unwrap_or_default()
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let transport = Transport::peer_with_settings(settings, peer)?;
            if seen.insert(transport.peer.clone()) {
                targets.push(transport);
            }
        }
    }
    if targets.is_empty() {
        return Err(Error::InvalidRequest);
    }
    Ok(targets)
}
/// Bootstrap needs an operator-selected source when several streams exist.
pub fn bootstrap_target(only_peer: Option<&str>) -> Result<Transport> {
    bootstrap_target_with_settings(&crate::config::ResolvedSettings::from_env()?, only_peer)
}
pub fn bootstrap_target_with_settings(
    settings: &crate::config::ResolvedSettings,
    only_peer: Option<&str>,
) -> Result<Transport> {
    let mut targets = configured_targets_with_settings(settings, only_peer)?;
    if targets.len() != 1 {
        return Err(Error::InvalidRequest);
    }
    Ok(targets.remove(0))
}
/// Pull every independent source, then optionally push the configured hub.
/// The aggregate failure count also makes failures visible to CLI exit policy.
pub fn exchange(cfg: &Config, targets: &[Transport], push_hub: bool) -> Result<Value> {
    if targets.is_empty() || !cfg.sync.enabled {
        return Err(Error::Untrusted);
    }
    let mut reports = json!({"failed":0});
    let mut failed = 0;
    for target in targets {
        let result = pull(cfg, target);
        reports[&target.peer] = match result {
            Ok(report) => {
                if unfinished(&report) {
                    failed += 1;
                }
                report
            }
            Err(error) => {
                failed += 1;
                json!({"error":error.code()})
            }
        };
    }
    if push_hub {
        if let Some(hub) = targets.iter().find(|t| t.peer == "hub") {
            reports["push"] = match push(cfg, hub, None) {
                Ok(report) => {
                    if report["partial"] == true {
                        failed += 1;
                    }
                    report
                }
                Err(error) => {
                    failed += 1;
                    json!({"error":error.code()})
                }
            };
        }
    }
    reports["failed"] = json!(failed);
    Ok(reports)
}
/// Whether another run can apply more of what this one received. What is refused
/// for good stays in the log and must not hold back everything after it.
fn unfinished(report: &Value) -> bool {
    let count = |key: &str| report[key].as_u64().unwrap_or(0);
    count("failed") > count("refused") || count("may_have_applied") > 0
}
fn empty_report() -> Value {
    json!({"applied":0,"deferred":0,"quarantined":0,"unverified":0,"duplicate":0,"conflicting":0,"unknown":0,"failed":0,"refused":0,"skipped":0,"may_have_applied":0,"staged":0})
}
/// All framing is checked before the first receiver call. Split by bytes and
/// count only after canonical ordering, retaining cross-page merge ordering.
fn apply_drained(cfg: &Config, ops: &[Value]) -> Result<Value> {
    let mut report = empty_report();
    let mut deferred = BTreeSet::new();
    drop(open_log(cfg)?);
    apply_verified_since(cfg, &mut report, &mut deferred)?;
    apply_part(cfg, ops, &mut report, &mut deferred)?;
    settle_deferred(cfg, &mut report, deferred)?;
    Ok(report)
}
fn apply_part(
    cfg: &Config,
    ops: &[Value],
    report: &mut Value,
    deferred_ids: &mut BTreeSet<String>,
) -> Result<()> {
    let ordered = sync_apply::canonical_order(ops);
    let mut chunks = Vec::new();
    let mut start = 0;
    let mut bytes = 0;
    for (index, op) in ordered.iter().enumerate() {
        validate_envelope(op)?;
        let size = serde_json::to_vec(op)
            .map_err(|_| Error::InvalidRequest)?
            .len();
        if size > sync_apply::MAX_PAGE_BYTES {
            return Err(Error::TooLarge);
        }
        if index > start
            && (index - start >= sync_apply::MAX_PAGE || bytes + size > sync_apply::MAX_PAGE_BYTES)
        {
            chunks.push(start..index);
            start = index;
            bytes = 0;
        }
        bytes += size;
    }
    if start < ordered.len() {
        chunks.push(start..ordered.len());
    }
    for range in chunks {
        // Receipt/application may fail after earlier rows in the first chunk
        // have landed. Once the receiver is entered, its global error cannot
        // certify that no effect occurred; retries remain idempotent.
        let result =
            sync_apply::apply_ops(cfg, &ordered[range.clone()]).map_err(|_| Error::MayHaveApplied)?;
        if result["deferred"].as_u64().unwrap_or(0) > 0 {
            let conn = store::connect(cfg)?;
            for op in &ordered[range] {
                if let Some(id) = op["op_id"].as_str() {
                    let state: Option<i64> = conn.query_row(
                        "SELECT applied FROM sync_ops WHERE op_id=?",
                        [id],
                        |row| row.get(0),
                    ).optional()?;
                    if state == Some(sync_apply::APPLIED_NO) {
                        deferred_ids.insert(id.to_owned());
                    }
                }
            }
        }
        for (k, v) in result.as_object().ok_or(Error::Unavailable)? {
            report[k] =
                json!(report[k].as_u64().unwrap_or(0) + v.as_u64().ok_or(Error::Unavailable)?);
        }
    }
    Ok(())
}
/// What came before this machine had the key that verifies it.
fn apply_verified_since(
    cfg: &Config,
    report: &mut Value,
    deferred_ids: &mut BTreeSet<String>,
) -> Result<()> {
    if cfg.sync.key.is_none() {
        return Ok(());
    }
    let mut after = (-1, String::new(), -1, String::new());
    loop {
        let conn = store::connect(cfg)?;
        let ops = sync_apply::verified_since(cfg, &conn, &mut after)?;
        drop(conn);
        if ops.is_empty() {
            return Ok(());
        }
        apply_part(cfg, &ops, report, deferred_ids)?;
    }
}
/// A later chunk can resolve a dependency held by an earlier chunk.
/// Reconcile those provisional counts against the final durable states.
fn settle_deferred(cfg: &Config, report: &mut Value, deferred_ids: BTreeSet<String>) -> Result<()> {
    if !deferred_ids.is_empty() {
        let conn = store::connect(cfg)?;
        for id in deferred_ids {
            let state: Option<i64> = conn.query_row(
                "SELECT applied FROM sync_ops WHERE op_id=?",
                [&id],
                |row| row.get(0),
            ).optional()?;
            let outcome: &[&str] = match state {
                Some(sync_apply::APPLIED_YES) => &["applied"],
                Some(sync_apply::APPLIED_FAILED) => &["failed", "refused"],
                Some(sync_apply::APPLIED_QUARANTINED) => &["quarantined"],
                _ => continue,
            };
            report["deferred"] = json!(report["deferred"].as_u64().unwrap_or(0).saturating_sub(1));
            for key in outcome {
                report[*key] = json!(report[*key].as_u64().unwrap_or(0) + 1);
            }
        }
    }
    Ok(())
}
fn wire(row: &rusqlite::Row<'_>) -> rusqlite::Result<Value> {
    let payload: String = row.get(8)?;
    let payload = serde_json::from_str::<Value>(&payload).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(8, rusqlite::types::Type::Text, Box::new(e))
    })?;
    Ok(
        json!({"seq":row.get::<_,i64>(0)?,"op_id":row.get::<_,String>(1)?,"machine_id":row.get::<_,String>(2)?,"machine_seq":row.get::<_,i64>(3)?,"lamport":row.get::<_,i64>(4)?,"class":row.get::<_,String>(5)?,"op":row.get::<_,String>(6)?,"project_key":row.get::<_,Option<String>>(7)?,"payload":payload,"mac":row.get::<_,Option<String>>(9)?,"created":row.get::<_,String>(10)?}),
    )
}
/// The store with its log complete. What cannot be logged now, because the store
/// is busy, is there the next time.
fn open_log(cfg: &Config) -> Result<Connection> {
    let mut conn = store::connect(cfg)?;
    let _ = store::log_kept(cfg, &mut conn);
    Ok(conn)
}
const SELECT:&str="SELECT seq,op_id,machine_id,machine_seq,lamport,class,op,project_key,payload,mac,created FROM sync_ops";
fn peer_state(conn: &Connection, peer: &str) -> Result<(i64, i64)> {
    conn.execute(
        "INSERT OR IGNORE INTO sync_peers(peer,pushed_seq) VALUES(?,0)",
        [peer],
    )?;
    let (push, cursor) = conn.query_row(
        "SELECT pushed_seq,pulled_cursor FROM sync_peers WHERE peer=?",
        [peer],
        |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Option<String>>(1)?)),
    )?;
    let cursor = cursor
        .map(|s| s.parse::<i64>().map_err(|_| Error::InvalidRequest))
        .transpose()?
        .unwrap_or(0);
    if push < 0 || cursor < 0 {
        return Err(Error::InvalidRequest);
    }
    Ok((push, cursor))
}
fn note(
    conn: &Connection,
    peer: &str,
    push: Option<i64>,
    pull: Option<i64>,
    error: Option<&str>,
) -> Result<()> {
    conn.execute("UPDATE sync_peers SET pushed_seq=coalesce(?,pushed_seq),pulled_cursor=coalesce(?,pulled_cursor),last_push=CASE WHEN ? IS NULL THEN last_push ELSE ? END,last_pull=CASE WHEN ? IS NULL THEN last_pull ELSE ? END,last_error=? WHERE peer=?",params![push,pull.map(|x|x.to_string()),push,crate::utcnow(),pull,crate::utcnow(),error,peer])?;
    Ok(())
}
/// Receive a whole part before applying it, so merge ordering spans its pages.
pub fn pull(cfg: &Config, transport: &Transport) -> Result<Value> {
    pull_from(cfg, transport, None, true)
}
pub fn pull_from(
    cfg: &Config,
    transport: &Transport,
    from: Option<i64>,
    exclude_self: bool,
) -> Result<Value> {
    pull_parts(cfg, transport, from, exclude_self, DRAIN_BYTES)
}
/// A history larger than one drain arrives in parts. Each part is received,
/// applied and banked like a pull of its own, so a part behaves as if another
/// pull had followed, memory stays bounded and a failure keeps what landed.
fn pull_parts(
    cfg: &Config,
    transport: &Transport,
    from: Option<i64>,
    exclude_self: bool,
    part_bytes: usize,
) -> Result<Value> {
    if !cfg.sync.enabled {
        return Err(Error::Untrusted);
    }
    let conn = open_log(cfg)?;
    let machine = store::machine_id(&conn)?;
    let (_, saved) = peer_state(&conn, transport.cursor_key())?;
    let mut cursor = from.unwrap_or(saved);
    if cursor < 0 {
        return Err(Error::InvalidRequest);
    }
    let exclude = if exclude_self { machine } else { String::new() };
    let mut report = empty_report();
    let mut deferred = BTreeSet::new();
    apply_verified_since(cfg, &mut report, &mut deferred)?;
    let (mut pages, mut fetched) = (0, 0);
    let retry = loop {
        let part = match drain(transport, &exclude, cursor, part_bytes, &mut pages) {
            Ok(part) => part,
            Err(e) => {
                note(&conn, transport.cursor_key(), None, None, Some(e.code()))?;
                return Err(e);
            }
        };
        fetched += part.ops.len();
        cursor = part.drained;
        if let Err(error) = apply_part(cfg, &part.ops, &mut report, &mut deferred) {
            note(
                &conn,
                transport.cursor_key(),
                None,
                None,
                Some(error.code()),
            )?;
            return Err(error);
        }
        // Failed receipt/staging may not have retained the operation. Keep the
        // cursor until every row is durably received; idempotency handles retries.
        let retry = unfinished(&report);
        if retry || part.last {
            break retry;
        }
        // A replay from an older position never moves the saved cursor back.
        note(
            &conn,
            transport.cursor_key(),
            None,
            (cursor > saved).then_some(cursor),
            None,
        )?;
    };
    settle_deferred(cfg, &mut report, deferred)?;
    if retry {
        note(
            &conn,
            transport.cursor_key(),
            None,
            None,
            Some("application_incomplete"),
        )?;
    } else {
        note(&conn, transport.cursor_key(), None, Some(cursor), None)?;
    }
    report["cursor_advanced"] = json!(!retry);
    report["fetched"] = json!(fetched);
    report["cursor"] = json!(cursor);
    report["pages"] = json!(pages);
    report["drained_to"] = json!(cursor);
    Ok(report)
}
struct Part {
    ops: Vec<Value>,
    drained: i64,
    last: bool,
}
/// Receive whole pages until the source ends or another page might not fit.
fn drain(
    transport: &Transport,
    exclude: &str,
    from: i64,
    part_bytes: usize,
    pages: &mut usize,
) -> Result<Part> {
    let mut cursor = from;
    let mut drained = from;
    let mut ops = Vec::new();
    let mut bytes = 0;
    let mut limit = 500;
    let started = Instant::now();
    loop {
        if *pages >= 10000 || started.elapsed() > Duration::from_secs(600) {
            return Err(Error::TooLarge);
        }
        let response = match transport.request(
            "GET",
            "ops",
            &[
                ("since", cursor.to_string()),
                ("limit", limit.to_string()),
                ("exclude", exclude.to_owned()),
            ],
            None,
        ) {
            Ok(response) => response,
            // An earlier LORE refuses a page over its size limit.
            Err(error)
                if limit > 1 && (error.status == 413 || error.code == "response_too_large") =>
            {
                limit /= 2;
                continue;
            }
            Err(_) => return Err(Error::Unavailable),
        };
        limit = (limit * 2).min(500);
        let page = response["ops"]
            .as_array()
            .filter(|p| p.len() <= 512)
            .ok_or(Error::InvalidRequest)?;
        bytes += serde_json::to_vec(page)
            .map_err(|_| Error::InvalidRequest)?
            .len();
        let mut previous = cursor;
        for op in page {
            let position = op["hub_seq"]
                .as_i64()
                .filter(|n| *n > previous)
                .ok_or(Error::InvalidRequest)?;
            previous = position;
            drained = drained.max(position);
            ops.push(op.clone());
        }
        if let Some(scanned) = response.get("scanned_to") {
            let scanned = scanned
                .as_i64()
                .filter(|n| *n >= cursor && *n >= previous)
                .ok_or(Error::InvalidRequest)?;
            if !response["next"].is_null() && response["next"].as_i64() != Some(scanned) {
                return Err(Error::InvalidRequest);
            }
            drained = drained.max(scanned);
        }
        *pages += 1;
        match response.get("next") {
            Some(Value::Null) => {
                return Ok(Part {
                    ops,
                    drained,
                    last: true,
                })
            }
            Some(n) => {
                let next = n
                    .as_i64()
                    .filter(|n| *n > cursor && *n >= previous)
                    .ok_or(Error::InvalidRequest)?;
                cursor = next;
                drained = drained.max(next)
            }
            None => return Err(Error::InvalidRequest),
        }
        // One response holds at most RESPONSE_BYTES and 512 operations.
        if bytes + RESPONSE_BYTES > part_bytes || ops.len() + 512 > MAX_OPS {
            return Ok(Part {
                ops,
                drained,
                last: false,
            });
        }
    }
}
/// What a refused push means and what to do, for the person who reads it.
fn refusal(code: &str) -> &'static str {
    if code == "machine_seq_conflict" {
        "The hub already holds other operations under this machine's id and numbers. Another store \
         uses the same LORE_MACHINE_ID, or this store was rebuilt with that id and could not verify \
         its old operations. Nothing is lost here, but nothing more is sent. Give this store an id \
         of its own: docs/manual.md, \"A machine id that is already in use\"."
    } else {
        "An operation of this machine never reached the hub, so the hub refuses the ones after it. \
         Nothing is lost here. `lore sync push --from 0` offers the whole log again; what the hub \
         has is skipped."
    }
}
pub fn push(cfg: &Config, transport: &Transport, from: Option<i64>) -> Result<Value> {
    if !cfg.sync.enabled || transport.peer != "hub" {
        return Err(Error::Untrusted);
    }
    let conn = open_log(cfg)?;
    let machine = store::machine_id(&conn)?;
    let (mut cursor, _) = peer_state(&conn, transport.cursor_key())?;
    if let Some(n) = from {
        if n < 0 {
            return Err(Error::InvalidRequest);
        }
        cursor = n
    }
    let limits = transport
        .request("GET", "health", &[], None)
        .unwrap_or(Value::Null);
    let max_count = limits["limits"]["max_ops_per_push"]
        .as_u64()
        .unwrap_or(1000)
        .clamp(1, 1000) as usize;
    let max_bytes = limits["limits"]["max_body_bytes"]
        .as_u64()
        .unwrap_or(4 * 1024 * 1024)
        .clamp(1, 4 * 1024 * 1024) as usize;
    let mut batch_count = max_count;
    let mut accepted = 0u64;
    let mut duplicate = 0u64;
    let mut pages = 0;
    let started = Instant::now();
    loop {
        if pages >= 10000 || started.elapsed() > Duration::from_secs(600) {
            return Err(Error::TooLarge);
        }
        let mut stmt = conn.prepare(&format!(
            "{SELECT} WHERE machine_id=? AND seq>? AND applied!=2 ORDER BY seq LIMIT ?"
        ))?;
        let mut window = Vec::new();
        let mut budget = 0usize;
        for row in stmt.query_map(params![machine, cursor, batch_count as i64], wire)? {
            let op = row?;
            budget += serde_json::to_vec(&op)
                .map_err(|_| Error::InvalidRequest)?
                .len();
            // A scan window can contain many individually valid large ops.
            // Retain a bounded prefix; the next push resumes after settlement.
            if budget > RESPONSE_BYTES && !window.is_empty() {
                break;
            }
            if budget > RESPONSE_BYTES {
                return Err(Error::TooLarge);
            }
            window.push(op);
        }
        if window.is_empty() {
            break;
        }
        let mut batch = Vec::new();
        let mut seqs = Vec::new();
        for mut op in window {
            let seq = op["seq"].as_i64().ok_or(Error::InvalidRequest)?;
            op.as_object_mut().unwrap().remove("seq");
            op.as_object_mut().unwrap().remove("machine_id");
            op["created"] = json!(time::OffsetDateTime::parse(
                op["created"].as_str().unwrap_or(""),
                &time::format_description::well_known::Rfc3339
            )
            .ok()
            .and_then(|date| date
                .to_offset(time::UtcOffset::UTC)
                .format(&time::format_description::well_known::Rfc3339)
                .ok())
            .unwrap_or_else(crate::utcnow));
            batch.push(op);
            if serde_json::to_vec(&json!({"machine_id":machine,"ops":batch}))
                .map_err(|_| Error::InvalidRequest)?
                .len()
                > max_bytes
            {
                batch.pop();
                if batch.is_empty() {
                    return Err(Error::TooLarge);
                }
                break;
            }
            seqs.push(seq);
        }
        let answer = transport.request(
            "POST",
            "ops",
            &[],
            Some(&json!({"machine_id":machine,"ops":batch})),
        );
        let (reply, error) = match answer {
            Ok(reply) => (reply, None),
            Err(e) => {
                if e.status == 413 && seqs.len() > 1 {
                    // A rejected body settled nothing. Retry a strictly smaller
                    // prefix without moving the cursor, even if health was stale.
                    batch_count = (seqs.len() / 2).max(1);
                    pages += 1;
                    continue;
                }
                if e.status == 413 {
                    note(
                        &conn,
                        transport.cursor_key(),
                        None,
                        None,
                        Some("payload_too_large"),
                    )?;
                    return Err(Error::TooLarge);
                }
                let advance = e.status == 409
                    && matches!(e.code.as_str(), "machine_seq_gap" | "machine_seq_conflict");
                if !advance {
                    note(&conn, transport.cursor_key(), None, None, Some(&e.code))?;
                    return Err(Error::Unavailable);
                }
                (e.body, Some(e.code))
            }
        };
        let a = reply["accepted"].as_u64().ok_or(Error::InvalidRequest)?;
        let d = reply["duplicate"].as_u64().ok_or(Error::InvalidRequest)?;
        let settled = a
            .checked_add(d)
            .filter(|n| *n <= seqs.len() as u64)
            .ok_or(Error::InvalidRequest)? as usize;
        if settled > 0 {
            cursor = seqs[settled - 1]
        }
        accepted += a;
        duplicate += d;
        pages += 1;
        note(
            &conn,
            transport.cursor_key(),
            Some(cursor),
            None,
            error.as_deref(),
        )?;
        if let Some(error) = error {
            return Ok(
                json!({"accepted":accepted,"duplicate":duplicate,"pages":pages,"pushed_seq":cursor,"error":error,"message":refusal(&error),"partial":true}),
            );
        }
        if settled != seqs.len() {
            note(
                &conn,
                transport.cursor_key(),
                None,
                None,
                Some("incomplete_push"),
            )?;
            return Err(Error::Changed);
        }
    }
    Ok(json!({"accepted":accepted,"duplicate":duplicate,"pages":pages,"pushed_seq":cursor}))
}
pub fn ops_page(cfg: &Config, since: i64, limit: usize, exclude: Option<&str>) -> Result<Value> {
    if since < 0 || limit == 0 {
        return Err(Error::InvalidRequest);
    }
    let conn = open_log(cfg)?;
    let mut stmt = conn.prepare(&format!("{SELECT} WHERE seq>? ORDER BY seq LIMIT ?"))?;
    let mut last = since;
    let mut ops = Vec::new();
    let mut budget = 0usize;
    for row in stmt.query_map(params![since, limit.min(500) as i64], wire)? {
        let mut op = row?;
        let position = op["seq"].as_i64().ok_or(Error::InvalidRequest)?;
        if exclude.is_some_and(|e| op["machine_id"] == e) {
            last = position;
            continue;
        }
        let seq = op.as_object_mut().unwrap().remove("seq").unwrap();
        op["hub_seq"] = seq;
        budget += serde_json::to_vec(&op)
            .map_err(|_| Error::InvalidRequest)?
            .len();
        if budget > RESPONSE_BYTES - 1024 {
            if ops.is_empty() {
                return Err(Error::TooLarge);
            }
            // The rest is the next page: the same request would meet the same
            // operations again.
            break;
        }
        last = position;
        ops.push(op)
    }
    let more = conn
        .query_row("SELECT 1 FROM sync_ops WHERE seq>? LIMIT 1", [last], |r| {
            r.get::<_, i64>(0)
        })
        .optional()?
        .is_some();
    Ok(json!({"ops":ops,"next":if more{Some(last)}else{None},"scanned_to":last}))
}
pub fn export_bundle(cfg: &Config, path: &Path) -> Result<Value> {
    let key = cfg.sync.key.as_deref().ok_or(Error::Untrusted)?;
    let conn = open_log(cfg)?;
    let classes = PORTABLE
        .iter()
        .filter(|c| cfg.sync.allows(c))
        .map(|s| s.to_string())
        .collect::<BTreeSet<_>>();
    let mut stmt = conn.prepare(&format!(
        "{SELECT} WHERE applied IN (0,1,5) AND class IN ('memory','filemap','belief','pending','skill','skill_usage') ORDER BY lamport,machine_id,machine_seq LIMIT 100001"
    ))?;
    let mut ops = Vec::new();
    let mut budget = 0;
    for (index, row) in stmt.query_map([], wire)?.enumerate() {
        if index >= MAX_OPS {
            return Err(Error::TooLarge);
        }
        let mut op = row?;
        if !classes.contains(op["class"].as_str().unwrap_or("")) {
            continue;
        }
        op.as_object_mut().unwrap().remove("seq");
        validate_envelope(&op)?;
        if !sync_apply::verify_mac(&op, Some(key)) {
            return Err(Error::Untrusted);
        }
        budget += serde_json::to_vec(&op)
            .map_err(|_| Error::InvalidRequest)?
            .len();
        if ops.len() >= MAX_OPS || budget > BUNDLE_BYTES {
            return Err(Error::TooLarge);
        }
        ops.push(op)
    }
    let sha = crate::digest(&store::canonical_bytes_bounded(&json!(ops), BUNDLE_BYTES)?);
    let bundle = json!({"format":"lore-manual-transfer","version":1,"classes":classes,"count":ops.len(),"sha256":sha,"ops":ops});
    let bytes = serde_json::to_vec_pretty(&bundle).map_err(|_| Error::Unavailable)?;
    if bytes.len() > BUNDLE_BYTES {
        return Err(Error::TooLarge);
    }
    exclusive_write(path, &bytes)?;
    Ok(json!({"count":ops.len(),"classes":classes,"path":path}))
}
fn exclusive_write(path: &Path, bytes: &[u8]) -> Result<()> {
    let directory = files::open_directory(path.parent().ok_or(Error::UnsafePath)?)?;
    let name = path.file_name().ok_or(Error::UnsafePath)?;
    let temp_name = format!(".lore-transfer-{}", uuid::Uuid::new_v4());
    let temp = std::ffi::OsStr::new(&temp_name);
    let result = (|| {
        let mut file = files::create_private_file(&directory, temp, true)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        files::rename_at(&directory, temp, &directory, name, false)?;
        directory.sync_all()?;
        Ok(())
    })();
    let _ = files::unlink_at(&directory, temp);
    result
}
pub fn import_bundle(cfg: &Config, path: &Path) -> Result<Value> {
    if cfg.sync.key.is_none() {
        return Err(Error::Untrusted);
    }
    let raw = files::read_regular(path, BUNDLE_BYTES)?;
    let bundle: Value = serde_json::from_slice(&raw).map_err(|_| Error::InvalidRequest)?;
    if bundle["format"] != "lore-manual-transfer" || bundle["version"] != 1 {
        return Err(Error::InvalidRequest);
    }
    let ops = bundle["ops"]
        .as_array()
        .filter(|o| o.len() <= MAX_OPS)
        .ok_or(Error::InvalidRequest)?;
    if bundle["count"].as_u64() != Some(ops.len() as u64) {
        return Err(Error::InvalidRequest);
    }
    let classes = bundle["classes"].as_array().ok_or(Error::InvalidRequest)?;
    let mut seen = BTreeSet::new();
    for class in classes {
        let class = class
            .as_str()
            .filter(|s| PORTABLE.contains(s))
            .ok_or(Error::InvalidRequest)?;
        if !seen.insert(class) {
            return Err(Error::InvalidRequest);
        }
    }
    let mut ids = BTreeSet::new();
    for op in ops {
        if !seen.contains(op["class"].as_str().unwrap_or(""))
            || !ids.insert(
                op["op_id"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .ok_or(Error::InvalidRequest)?,
            )
            || !op["created"].is_string()
            || !op["payload"].is_object()
        {
            return Err(Error::InvalidRequest);
        }
    }
    if bundle["sha256"]
        != crate::digest(&store::canonical_bytes_bounded(&json!(ops), BUNDLE_BYTES)?)
    {
        return Err(Error::Changed);
    }
    // Validate structural envelopes before touching the receiving store; an invalid
    // MAC intentionally follows the canonical unverified pending review gate.
    for op in ops {
        validate_envelope(op)?;
    }
    apply_drained(cfg, ops)
}
fn validate_envelope(op: &Value) -> Result<()> {
    sync_apply::validate_envelope(op)?;
    // Wire framing is stricter than legacy receipt compatibility: no zero
    // sequence, and the display timestamp is present even though it is unsigned.
    for key in ["machine_seq", "lamport"] {
        if !op[key].as_i64().is_some_and(|n| n >= 1) {
            return Err(Error::InvalidRequest);
        }
    }
    if !op["created"].is_string() {
        return Err(Error::InvalidRequest);
    }
    Ok(())
}

#[derive(Clone)]
pub struct PeerServer {
    pub cfg: Config,
    pub machine_id: String,
    pub loopback: bool,
    pub auth: String,
    pub allow: BTreeSet<String>,
    pub secret: Option<String>,
}
impl PeerServer {
    pub fn new(cfg: Config, loopback: bool) -> Result<Self> {
        let settings = cfg.settings()?;
        if !cfg.sync.enabled {
            return Err(Error::Untrusted);
        }
        let auth = settings
            .get("LORE_SYNC_PEER_AUTH")
            .unwrap_or_else(|_| "tailscale".into())
            .trim()
            .to_lowercase();
        if !matches!(auth.as_str(), "tailscale" | "none") || !loopback && auth != "none" {
            return Err(Error::Untrusted);
        }
        let allow = settings
            .get("LORE_SYNC_PEER_ALLOW")
            .unwrap_or_default()
            .split(',')
            .map(|s| s.trim().to_lowercase())
            .filter(|s| !s.is_empty())
            .collect();
        let secret = settings
            .get("LORE_SYNC_PEER_SECRET")
            .ok()
            .filter(|s| !s.is_empty());
        if auth != "none" && secret.is_none() {
            return Err(Error::Untrusted);
        }
        let conn = store::connect(&cfg)?;
        let machine_id = store::machine_id(&conn)?;
        Ok(Self {
            cfg,
            machine_id,
            loopback,
            auth,
            allow,
            secret,
        })
    }
    pub fn handle(
        &self,
        method: &str,
        target: &str,
        headers: &BTreeMap<String, String>,
    ) -> Result<(u16, Value)> {
        let url =
            Url::parse(&format!("http://localhost{target}")).map_err(|_| Error::InvalidRequest)?;
        let path = url.path();
        if method == "GET" && path == "/v1/health" {
            let conn = store::connect(&self.cfg)?;
            let max = conn.query_row("SELECT max(seq) FROM sync_ops", [], |r| {
                r.get::<_, Option<i64>>(0)
            })?;
            return Ok((
                200,
                json!({"ok":true,"version":env!("CARGO_PKG_VERSION"),"hub_seq_max":max}),
            ));
        }
        if let Some(secret) = &self.secret {
            use hmac::{Hmac, Mac};
            let mut mac = Hmac::<sha2::Sha256>::new_from_slice(b"lore-peer-secret-compare")
                .map_err(|_| Error::Unavailable)?;
            mac.update(format!("Bearer {secret}").as_bytes());
            let expected = mac.finalize().into_bytes();
            let mut mac = Hmac::<sha2::Sha256>::new_from_slice(b"lore-peer-secret-compare")
                .map_err(|_| Error::Unavailable)?;
            mac.update(
                headers
                    .get("authorization")
                    .map(String::as_str)
                    .unwrap_or("")
                    .trim()
                    .as_bytes(),
            );
            if mac.verify_slice(&expected).is_err() {
                return Ok((401, json!({"error":"unauthenticated"})));
            }
        }
        // Public fields support fixture embedding, but can never bypass the
        // startup credential requirement or promote a loopback header to auth.
        if !matches!(self.auth.as_str(), "none" | "tailscale")
            || self.auth != "none"
                && (self.secret.as_ref().is_none_or(|s| s.is_empty()) || !self.loopback)
        {
            return Ok((401, json!({"error":"unauthenticated"})));
        }
        let login = headers
            .get("tailscale-user-login")
            .map(|s| s.trim())
            .unwrap_or("");
        if !login.is_empty() && !self.loopback || self.auth != "none" && login.is_empty() {
            return Ok((401, json!({"error":"unauthenticated"})));
        }
        if self.auth != "none"
            && !self.allow.is_empty()
            && !self.allow.contains(&login.to_lowercase())
        {
            return Ok((403, json!({"error":"forbidden"})));
        }
        match (method, path) {
            ("GET", "/v1/whoami") => Ok((
                200,
                json!({"account":"peer","machine_id":self.machine_id,"auth":self.auth,"trust":if self.secret.is_some(){"shared secret"}else{"no authentication"},"shared_secret":self.secret.is_some()}),
            )),
            (_, "/v1/snapshot") => Ok((501, json!({"error":"not_implemented"}))),
            ("GET", "/v1/ops") => {
                let mut query = BTreeMap::new();
                for (k, v) in url.query_pairs() {
                    if query.insert(k.into_owned(), v.into_owned()).is_some() {
                        return Ok((400, json!({"error":"bad_request"})));
                    }
                }
                let since = query.get("since").map(|s| s.parse::<i64>()).transpose();
                let limit = query.get("limit").map(|s| s.parse::<usize>()).transpose();
                let (Ok(since), Ok(limit)) = (since, limit) else {
                    return Ok((400, json!({"error":"bad_request"})));
                };
                let since = since.unwrap_or(0);
                let limit = limit.unwrap_or(500);
                if since < 0 || limit == 0 {
                    return Ok((400, json!({"error":"bad_request"})));
                }
                Ok((
                    200,
                    ops_page(
                        &self.cfg,
                        since,
                        limit,
                        query.get("exclude").map(String::as_str),
                    )?,
                ))
            }
            (_, "/v1/ops") => Ok((405, json!({"error":"method_not_allowed"}))),
            _ => Ok((404, json!({"error":"not_found"}))),
        }
    }
    pub fn serve(&self, listener: TcpListener) -> Result<()> {
        listener.set_nonblocking(true)?;
        let server = std::sync::Arc::new(self.clone());
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .max_blocking_threads(8)
            .enable_all()
            .build()?;
        runtime.block_on(async move {
            let listener=tokio::net::TcpListener::from_std(listener)?;
            let permits=std::sync::Arc::new(tokio::sync::Semaphore::new(32));
            loop {
                tokio::select! {
                    signal=tokio::signal::ctrl_c()=>{signal?;break},
                    accepted=listener.accept()=>{
                        let (stream,_)=accepted?;
                        let Ok(permit)=permits.clone().try_acquire_owned() else {drop(stream);continue};
                        let server=server.clone();
                        tokio::spawn(async move {let _permit=permit;let _=server.http_connection(stream).await;});
                    }
                }
            }
            Ok(())
        })
    }
    /// Real-socket fixture and embedding entry point, using the same HTTP
    /// implementation and resource policy as the production listener.
    pub fn connection(&self, stream: TcpStream) -> Result<()> {
        stream.set_nonblocking(true)?;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .max_blocking_threads(8)
            .build()?;
        let server = std::sync::Arc::new(self.clone());
        runtime.block_on(async move {
            let stream = tokio::net::TcpStream::from_std(stream)?;
            server.http_connection(stream).await
        })
    }
    async fn http_connection(
        self: std::sync::Arc<Self>,
        stream: tokio::net::TcpStream,
    ) -> Result<()> {
        let service =
            hyper::service::service_fn(move |request: hyper::Request<hyper::body::Incoming>| {
                let server = self.clone();
                async move {
                    let response = server.http_request(request).await;
                    Ok::<_, std::convert::Infallible>(response)
                }
            });
        let mut builder = hyper::server::conn::http1::Builder::new();
        builder
            .timer(hyper_util::rt::TokioTimer::new())
            .header_read_timeout(Duration::from_secs(5))
            .max_headers(100)
            .max_buf_size(16384)
            .keep_alive(false);
        let connection = builder.serve_connection(hyper_util::rt::TokioIo::new(stream), service);
        tokio::time::timeout(Duration::from_secs(15), connection)
            .await
            .map_err(|_| Error::Timeout)?
            .map_err(|_| Error::InvalidRequest)?;
        Ok(())
    }
    async fn http_request(
        self: std::sync::Arc<Self>,
        request: hyper::Request<hyper::body::Incoming>,
    ) -> hyper::Response<http_body_util::Full<hyper::body::Bytes>> {
        let mut headers = BTreeMap::new();
        let mut invalid = false;
        for (key, value) in request.headers() {
            let Ok(value) = value.to_str() else {
                invalid = true;
                break;
            };
            if headers
                .insert(key.as_str().to_ascii_lowercase(), value.to_owned())
                .is_some()
            {
                invalid = true;
                break;
            }
        }
        let method = request.method().as_str().to_owned();
        let target = request
            .uri()
            .path_and_query()
            .map(|p| p.as_str())
            .unwrap_or("/")
            .to_owned();
        // Transport B is pull-only. Refusing request bodies before reading them
        // gives authenticated and anonymous callers the same finite boundary.
        let has_body = request.headers().contains_key("transfer-encoding")
            || request
                .headers()
                .get("content-length")
                .is_some_and(|v| v.to_str().ok().and_then(|s| s.parse::<u64>().ok()) != Some(0));
        let result =
            if invalid || request.uri().authority().is_some() || request.uri().scheme().is_some() {
                Ok((400, json!({"error":"bad_request"})))
            } else if has_body && method == "GET" {
                Ok((413, json!({"error":"payload_too_large"})))
            } else {
                tokio::task::spawn_blocking(move || self.handle(&method, &target, &headers))
                    .await
                    .unwrap_or(Err(Error::Unavailable))
            };
        let (status, value) = result.unwrap_or_else(|error| {
            (
                if error == Error::TooLarge { 413 } else { 500 },
                json!({"error":error.code()}),
            )
        });
        let raw = serde_json::to_vec(&value)
            .unwrap_or_else(|_| b"{\"error\":\"operation_failed\"}".to_vec());
        let (status, raw) = if raw.len() > RESPONSE_BYTES {
            (413, b"{\"error\":\"output_too_large\"}".to_vec())
        } else {
            (status, raw)
        };
        hyper::Response::builder()
            .status(status)
            .header("content-type", "application/json")
            .header("connection", "close")
            .body(http_body_util::Full::new(hyper::body::Bytes::from(raw)))
            .expect("fixed HTTP response headers")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory;

    fn config(root: &Path) -> Config {
        let mut cfg = Config::for_root(root.join("lore"));
        cfg.sync.enabled = true;
        cfg.sync.key = Some("owned-test-key".into());
        cfg.sync.classes = ["memory".into(), "sessions".into()].into_iter().collect();
        cfg
    }

    #[test]
    fn a_history_larger_than_one_drain_arrives_in_parts_and_keeps_what_landed() {
        let temp = tempfile::tempdir().unwrap();
        let (source, target) = (config(&temp.path().join("a")), config(&temp.path().join("b")));
        // Two pages: a session that grows, and a memory entry added in the
        // first page and removed in the second.
        let mut conn = store::connect(&source).unwrap();
        let tx = conn.transaction().unwrap();
        for i in 0..520 {
            let entry = json!({"text":"first note","writer":"approved","via":"test"});
            let (class, op, payload) = match i {
                0 => ("memory", "add", entry),
                519 => (
                    "memory",
                    "remove",
                    json!({"key":crate::gate::entry_key("memory", "user", "first note")}),
                ),
                _ => (
                    "session",
                    "msgs",
                    json!({"session_id":"owned-session","rows":[{"ts":"t","role":"user","content":format!("state {i}")}]}),
                ),
            };
            store::append_op(&source, &tx, class, op, None, &payload).unwrap();
        }
        tx.commit().unwrap();
        let server = PeerServer {
            machine_id: store::machine_id(&conn).unwrap(),
            cfg: source.clone(),
            loopback: true,
            auth: "none".into(),
            allow: BTreeSet::new(),
            secret: Some("owned-secret".into()),
        };
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let transport = Transport::new(
            &format!("http://{}", listener.local_addr().unwrap()),
            Some("owned-secret".into()),
            "peer:owned".into(),
        )
        .unwrap();
        // The connection drops at the second page; the next pull gets it.
        let serving = std::thread::spawn(move || {
            for request in 0..3 {
                let (stream, _) = listener.accept().unwrap();
                if request != 1 {
                    server.connection(stream).unwrap();
                }
            }
        });
        let state = |sql: &str| -> String {
            store::connect(&target)
                .unwrap()
                .query_row(sql, [], |r| r.get(0))
                .unwrap()
        };
        // A part this small holds one page.
        assert_eq!(
            pull_parts(&target, &transport, None, true, 1),
            Err(Error::Unavailable)
        );
        assert_eq!(state("SELECT pulled_cursor FROM sync_peers"), "500");
        assert_eq!(state("SELECT content FROM msg"), "state 499");
        let user = target.root.join("USER.md");
        assert_eq!(memory::read_entries(&user).unwrap(), ["first note"]);

        let report = pull_parts(&target, &transport, None, true, 1).unwrap();
        assert_eq!((&report["applied"], &report["fetched"]), (&json!(20), &json!(20)));
        assert_eq!(state("SELECT pulled_cursor FROM sync_peers"), "520");
        assert_eq!(state("SELECT content FROM msg"), "state 518");
        assert!(memory::read_entries(&user).unwrap().is_empty());
        serving.join().unwrap();
    }
}
