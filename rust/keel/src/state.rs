//! Persistent state: the approved store (outside the repository) and the
//! working database (`.keel/keel.db`).
//!
//! Both databases run in WAL mode with a busy timeout, so a 2 s PostToolUse
//! hook does not fail when tool calls overlap.
use crate::checks::Evaluation;
use crate::contract::Contract;
use crate::scope::{EventPath, Uncommitted};
use crate::util::project_id;
use crate::{Error, Result};
use rusqlite::{config::DbConfig, params, Connection, OptionalExtension, TransactionBehavior};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

// ------------------------------------------------------------------ paths

/// Where one project's files live.
#[derive(Debug, Clone)]
pub struct Paths {
    pub root: PathBuf,
    /// The base directory that holds one `<id>/approved.db` per project.
    pub state_base: PathBuf,
}

impl Paths {
    pub fn new(root: PathBuf, state_base: PathBuf) -> Self {
        Self { root, state_base }
    }
    pub fn id(&self) -> String {
        project_id(&self.root)
    }
    pub fn contract(&self) -> PathBuf {
        self.root.join("keel.toml")
    }
    pub fn keel_dir(&self) -> PathBuf {
        self.root.join(".keel")
    }
    pub fn keel_db(&self) -> PathBuf {
        self.keel_dir().join("keel.db")
    }
    pub fn approved_dir(&self) -> PathBuf {
        self.state_base.join(self.id())
    }
    pub fn approved_db(&self) -> PathBuf {
        self.approved_dir().join("approved.db")
    }
}

/// The base directory for approved stores: `KEEL_STATE_DIR`, else
/// `$XDG_STATE_HOME/keel`, else `$HOME/.local/state/keel`. Empty values count
/// as unset.
pub fn state_base(
    keel_state_dir: Option<&str>,
    xdg_state_home: Option<&str>,
    home: Option<&str>,
) -> Option<PathBuf> {
    fn set(v: Option<&str>) -> Option<&str> {
        v.map(str::trim).filter(|s| !s.is_empty())
    }
    if let Some(d) = set(keel_state_dir) {
        return Some(PathBuf::from(d));
    }
    if let Some(x) = set(xdg_state_home) {
        return Some(PathBuf::from(x).join("keel"));
    }
    set(home).map(|h| PathBuf::from(h).join(".local/state/keel"))
}

/// Find the project root for `start`: the nearest ancestor that has an
/// approved store, else the nearest one with a `keel.toml` or a `.keel`
/// directory. An approved store without a `keel.toml` is how a deleted
/// contract is noticed. A project nested inside an approved project is part
/// of it.
pub fn find_root(start: &Path, state_base: &Path) -> Option<PathBuf> {
    let start = std::fs::canonicalize(start).unwrap_or_else(|_| start.to_path_buf());
    // The nearest approved project wins: a stray keel.toml or .keel/ in a
    // subdirectory must not turn the gate of the project around it off.
    if let Some(dir) = start.ancestors().find(|dir| {
        state_base
            .join(project_id(dir))
            .join("approved.db")
            .is_file()
    }) {
        return Some(dir.to_path_buf());
    }
    start
        .ancestors()
        .find(|dir| dir.join("keel.toml").is_file() || dir.join(".keel").is_dir())
        .map(Path::to_path_buf)
}

// -------------------------------------------------------------- connection

fn configure(conn: &Connection, busy_ms: u64) -> rusqlite::Result<()> {
    // The busy handler first: switching to WAL needs a lock too.
    conn.busy_timeout(Duration::from_millis(busy_ms))?;
    let _mode: String = conn.query_row("PRAGMA journal_mode=WAL", [], |r| r.get(0))?;
    conn.execute_batch("PRAGMA synchronous=NORMAL;")?;
    Ok(())
}

fn ensure_schema(conn: &Connection, version: i64, ddl: &str) -> rusqlite::Result<()> {
    let current: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if current >= version {
        return Ok(());
    }
    conn.execute_batch("BEGIN IMMEDIATE")?;
    let res: rusqlite::Result<()> = (|| {
        let again: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if again < version {
            conn.execute_batch(ddl)?;
            conn.execute_batch(&format!("PRAGMA user_version={version}"))?;
        }
        Ok(())
    })();
    match res {
        Ok(()) => conn.execute_batch("COMMIT"),
        Err(e) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(e)
        }
    }
}

fn is_busy(e: &rusqlite::Error) -> bool {
    matches!(
        e.sqlite_error_code(),
        Some(rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked)
    )
}

/// Open, configure and migrate a database. SQLite does not always call the
/// busy handler when several processes create a database at once (the switch
/// to WAL can fail at once with "database is locked"), so the whole sequence
/// is retried on a busy error until the deadline.
fn connect(path: &Path, busy_ms: u64, version: i64, ddl: &str) -> Result<Connection> {
    let deadline = Instant::now() + Duration::from_millis(busy_ms.max(100));
    let mut pause = 5u64;
    loop {
        let attempt = (|| -> rusqlite::Result<Connection> {
            let conn = Connection::open(path)?;
            configure(&conn, busy_ms)?;
            ensure_schema(&conn, version, ddl)?;
            Ok(conn)
        })();
        match attempt {
            Ok(c) => return Ok(c),
            Err(e) if is_busy(&e) && Instant::now() < deadline => {
                let jitter = (std::process::id() as u64 ^ pause.wrapping_mul(2654435761)) % 7;
                std::thread::sleep(Duration::from_millis(pause + jitter));
                pause = (pause * 2).min(50);
            }
            Err(e) => return Err(e.into()),
        }
    }
}

// --------------------------------------------------------- approved store

#[derive(Debug, Clone)]
pub struct Approval {
    pub id: i64,
    pub ts: i64,
    pub sha256: String,
    pub contract: String,
    pub base_commit: Option<String>,
    pub by: String,
    /// Empty for an approval that an earlier version stored.
    pub uncommitted: Uncommitted,
}

pub struct ApprovedStore {
    conn: Connection,
}

const APPROVED_DDL: &str = "
CREATE TABLE IF NOT EXISTS approvals(
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  ts INTEGER NOT NULL,
  project_root TEXT NOT NULL,
  sha256 TEXT NOT NULL,
  contract TEXT NOT NULL,
  base_commit TEXT,
  approved_by TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS meta(key TEXT PRIMARY KEY, value TEXT NOT NULL);
";

fn uncommitted_key(approval: i64) -> String {
    format!("uncommitted:{approval}")
}

impl ApprovedStore {
    /// Create the store (and its directory) if needed.
    pub fn open(paths: &Paths, busy_ms: u64) -> Result<Self> {
        std::fs::create_dir_all(paths.approved_dir())?;
        let conn = connect(&paths.approved_db(), busy_ms, 1, APPROVED_DDL)?;
        Ok(Self { conn })
    }

    /// `None` when no approval was ever stored for this project. Never creates.
    pub fn open_existing(paths: &Paths, busy_ms: u64) -> Result<Option<Self>> {
        if !paths.approved_db().is_file() {
            return Ok(None);
        }
        let conn = connect(&paths.approved_db(), busy_ms, 1, APPROVED_DDL)?;
        Ok(Some(Self { conn }))
    }

    pub fn latest(&self) -> Result<Option<Approval>> {
        let approval = self
            .conn
            .query_row(
                "SELECT id, ts, sha256, contract, base_commit, approved_by
                 FROM approvals ORDER BY id DESC LIMIT 1",
                [],
                |r| {
                    Ok(Approval {
                        id: r.get(0)?,
                        ts: r.get(1)?,
                        sha256: r.get(2)?,
                        contract: r.get(3)?,
                        base_commit: r.get(4)?,
                        by: r.get(5)?,
                        uncommitted: Uncommitted::new(),
                    })
                },
            )
            .optional()?;
        let Some(mut approval) = approval else {
            return Ok(None);
        };
        let held: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM meta WHERE key=?1",
                [uncommitted_key(approval.id)],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(held) = held {
            approval.uncommitted = serde_json::from_str(&held)
                .map_err(|e| Error(format!("the approval's file list is damaged: {e}")))?;
        }
        Ok(Some(approval))
    }

    pub fn count(&self) -> Result<i64> {
        Ok(self
            .conn
            .query_row("SELECT COUNT(*) FROM approvals", [], |r| r.get(0))?)
    }

    pub fn insert(
        &self,
        ts: i64,
        root: &Path,
        sha256: &str,
        contract: &str,
        base_commit: Option<&str>,
        uncommitted: &Uncommitted,
        by: &str,
    ) -> Result<i64> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO approvals(ts, project_root, sha256, contract, base_commit, approved_by)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                ts,
                root.to_string_lossy(),
                sha256,
                contract,
                base_commit,
                by
            ],
        )?;
        let id = tx.last_insert_rowid();
        let held = serde_json::to_string(uncommitted).map_err(|e| Error(e.to_string()))?;
        tx.execute(
            "INSERT OR REPLACE INTO meta(key, value) VALUES(?1, ?2)",
            params![uncommitted_key(id), held],
        )?;
        tx.commit()?;
        Ok(id)
    }

    /// `keel off` is stored here, outside the repository.
    pub fn is_off(&self) -> Result<bool> {
        let v: Option<String> = self
            .conn
            .query_row("SELECT value FROM meta WHERE key='off'", [], |r| r.get(0))
            .optional()?;
        Ok(v.as_deref() == Some("1"))
    }

    pub fn set_off(&self, off: bool) -> Result<()> {
        self.conn.execute(
            "INSERT INTO meta(key, value) VALUES('off', ?1)
             ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            params![if off { "1" } else { "0" }],
        )?;
        Ok(())
    }
}

// ------------------------------------------------------------ working db

#[derive(Debug, Clone)]
pub struct Run {
    pub id: i64,
    pub approval_id: i64,
    pub approval_sha: String,
    pub opened_at: i64,
    /// Set at the first block of the window; `max_minutes` counts from here.
    pub first_block_at: Option<i64>,
    pub window_blocks: u32,
    pub total_blocks: u32,
    /// The last counted iteration (0 = only the baseline exists).
    pub iteration: u32,
    pub no_progress: u32,
    pub last_fp: Option<String>,
    pub status: String,
    /// Highest event id seen by the last evaluation.
    pub event_watermark: i64,
    pub last_verdict: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Step {
    pub id: String,
    pub seq: i64,
    pub title: String,
    pub specs: Vec<String>,
    pub files: Vec<String>,
    /// `open`, `dropped` or `split`.
    pub status: String,
    pub parent: Option<String>,
}

impl Step {
    pub fn is_open(&self) -> bool {
        self.status == "open"
    }
}

#[derive(Debug, Clone)]
pub struct Amendment {
    pub id: i64,
    pub ts: i64,
    pub iteration: u32,
    pub step_id: String,
    pub action: String,
    pub detail: String,
    pub reason: String,
}

#[derive(Debug, Clone)]
pub struct Blocker {
    pub id: i64,
    pub ts: i64,
    pub iteration: u32,
    /// `blocker` or `proposal`.
    pub kind: String,
    pub text: String,
    pub status: String,
    pub note: String,
}

/// The newest stored sample of a KPI.
#[derive(Debug, Clone)]
pub struct LastSample {
    pub value: Option<f64>,
    /// Taken by `keel check` rather than by a Stop.
    pub manual: bool,
    pub n: i64,
}

#[derive(Debug, Clone, Default)]
pub struct EventRow {
    pub ts: i64,
    pub session_id: String,
    pub tool: String,
    pub target: String,
    pub outcome: String,
    pub denied: bool,
    pub error: String,
    /// For a file-writing tool: the resolved absolute path, kept only when the
    /// scrubber leaves it unchanged (else empty).
    pub scope_path: String,
    /// For a file-writing tool: the resolved path is not under the project.
    pub outside: bool,
}

#[derive(Debug, Clone)]
pub struct StopRow {
    pub ts: i64,
    pub iteration: u32,
    pub verdict: String,
    pub detail: String,
}

/// What `record_evaluation` stores for one evaluation.
pub struct Recording<'a> {
    /// The run this evaluation belongs to.
    pub run: i64,
    pub manual: bool,
    pub ts: i64,
    pub verdict: &'a str,
    pub last_message: Option<&'a str>,
    pub signals: &'a str,
    pub report: &'a str,
    pub evaluation: &'a Evaluation,
    /// Counts the evaluation in the run, as the run is by then: another
    /// session may have come to a Stop meanwhile. In the same transaction, and
    /// before the rows are filed under the run's iteration. `None` for a manual
    /// check, which must not touch the counters.
    pub update: Option<&'a dyn Fn(&mut Run)>,
}

pub struct Db {
    conn: Connection,
}

const KEEL_DDL: &str = "
CREATE TABLE IF NOT EXISTS run(
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  approval_id INTEGER NOT NULL,
  approval_sha TEXT NOT NULL,
  opened_at INTEGER NOT NULL,
  first_block_at INTEGER,
  window_blocks INTEGER NOT NULL DEFAULT 0,
  total_blocks INTEGER NOT NULL DEFAULT 0,
  iteration INTEGER NOT NULL DEFAULT 0,
  no_progress INTEGER NOT NULL DEFAULT 0,
  last_fp TEXT,
  status TEXT NOT NULL DEFAULT 'active',
  event_watermark INTEGER NOT NULL DEFAULT 0,
  last_verdict TEXT
);
CREATE TABLE IF NOT EXISTS iterations(
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  run_id INTEGER NOT NULL,
  n INTEGER NOT NULL,
  manual INTEGER NOT NULL DEFAULT 0,
  ts INTEGER NOT NULL,
  verdict TEXT NOT NULL,
  fingerprint TEXT,
  last_message TEXT,
  signals TEXT,
  report TEXT
);
CREATE TABLE IF NOT EXISTS kpi_samples(
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  iteration_id INTEGER NOT NULL,
  run_id INTEGER NOT NULL,
  n INTEGER NOT NULL,
  kpi_id TEXT NOT NULL,
  value REAL,
  target_met INTEGER NOT NULL DEFAULT 0,
  regressed INTEGER NOT NULL DEFAULT 0,
  error TEXT,
  manual INTEGER NOT NULL DEFAULT 0,
  ts INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS check_results(
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  iteration_id INTEGER NOT NULL,
  run_id INTEGER NOT NULL,
  n INTEGER NOT NULL,
  spec_id TEXT NOT NULL,
  idx INTEGER NOT NULL,
  kind TEXT NOT NULL,
  command TEXT,
  passed INTEGER NOT NULL,
  exit_code INTEGER,
  timed_out INTEGER NOT NULL DEFAULT 0,
  output TEXT,
  duration_ms INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS events(
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  ts INTEGER NOT NULL,
  iteration INTEGER NOT NULL DEFAULT 0,
  session_id TEXT,
  tool TEXT NOT NULL,
  target TEXT,
  outcome TEXT NOT NULL,
  denied INTEGER NOT NULL DEFAULT 0,
  error TEXT,
  scope_path TEXT NOT NULL DEFAULT '',
  outside INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS steps(
  id TEXT PRIMARY KEY,
  seq INTEGER NOT NULL,
  title TEXT NOT NULL,
  specs TEXT NOT NULL,
  files TEXT NOT NULL DEFAULT '',
  status TEXT NOT NULL DEFAULT 'open',
  parent TEXT,
  created_iteration INTEGER NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS amendments(
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  ts INTEGER NOT NULL,
  iteration INTEGER NOT NULL,
  step_id TEXT NOT NULL,
  action TEXT NOT NULL,
  detail TEXT NOT NULL,
  reason TEXT NOT NULL DEFAULT ''
);
CREATE TABLE IF NOT EXISTS blockers(
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  ts INTEGER NOT NULL,
  iteration INTEGER NOT NULL,
  kind TEXT NOT NULL,
  text TEXT NOT NULL,
  status TEXT NOT NULL DEFAULT 'open',
  closed_at INTEGER,
  note TEXT NOT NULL DEFAULT ''
);
CREATE TABLE IF NOT EXISTS stops(
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  ts INTEGER NOT NULL,
  iteration INTEGER NOT NULL,
  verdict TEXT NOT NULL,
  detail TEXT NOT NULL DEFAULT ''
);
CREATE INDEX IF NOT EXISTS kpi_samples_run ON kpi_samples(run_id, kpi_id, n);
CREATE INDEX IF NOT EXISTS check_results_iter ON check_results(iteration_id);
CREATE INDEX IF NOT EXISTS events_tool ON events(tool, ts);
";

fn run_from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Run> {
    Ok(Run {
        id: r.get(0)?,
        approval_id: r.get(1)?,
        approval_sha: r.get(2)?,
        opened_at: r.get(3)?,
        first_block_at: r.get(4)?,
        window_blocks: r.get(5)?,
        total_blocks: r.get(6)?,
        iteration: r.get(7)?,
        no_progress: r.get(8)?,
        last_fp: r.get(9)?,
        status: r.get(10)?,
        event_watermark: r.get(11)?,
        last_verdict: r.get(12)?,
    })
}

const RUN_COLS: &str = "id, approval_id, approval_sha, opened_at, first_block_at, window_blocks,
    total_blocks, iteration, no_progress, last_fp, status, event_watermark, last_verdict";

fn split_list(s: &str) -> Vec<String> {
    s.split('\u{1f}')
        .map(str::to_string)
        .filter(|x| !x.is_empty())
        .collect()
}

fn join_list(v: &[String]) -> String {
    v.join("\u{1f}")
}

fn step_from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Step> {
    let specs: String = r.get(3)?;
    let files: String = r.get(4)?;
    Ok(Step {
        id: r.get(0)?,
        seq: r.get(1)?,
        title: r.get(2)?,
        specs: split_list(&specs),
        files: split_list(&files),
        status: r.get(5)?,
        parent: r.get(6)?,
    })
}

impl Db {
    pub fn open(paths: &Paths, busy_ms: u64) -> Result<Db> {
        std::fs::create_dir_all(paths.keel_dir())?;
        Db::connect(paths, busy_ms)
    }

    /// The last connection to close would write the log (WAL) back and delete
    /// it. Every hook is a process of its own, so each event would then create
    /// the log again and wait for the disk twice before its row is written: on
    /// a busy disk longer than its time limit, and the row is lost. SQLite
    /// still writes the log back whenever it has grown to 1,000 pages.
    fn connect(paths: &Paths, busy_ms: u64) -> Result<Db> {
        let conn = connect(&paths.keel_db(), busy_ms, 1, KEEL_DDL)?;
        conn.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true)?;
        Ok(Db { conn })
    }

    /// `None` when `.keel/keel.db` does not exist. Never creates.
    pub fn open_existing(paths: &Paths, busy_ms: u64) -> Result<Option<Db>> {
        if !paths.keel_db().is_file() {
            return Ok(None);
        }
        Ok(Some(Db::connect(paths, busy_ms)?))
    }

    pub fn conn(&self) -> &Connection {
        &self.conn
    }

    // ---- run

    pub fn current_run(&self) -> Result<Option<Run>> {
        Ok(self
            .conn
            .query_row(
                &format!("SELECT {RUN_COLS} FROM run ORDER BY id DESC LIMIT 1"),
                [],
                run_from_row,
            )
            .optional()?)
    }

    /// Open a new budget window for an approval. The cumulative block count
    /// carries over; everything else starts again.
    pub fn open_window(&self, approval_id: i64, sha: &str, now: i64) -> Result<Run> {
        let carried: u32 = self
            .conn
            .query_row(
                "SELECT total_blocks FROM run ORDER BY id DESC LIMIT 1",
                [],
                |r| r.get(0),
            )
            .optional()?
            .unwrap_or(0);
        let watermark = self.max_event_id()?;
        self.conn.execute(
            "INSERT INTO run(approval_id, approval_sha, opened_at, total_blocks, event_watermark)
             VALUES(?1, ?2, ?3, ?4, ?5)",
            params![approval_id, sha, now, carried, watermark],
        )?;
        let id = self.conn.last_insert_rowid();
        self.run_by_id(id)
    }

    pub fn run_by_id(&self, id: i64) -> Result<Run> {
        read_run(&self.conn, id)
    }

    /// Change a run as it is now, not as an earlier read had it. Returns it.
    pub fn update_run(&mut self, id: i64, change: impl Fn(&mut Run)) -> Result<Run> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut run = read_run(&tx, id)?;
        change(&mut run);
        write_run(&tx, &run)?;
        tx.commit()?;
        Ok(run)
    }

    // ---- evaluations

    /// Store one evaluation (iteration row, KPI samples, check results) and,
    /// for a counted one, the new run counters, in one transaction. Returns the
    /// run as it is then.
    pub fn record_evaluation(&mut self, rec: &Recording) -> Result<Run> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut run = read_run(&tx, rec.run)?;
        if let Some(update) = rec.update {
            // Another session's Stop passed the run while this one was
            // evaluated. It stays passed, with that evaluation as its last.
            if run.status == "done" {
                return Ok(run);
            }
            update(&mut run);
            write_run(&tx, &run)?;
        }
        let n = run.iteration;
        tx.execute(
            "INSERT INTO iterations(run_id, n, manual, ts, verdict, fingerprint, last_message, signals, report)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                run.id,
                n,
                rec.manual as i64,
                rec.ts,
                rec.verdict,
                rec.evaluation.fingerprint,
                rec.last_message,
                rec.signals,
                rec.report
            ],
        )?;
        let iter_id = tx.last_insert_rowid();
        for k in &rec.evaluation.kpis {
            tx.execute(
                "INSERT INTO kpi_samples(iteration_id, run_id, n, kpi_id, value, target_met, regressed, error, manual, ts)
                 VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![
                    iter_id,
                    run.id,
                    n,
                    k.id,
                    k.value,
                    k.target_met as i64,
                    k.regressed as i64,
                    k.error,
                    rec.manual as i64,
                    rec.ts
                ],
            )?;
        }
        for s in &rec.evaluation.specs {
            for c in &s.checks {
                tx.execute(
                    "INSERT INTO check_results(iteration_id, run_id, n, spec_id, idx, kind, command, passed, exit_code, timed_out, output, duration_ms)
                     VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                    params![
                        iter_id,
                        run.id,
                        n,
                        c.spec_id,
                        c.idx as i64,
                        c.kind,
                        c.label,
                        c.passed as i64,
                        c.exit,
                        c.timed_out as i64,
                        c.output,
                        c.duration_ms as i64
                    ],
                )?;
            }
        }
        tx.commit()?;
        Ok(run)
    }

    /// The baseline sample row set (n = 0), taken at approval.
    pub fn record_baseline(
        &mut self,
        run: &Run,
        ts: i64,
        kpis: &[crate::checks::KpiResult],
    ) -> Result<()> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute(
            "INSERT INTO iterations(run_id, n, manual, ts, verdict) VALUES(?1, 0, 0, ?2, 'baseline')",
            params![run.id, ts],
        )?;
        let iter_id = tx.last_insert_rowid();
        for k in kpis {
            tx.execute(
                "INSERT INTO kpi_samples(iteration_id, run_id, n, kpi_id, value, target_met, regressed, error, manual, ts)
                 VALUES(?1, ?2, 0, ?3, ?4, ?5, 0, ?6, 0, ?7)",
                params![iter_id, run.id, k.id, k.value, k.target_met as i64, k.error, ts],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Counted, non-null KPI samples of a run, oldest first.
    pub fn kpi_history(&self, run_id: i64) -> Result<HashMap<String, Vec<f64>>> {
        let mut stmt = self.conn.prepare(
            "SELECT kpi_id, value FROM kpi_samples
             WHERE run_id=?1 AND manual=0 AND value IS NOT NULL ORDER BY n, id",
        )?;
        let rows = stmt.query_map(params![run_id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, f64>(1)?))
        })?;
        let mut map: HashMap<String, Vec<f64>> = HashMap::new();
        for row in rows {
            let (k, v) = row?;
            map.entry(k).or_default().push(v);
        }
        Ok(map)
    }

    /// Latest stored sample per KPI (manual ones included) for display.
    pub fn last_samples(&self, run_id: i64) -> Result<HashMap<String, LastSample>> {
        let mut stmt = self.conn.prepare(
            "SELECT kpi_id, value, manual, n FROM kpi_samples WHERE run_id=?1 ORDER BY id",
        )?;
        let rows = stmt.query_map(params![run_id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, Option<f64>>(1)?,
                r.get::<_, i64>(2)? != 0,
                r.get::<_, i64>(3)?,
            ))
        })?;
        let mut map = HashMap::new();
        for row in rows {
            let (k, v, manual, n) = row?;
            map.insert(
                k,
                LastSample {
                    value: v,
                    manual,
                    n,
                },
            );
        }
        Ok(map)
    }

    pub fn count_samples(&self, run_id: i64, kpi_id: &str, manual: bool) -> Result<i64> {
        Ok(self.conn.query_row(
            "SELECT COUNT(*) FROM kpi_samples WHERE run_id=?1 AND kpi_id=?2 AND manual=?3",
            params![run_id, kpi_id, manual as i64],
            |r| r.get(0),
        )?)
    }

    /// Spec id -> passed, from the most recent evaluation that stored any
    /// check result (a counted iteration or a manual check).
    pub fn latest_spec_status(&self, run_id: i64) -> Result<HashMap<String, bool>> {
        let latest: Option<i64> = self
            .conn
            .query_row(
                "SELECT MAX(iteration_id) FROM check_results WHERE run_id=?1",
                params![run_id],
                |r| r.get(0),
            )
            .optional()?
            .flatten();
        let mut map: HashMap<String, bool> = HashMap::new();
        let Some(latest) = latest else { return Ok(map) };
        let mut stmt = self
            .conn
            .prepare("SELECT spec_id, passed FROM check_results WHERE iteration_id=?1")?;
        let rows = stmt.query_map(params![latest], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? != 0))
        })?;
        for row in rows {
            let (s, p) = row?;
            let e = map.entry(s).or_insert(true);
            *e = *e && p;
        }
        Ok(map)
    }

    /// The report text and verdict of the latest counted iteration.
    pub fn last_iteration_report(&self, run_id: i64) -> Result<Option<(u32, String, String)>> {
        Ok(self
            .conn
            .query_row(
                "SELECT n, verdict, COALESCE(report, '') FROM iterations
                 WHERE run_id=?1 AND manual=0 AND n>0 ORDER BY id DESC LIMIT 1",
                params![run_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?)
    }

    pub fn iteration_count(&self, run_id: i64, manual: bool) -> Result<i64> {
        Ok(self.conn.query_row(
            "SELECT COUNT(*) FROM iterations WHERE run_id=?1 AND manual=?2 AND (manual=1 OR n>0)",
            params![run_id, manual as i64],
            |r| r.get(0),
        )?)
    }

    pub fn amendments_in_iteration(&self, iteration: u32) -> Result<i64> {
        Ok(self.conn.query_row(
            "SELECT COUNT(*) FROM amendments WHERE iteration=?1",
            params![iteration],
            |r| r.get(0),
        )?)
    }

    // ---- events

    pub fn insert_event(&self, e: &EventRow, iteration: u32) -> Result<()> {
        self.conn.execute(
            "INSERT INTO events(ts, iteration, session_id, tool, target, outcome, denied, error, scope_path, outside)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                e.ts,
                iteration,
                e.session_id,
                e.tool,
                e.target,
                e.outcome,
                e.denied as i64,
                e.error,
                e.scope_path,
                e.outside as i64
            ],
        )?;
        Ok(())
    }

    pub fn max_event_id(&self) -> Result<i64> {
        Ok(self
            .conn
            .query_row("SELECT COALESCE(MAX(id), 0) FROM events", [], |r| r.get(0))?)
    }

    pub fn event_count(&self) -> Result<i64> {
        Ok(self
            .conn
            .query_row("SELECT COUNT(*) FROM events", [], |r| r.get(0))?)
    }

    /// Denied failures after the watermark: (id, tool, error).
    pub fn denied_since(&self, watermark: i64) -> Result<Vec<(i64, String, String)>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, tool, COALESCE(error, '') FROM events WHERE id>?1 AND denied=1 ORDER BY id",
        )?;
        let rows = stmt.query_map(params![watermark], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Resolved paths of successful file-writing tool calls since `ts`. Calls
    /// whose path could not be kept (see `scope::locate`) are not listed.
    pub fn written_paths_since(&self, ts: i64) -> Result<Vec<EventPath>> {
        let mut stmt = self.conn.prepare(
            "SELECT DISTINCT scope_path, outside FROM events
             WHERE ts>=?1 AND outcome='ok' AND scope_path<>''
               AND tool IN ('Write','Edit','MultiEdit','NotebookEdit')",
        )?;
        let rows = stmt.query_map(params![ts], |r| {
            Ok(EventPath {
                abs: r.get(0)?,
                outside: r.get::<_, i64>(1)? != 0,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    // ---- steps and amendments

    pub fn steps(&self) -> Result<Vec<Step>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, seq, title, specs, files, status, parent FROM steps ORDER BY seq",
        )?;
        let rows = stmt.query_map([], step_from_row)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn step(&self, id: &str) -> Result<Option<Step>> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, seq, title, specs, files, status, parent FROM steps WHERE id=?1",
                params![id],
                step_from_row,
            )
            .optional()?)
    }

    pub fn next_step_seq(&self) -> Result<i64> {
        Ok(self
            .conn
            .query_row("SELECT COALESCE(MAX(seq), 0) + 1 FROM steps", [], |r| {
                r.get(0)
            })?)
    }

    pub fn insert_step(&self, s: &Step, iteration: u32, now: i64) -> Result<()> {
        self.conn.execute(
            "INSERT INTO steps(id, seq, title, specs, files, status, parent, created_iteration, created_at)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                s.id,
                s.seq,
                s.title,
                join_list(&s.specs),
                join_list(&s.files),
                s.status,
                s.parent,
                iteration,
                now
            ],
        )?;
        Ok(())
    }

    pub fn set_step_status(&self, id: &str, status: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE steps SET status=?2 WHERE id=?1",
            params![id, status],
        )?;
        Ok(())
    }

    pub fn set_step_specs(&self, id: &str, specs: &[String]) -> Result<()> {
        self.conn.execute(
            "UPDATE steps SET specs=?2 WHERE id=?1",
            params![id, join_list(specs)],
        )?;
        Ok(())
    }

    pub fn insert_amendment(
        &self,
        ts: i64,
        iteration: u32,
        step_id: &str,
        action: &str,
        detail: &str,
        reason: &str,
    ) -> Result<()> {
        self.conn.execute(
            "INSERT INTO amendments(ts, iteration, step_id, action, detail, reason)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6)",
            params![ts, iteration, step_id, action, detail, reason],
        )?;
        Ok(())
    }

    pub fn amendments(&self) -> Result<Vec<Amendment>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, ts, iteration, step_id, action, detail, reason FROM amendments ORDER BY id",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(Amendment {
                id: r.get(0)?,
                ts: r.get(1)?,
                iteration: r.get(2)?,
                step_id: r.get(3)?,
                action: r.get(4)?,
                detail: r.get(5)?,
                reason: r.get(6)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Run several step changes and their amendments atomically.
    pub fn atomically<T>(&mut self, f: impl FnOnce(&Db) -> Result<T>) -> Result<T> {
        self.conn.execute_batch("BEGIN IMMEDIATE")?;
        match f(self) {
            Ok(v) => {
                self.conn.execute_batch("COMMIT")?;
                Ok(v)
            }
            Err(e) => {
                let _ = self.conn.execute_batch("ROLLBACK");
                Err(e)
            }
        }
    }

    // ---- blockers

    pub fn add_blocker(&self, ts: i64, iteration: u32, kind: &str, text: &str) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO blockers(ts, iteration, kind, text) VALUES(?1, ?2, ?3, ?4)",
            params![ts, iteration, kind, text],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn blockers(&self, only_open: bool) -> Result<Vec<Blocker>> {
        let sql = if only_open {
            "SELECT id, ts, iteration, kind, text, status, note FROM blockers WHERE status='open' ORDER BY id"
        } else {
            "SELECT id, ts, iteration, kind, text, status, note FROM blockers ORDER BY id"
        };
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt.query_map([], |r| {
            Ok(Blocker {
                id: r.get(0)?,
                ts: r.get(1)?,
                iteration: r.get(2)?,
                kind: r.get(3)?,
                text: r.get(4)?,
                status: r.get(5)?,
                note: r.get(6)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn close_blocker(&self, id: i64, now: i64, note: &str) -> Result<bool> {
        let n = self.conn.execute(
            "UPDATE blockers SET status='closed', closed_at=?2, note=?3 WHERE id=?1 AND status='open'",
            params![id, now, note],
        )?;
        Ok(n > 0)
    }

    // ---- stop log

    pub fn log_stop(&self, ts: i64, iteration: u32, verdict: &str, detail: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO stops(ts, iteration, verdict, detail) VALUES(?1, ?2, ?3, ?4)",
            params![ts, iteration, verdict, detail],
        )?;
        Ok(())
    }

    pub fn last_stop(&self) -> Result<Option<StopRow>> {
        Ok(self
            .conn
            .query_row(
                "SELECT ts, iteration, verdict, detail FROM stops ORDER BY id DESC LIMIT 1",
                [],
                |r| {
                    Ok(StopRow {
                        ts: r.get(0)?,
                        iteration: r.get(1)?,
                        verdict: r.get(2)?,
                        detail: r.get(3)?,
                    })
                },
            )
            .optional()?)
    }
}

fn read_run(conn: &Connection, id: i64) -> Result<Run> {
    Ok(conn.query_row(
        &format!("SELECT {RUN_COLS} FROM run WHERE id=?1"),
        params![id],
        run_from_row,
    )?)
}

fn write_run(conn: &Connection, run: &Run) -> Result<()> {
    conn.execute(
        "UPDATE run SET first_block_at=?2, window_blocks=?3, total_blocks=?4, iteration=?5,
            no_progress=?6, last_fp=?7, status=?8, event_watermark=?9, last_verdict=?10
         WHERE id=?1",
        params![
            run.id,
            run.first_block_at,
            run.window_blocks,
            run.total_blocks,
            run.iteration,
            run.no_progress,
            run.last_fp,
            run.status,
            run.event_watermark,
            run.last_verdict
        ],
    )?;
    Ok(())
}

/// The latest approved contract, parsed. `Err` when the stored text is no
/// longer a valid contract (a bug or a corrupted store).
pub fn parse_approved(a: &Approval) -> Result<Contract> {
    Contract::parse(a.contract.as_bytes()).map_err(Error)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(d: &Path) -> Paths {
        Paths::new(d.join("proj"), d.join("state"))
    }

    #[test]
    fn state_base_precedence() {
        assert_eq!(
            state_base(Some("/k"), Some("/x"), Some("/h")),
            Some(PathBuf::from("/k"))
        );
        assert_eq!(
            state_base(Some(""), Some("/x"), Some("/h")),
            Some(PathBuf::from("/x/keel"))
        );
        assert_eq!(
            state_base(None, None, Some("/h")),
            Some(PathBuf::from("/h/.local/state/keel"))
        );
        assert_eq!(state_base(None, None, None), None);
    }

    #[test]
    fn approved_store_roundtrip_and_switch() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        assert!(ApprovedStore::open_existing(&p, 500).unwrap().is_none());
        let s = ApprovedStore::open(&p, 500).unwrap();
        assert!(s.latest().unwrap().is_none());
        let held = Uncommitted::from([("a".into(), Some("hash".into())), ("gone".into(), None)]);
        let id = s
            .insert(5, &p.root, "abc", "keel = 1", Some("c0ffee"), &held, "human")
            .unwrap();
        let a = s.latest().unwrap().unwrap();
        assert_eq!(a.uncommitted, held);
        assert_eq!(
            (a.id, a.sha256.as_str(), a.base_commit.as_deref()),
            (id, "abc", Some("c0ffee"))
        );
        assert!(!s.is_off().unwrap());
        s.set_off(true).unwrap();
        assert!(s.is_off().unwrap());
        s.set_off(false).unwrap();
        assert!(!s.is_off().unwrap());
        assert!(ApprovedStore::open_existing(&p, 500).unwrap().is_some());
        // An approval of an earlier version has no such list.
        s.conn.execute("DELETE FROM meta", []).unwrap();
        assert!(s.latest().unwrap().unwrap().uncommitted.is_empty());
    }

    #[test]
    fn find_root_by_keel_toml_dir_or_approval() {
        let d = tempfile::tempdir().unwrap();
        let base = d.path().join("state");
        let proj = std::fs::canonicalize(d.path()).unwrap().join("proj");
        let deep = proj.join("a/b");
        std::fs::create_dir_all(&deep).unwrap();
        assert_eq!(find_root(&deep, &base), None);
        std::fs::write(proj.join("keel.toml"), "keel = 1").unwrap();
        assert_eq!(find_root(&deep, &base), Some(proj.clone()));
        std::fs::remove_file(proj.join("keel.toml")).unwrap();
        assert_eq!(find_root(&deep, &base), None);
        // an approval with no keel.toml and no .keel dir still finds the root
        let p = Paths::new(proj.clone(), base.clone());
        ApprovedStore::open(&p, 500).unwrap();
        assert_eq!(find_root(&deep, &base), Some(proj));
    }

    #[test]
    fn windows_carry_the_cumulative_block_count() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        let mut db = Db::open(&p, 500).unwrap();
        assert!(db.current_run().unwrap().is_none());
        let r1 = db.open_window(1, "h1", 100).unwrap();
        db.update_run(r1.id, |run| {
            run.window_blocks = 3;
            run.total_blocks = 3;
        })
        .unwrap();
        let r2 = db.open_window(2, "h2", 200).unwrap();
        assert_eq!((r2.window_blocks, r2.total_blocks, r2.iteration), (0, 3, 0));
        assert_eq!(db.current_run().unwrap().unwrap().id, r2.id);
    }

    #[test]
    fn events_and_denials_use_a_watermark() {
        let d = tempfile::tempdir().unwrap();
        let db = Db::open(&paths(d.path()), 500).unwrap();
        let mk = |denied: bool| EventRow {
            ts: 1,
            tool: "Bash".into(),
            outcome: "fail".into(),
            denied,
            error: "permission denied".into(),
            ..Default::default()
        };
        db.insert_event(&mk(true), 0).unwrap();
        let wm = db.max_event_id().unwrap();
        assert_eq!(db.denied_since(0).unwrap().len(), 1);
        assert_eq!(db.denied_since(wm).unwrap().len(), 0);
        db.insert_event(&mk(false), 0).unwrap();
        db.insert_event(&mk(true), 0).unwrap();
        assert_eq!(db.denied_since(wm).unwrap().len(), 1);
    }

    #[test]
    fn schema_is_idempotent() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        Db::open(&p, 500).unwrap();
        Db::open(&p, 500).unwrap();
        assert!(Db::open_existing(&p, 500).unwrap().is_some());
    }

    #[test]
    fn a_corrupt_database_is_an_error_not_a_panic() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        std::fs::create_dir_all(p.keel_dir()).unwrap();
        std::fs::write(
            p.keel_db(),
            b"this is not a sqlite database at all, just text",
        )
        .unwrap();
        assert!(Db::open_existing(&p, 200).is_err());
    }
}
