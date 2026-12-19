//! Running the contract's commands and turning their results into an
//! `Evaluation`.
//!
//! A command that fails, times out, prints nothing parseable or is missing is
//! an unmet result, never an internal error: only Keel's own failures fail
//! open.
use crate::contract::{Check, Contract, Kpi, Op, Parse, DEFAULT_TIMEOUT_S};
use crate::scope::{self, Changes, ScopeReport};
use crate::state::Step;
use crate::util::{cut_chars, scrub_text, sha256_hex, tail_lines};
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// Bytes kept per stream. The tail is what a failing command prints last.
const STREAM_CAP: usize = 256 * 1024;
/// Characters of check output stored per check, after scrubbing.
pub const OUTPUT_CHARS: usize = 3000;
/// Lines of check output kept before the character cut.
pub const OUTPUT_LINES: usize = 40;

#[derive(Debug, Clone, Default)]
pub struct RunOutput {
    pub exit: Option<i32>,
    pub timed_out: bool,
    pub stdout: String,
    pub stderr: String,
    pub spawn_error: Option<String>,
    pub duration_ms: u64,
}

impl RunOutput {
    pub fn combined(&self) -> String {
        match (self.stdout.is_empty(), self.stderr.is_empty()) {
            (_, true) => self.stdout.clone(),
            (true, _) => self.stderr.clone(),
            _ => format!("{}\n{}", self.stdout.trim_end(), self.stderr),
        }
    }
}

/// Runs one shell command with a timeout. Injected so the ladder is testable.
pub trait CheckRunner {
    fn run(&self, command: &str, cwd: &Path, timeout: Duration) -> RunOutput;
}

/// `sh -c` in its own process group. On timeout the whole group gets SIGKILL,
/// so a check that forks cannot outlive its deadline.
pub struct ShellRunner;

fn drain<R: Read + Send + 'static>(reader: Option<R>) -> mpsc::Receiver<String> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut buf: Vec<u8> = Vec::new();
        let mut cut_head = false;
        if let Some(mut r) = reader {
            let mut chunk = [0u8; 8192];
            loop {
                match r.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        buf.extend_from_slice(&chunk[..n]);
                        if buf.len() > 2 * STREAM_CAP {
                            let cut = buf.len() - STREAM_CAP;
                            buf.drain(..cut);
                            cut_head = true;
                        }
                    }
                }
            }
        }
        if buf.len() > STREAM_CAP {
            let cut = buf.len() - STREAM_CAP;
            buf.drain(..cut);
            cut_head = true;
        }
        let mut s = String::from_utf8_lossy(&buf).into_owned();
        if cut_head {
            // The first line is probably partial: a secret cut in half would
            // slip past the scrubber's patterns.
            if let Some(nl) = s.find('\n') {
                s = s[nl + 1..].to_string();
            }
        }
        let _ = tx.send(s);
    });
    rx
}

fn kill_group(pid: u32) {
    // SAFETY: plain syscall on a pid we spawned; a stale pid is harmless here
    // because the group id equals the pid of a child we have not yet reaped.
    unsafe {
        libc::kill(-(pid as i32), libc::SIGKILL);
    }
}

impl CheckRunner for ShellRunner {
    fn run(&self, command: &str, cwd: &Path, timeout: Duration) -> RunOutput {
        use std::os::unix::process::{CommandExt, ExitStatusExt};
        let start = Instant::now();
        let mut cmd = Command::new("sh");
        cmd.arg("-c")
            .arg(command)
            .current_dir(cwd)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0);
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                return RunOutput {
                    spawn_error: Some(format!("could not start: {e}")),
                    ..Default::default()
                }
            }
        };
        let pid = child.id();
        let out_rx = drain(child.stdout.take());
        let err_rx = drain(child.stderr.take());
        let mut exit: Option<i32> = None;
        let mut timed_out = false;
        let mut pause = Duration::from_millis(1);
        loop {
            match child.try_wait() {
                Ok(Some(status)) => {
                    exit = status.code().or_else(|| status.signal().map(|s| 128 + s));
                    break;
                }
                Ok(None) => {
                    if start.elapsed() >= timeout {
                        kill_group(pid);
                        let _ = child.kill();
                        let _ = child.wait();
                        timed_out = true;
                        break;
                    }
                    std::thread::sleep(pause);
                    pause = (pause * 2).min(Duration::from_millis(20));
                }
                Err(_) => {
                    kill_group(pid);
                    let _ = child.kill();
                    let _ = child.wait();
                    break;
                }
            }
        }
        // A grandchild that escaped the group may still hold the pipes open;
        // give the readers a short grace period and move on.
        let grace = Duration::from_millis(if timed_out { 1000 } else { 500 });
        let stdout = out_rx.recv_timeout(grace).unwrap_or_default();
        let stderr = err_rx.recv_timeout(grace).unwrap_or_default();
        RunOutput {
            exit,
            timed_out,
            stdout,
            stderr,
            spawn_error: None,
            duration_ms: start.elapsed().as_millis() as u64,
        }
    }
}

// ---------------------------------------------------------------- results

#[derive(Debug, Clone)]
pub struct KpiResult {
    pub id: String,
    pub objective: String,
    pub text: String,
    pub op: String,
    pub target: f64,
    pub value: Option<f64>,
    pub error: Option<String>,
    pub target_met: bool,
    pub regressed: bool,
    /// The previous counted sample, for the delta in the report.
    pub prev: Option<f64>,
    /// The best earlier counted sample, for `no_regress`.
    pub best: Option<f64>,
    pub no_regress: bool,
    pub tolerance: f64,
    /// Scrubbed output tail, kept when the measure failed.
    pub evidence: String,
}

impl KpiResult {
    pub fn met(&self) -> bool {
        self.target_met && !self.regressed
    }
}

#[derive(Debug, Clone)]
pub struct CheckResult {
    pub spec_id: String,
    pub idx: usize,
    pub kind: String,
    /// Scrubbed command, or `exists:<glob>` / `scope`.
    pub label: String,
    pub passed: bool,
    pub exit: Option<i32>,
    pub timed_out: bool,
    /// Scrubbed, last lines, at most `OUTPUT_CHARS` characters.
    pub output: String,
    pub duration_ms: u64,
    /// Hash of the unscrubbed-then-scrubbed full output, for the fingerprint.
    pub output_hash: String,
}

#[derive(Debug, Clone)]
pub struct SpecResult {
    pub id: String,
    pub passed: bool,
    pub checks: Vec<CheckResult>,
}

#[derive(Debug, Clone)]
pub struct Evaluation {
    pub kpis: Vec<KpiResult>,
    pub specs: Vec<SpecResult>,
    pub scope: ScopeReport,
    pub uncovered: Vec<String>,
    pub undeclared: Vec<String>,
    pub fingerprint: String,
    pub git_ok: bool,
}

impl Evaluation {
    pub fn all_met(&self) -> bool {
        self.kpis.iter().all(|k| k.met())
            && self.specs.iter().all(|s| s.passed)
            && self.uncovered.is_empty()
            && self.scope.violations.is_empty()
    }
    pub fn failing_specs(&self) -> Vec<&SpecResult> {
        self.specs.iter().filter(|s| !s.passed).collect()
    }
    pub fn unmet_kpis(&self) -> Vec<&KpiResult> {
        self.kpis.iter().filter(|k| !k.met()).collect()
    }
}

// ------------------------------------------------------------------- KPIs

fn last_number(text: &str) -> Option<f64> {
    use std::sync::OnceLock;
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        regex::Regex::new(r"[-+]?(?:\d+\.?\d*|\.\d+)(?:[eE][-+]?\d+)?").expect("static regex")
    });
    re.find_iter(text)
        .last()
        .and_then(|m| m.as_str().parse::<f64>().ok())
        .filter(|v| v.is_finite())
}

fn json_number(v: &serde_json::Value) -> Option<f64> {
    match v {
        serde_json::Value::Number(n) => n.as_f64(),
        serde_json::Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        serde_json::Value::String(s) => s.trim().parse::<f64>().ok(),
        _ => None,
    }
}

/// Read a KPI value from a finished command according to the `parse` rule.
/// A non-zero exit is allowed when the output still parses: `grep -c` exits 1
/// and prints `0`.
pub fn parse_value(parse: &Parse, out: &RunOutput) -> Result<f64, String> {
    if let Some(e) = &out.spawn_error {
        return Err(e.clone());
    }
    if out.timed_out {
        return Err("the measure command timed out".into());
    }
    let finite = |v: f64| {
        if v.is_finite() {
            Ok(v)
        } else {
            Err("the measured value is not a finite number".to_string())
        }
    };
    match parse {
        Parse::Exit => Ok(if out.exit == Some(0) { 1.0 } else { 0.0 }),
        Parse::Number => last_number(&out.stdout)
            .ok_or_else(|| format!("no number in the output (exit {})", exit_str(out.exit))),
        Parse::Json(ptr) => {
            let text = out.stdout.trim();
            let doc: serde_json::Value = serde_json::from_str(text)
                .or_else(|_| {
                    let last = text
                        .lines()
                        .rev()
                        .find(|l| !l.trim().is_empty())
                        .unwrap_or("");
                    serde_json::from_str(last.trim())
                })
                .map_err(|_| "the output is not JSON".to_string())?;
            let v = doc
                .pointer(ptr)
                .ok_or_else(|| format!("no value at {ptr}"))?;
            finite(json_number(v).ok_or_else(|| format!("the value at {ptr} is not a number"))?)
        }
        Parse::Regex(pat) => {
            let re = regex::Regex::new(pat).map_err(|e| e.to_string())?;
            let caps = re
                .captures(&out.stdout)
                .ok_or_else(|| "the pattern did not match the output".to_string())?;
            let g = caps
                .get(1)
                .ok_or_else(|| "the pattern has no capture group".to_string())?;
            finite(
                g.as_str()
                    .trim()
                    .parse::<f64>()
                    .map_err(|_| format!("capture {:?} is not a number", g.as_str()))?,
            )
        }
    }
}

fn exit_str(e: Option<i32>) -> String {
    e.map(|c| c.to_string()).unwrap_or_else(|| "none".into())
}

/// Measure one KPI. `prior` holds earlier counted samples, oldest first.
pub fn measure_kpi(
    runner: &dyn CheckRunner,
    root: &Path,
    objective: &str,
    kpi: &Kpi,
    prior: &[f64],
    timeout: Duration,
) -> KpiResult {
    let op = Op::parse(&kpi.target.op).unwrap_or(Op::Ge);
    let parse = Parse::parse(&kpi.measure.parse).unwrap_or(Parse::Number);
    let out = if timeout.is_zero() {
        RunOutput {
            spawn_error: Some("not run: the gate time budget is used up".into()),
            ..Default::default()
        }
    } else {
        runner.run(&kpi.measure.run, root, timeout)
    };
    let parsed = parse_value(&parse, &out);
    let (value, error) = match parsed {
        Ok(v) => (Some(v), None),
        Err(e) => (None, Some(e)),
    };
    let target_met = value
        .map(|v| op.holds(v, kpi.target.value))
        .unwrap_or(false);
    let prev = prior.last().copied();
    let best = prior.iter().copied().max_by(|a, b| {
        op.goodness(*a, kpi.target.value)
            .partial_cmp(&op.goodness(*b, kpi.target.value))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let regressed = match (kpi.no_regress, value, best) {
        (true, Some(v), Some(b)) => {
            op.goodness(b, kpi.target.value) - op.goodness(v, kpi.target.value) > kpi.tolerance
        }
        _ => false,
    };
    let evidence = if error.is_some() {
        cut_chars(&tail_lines(&scrub_text(&out.combined()), 6), 400)
    } else {
        String::new()
    };
    KpiResult {
        id: kpi.id.clone(),
        objective: objective.to_string(),
        text: kpi.text.clone(),
        op: op.symbol().to_string(),
        target: kpi.target.value,
        value,
        error: error.map(|e| cut_chars(&scrub_text(&e), 300)),
        target_met,
        regressed,
        prev,
        best,
        no_regress: kpi.no_regress,
        tolerance: kpi.tolerance,
        evidence,
    }
}

// ----------------------------------------------------------------- checks

/// The last `max` characters of `text`.
pub fn tail_chars(text: &str, max: usize) -> String {
    let n = text.chars().count();
    if n <= max {
        return text.to_string();
    }
    let mut s: String = text.chars().skip(n - max + 1).collect();
    s.insert(0, '\u{2026}');
    s
}

fn is_glob(p: &str) -> bool {
    p.contains(['*', '?', '[', '{'])
}

/// Does any file under `root` match `pattern`? A literal pattern is a stat; a
/// wildcard pattern walks the tree (skipping `.git` and `.keel`) up to a cap.
pub fn glob_exists(root: &Path, pattern: &str) -> Result<bool, String> {
    let matcher = scope::compile_glob(pattern)?;
    if !is_glob(pattern) {
        return Ok(root.join(pattern).exists());
    }
    let mut stack = vec![root.to_path_buf()];
    let mut seen = 0usize;
    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            seen += 1;
            if seen > 200_000 {
                return Err("too many files to scan: use a literal path".into());
            }
            let path = entry.path();
            let Ok(rel) = path.strip_prefix(root) else {
                continue;
            };
            let rel_s = rel.to_string_lossy().replace('\\', "/");
            let Ok(ft) = entry.file_type() else { continue };
            if ft.is_dir() {
                if rel_s == ".git" || rel_s == ".keel" {
                    continue;
                }
                if matcher.is_match(&rel_s) {
                    return Ok(true);
                }
                stack.push(path);
            } else if matcher.is_match(&rel_s) {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

fn not_run(spec_id: &str, idx: usize, label: &str) -> CheckResult {
    CheckResult {
        spec_id: spec_id.to_string(),
        idx,
        kind: "run".into(),
        label: label.to_string(),
        passed: false,
        exit: None,
        timed_out: false,
        output: "not run: the gate time budget is used up".into(),
        duration_ms: 0,
        output_hash: sha256_hex(b"not run"),
    }
}

fn run_check(
    runner: &dyn CheckRunner,
    root: &Path,
    spec_id: &str,
    idx: usize,
    command: &str,
    expect: i32,
    timeout: Duration,
) -> CheckResult {
    let label = cut_chars(&scrub_text(command), 300);
    if timeout.is_zero() {
        return not_run(spec_id, idx, &label);
    }
    let out = runner.run(command, root, timeout);
    let combined = out.combined();
    let scrubbed = scrub_text(&combined);
    let mut output = tail_chars(&tail_lines(&scrubbed, OUTPUT_LINES), OUTPUT_CHARS);
    let passed = out.spawn_error.is_none() && !out.timed_out && out.exit == Some(expect);
    if out.timed_out {
        output.push_str(&format!(
            "\n[timed out after {}s]",
            timeout.as_secs().max(1)
        ));
    }
    if let Some(e) = &out.spawn_error {
        output = scrub_text(e);
    }
    CheckResult {
        spec_id: spec_id.to_string(),
        idx,
        kind: "run".into(),
        label,
        passed,
        exit: out.exit,
        timed_out: out.timed_out,
        output,
        duration_ms: out.duration_ms,
        output_hash: sha256_hex(scrubbed.as_bytes()),
    }
}

// ------------------------------------------------------------- evaluation

pub struct EvalCtx<'a> {
    pub root: &'a Path,
    pub contract: &'a Contract,
    pub base_commit: Option<&'a str>,
    pub runner: &'a dyn CheckRunner,
    /// Wall-clock allowance for all commands of one evaluation. Commands that
    /// would start after it is used up count as unmet.
    pub budget: Duration,
    /// Earlier counted KPI samples, oldest first, per KPI id.
    pub prior: &'a HashMap<String, Vec<f64>>,
    pub steps: &'a [Step],
    /// Paths written by successful Write/Edit events in this window.
    pub event_paths: &'a [String],
}

fn declared(steps: &[Step], file: &str) -> bool {
    steps.iter().filter(|s| s.is_open()).any(|s| {
        s.files.iter().any(|f| {
            let f = f.trim().trim_start_matches("./");
            if f.is_empty() {
                return false;
            }
            let dir = f.trim_end_matches('/');
            scope::compile_glob(f)
                .map(|m| m.is_match(file))
                .unwrap_or(false)
                || file == dir
                || file.starts_with(&format!("{dir}/"))
        })
    })
}

/// Specs that no open step links to.
pub fn uncovered_specs(contract: &Contract, steps: &[Step]) -> Vec<String> {
    let covered: HashSet<&str> = steps
        .iter()
        .filter(|s| s.is_open())
        .flat_map(|s| s.specs.iter().map(|x| x.as_str()))
        .collect();
    contract
        .spec
        .iter()
        .filter(|s| !covered.contains(s.id.as_str()))
        .map(|s| s.id.clone())
        .collect()
}

pub fn evaluate(ctx: &EvalCtx) -> Evaluation {
    let started = Instant::now();
    let remaining = |want: Duration| -> Duration {
        let left = ctx.budget.saturating_sub(started.elapsed());
        want.min(left)
    };

    // 1. Commands first: KPI measures, then `run` checks.
    let mut kpis: Vec<KpiResult> = Vec::new();
    for (o, k) in ctx.contract.kpis() {
        let want = Duration::from_secs(k.measure.timeout_s.unwrap_or(DEFAULT_TIMEOUT_S));
        let prior = ctx.prior.get(&k.id).map(|v| v.as_slice()).unwrap_or(&[]);
        kpis.push(measure_kpi(
            ctx.runner,
            ctx.root,
            &o.id,
            k,
            prior,
            remaining(want),
        ));
    }
    let mut slots: Vec<Vec<Option<CheckResult>>> = Vec::new();
    for s in &ctx.contract.spec {
        let mut row: Vec<Option<CheckResult>> = Vec::new();
        for (i, ck) in s.check.iter().enumerate() {
            row.push(match ck {
                Check {
                    run: Some(cmd),
                    expect_exit,
                    timeout_s,
                    ..
                } => {
                    let want = Duration::from_secs(timeout_s.unwrap_or(DEFAULT_TIMEOUT_S));
                    Some(run_check(
                        ctx.runner,
                        ctx.root,
                        &s.id,
                        i,
                        cmd,
                        expect_exit.unwrap_or(0),
                        remaining(want),
                    ))
                }
                _ => None,
            });
        }
        slots.push(row);
    }

    // 2. File state, after the commands have had their effect on the tree.
    let changes: Changes = scope::changes_since(ctx.root, ctx.base_commit);
    let scope_report = scope::check(
        ctx.root,
        ctx.contract.scope.as_ref(),
        &changes,
        ctx.event_paths,
    )
    .unwrap_or_else(|e| ScopeReport {
        configured: true,
        violations: vec![format!("scope could not be evaluated: {e}")],
        changed: Vec::new(),
    });

    let mut specs: Vec<SpecResult> = Vec::new();
    for (s, row) in ctx.contract.spec.iter().zip(slots) {
        let mut checks: Vec<CheckResult> = Vec::new();
        for (i, (ck, slot)) in s.check.iter().zip(row).enumerate() {
            if let Some(done) = slot {
                checks.push(done);
                continue;
            }
            let Some(f) = &ck.files else { continue };
            let (passed, output, label) = if f == "scope" {
                (
                    scope_report.violations.is_empty(),
                    scope_report.violations.join("\n"),
                    "scope".to_string(),
                )
            } else {
                let g = f.strip_prefix("exists:").unwrap_or(f);
                match glob_exists(ctx.root, g) {
                    Ok(true) => (true, String::new(), f.clone()),
                    Ok(false) => (false, format!("no file matches {g}"), f.clone()),
                    Err(e) => (false, e, f.clone()),
                }
            };
            checks.push(CheckResult {
                spec_id: s.id.clone(),
                idx: i,
                kind: "files".into(),
                label,
                passed,
                exit: None,
                timed_out: false,
                output: cut_chars(&scrub_text(&output), OUTPUT_CHARS),
                duration_ms: 0,
                output_hash: sha256_hex(output.as_bytes()),
            });
        }
        let passed = !checks.is_empty() && checks.iter().all(|c| c.passed);
        specs.push(SpecResult {
            id: s.id.clone(),
            passed,
            checks,
        });
    }

    // 3. Plan coverage and the alignment signal on undeclared files.
    let uncovered = uncovered_specs(ctx.contract, ctx.steps);
    let any_declared = ctx
        .steps
        .iter()
        .filter(|s| s.is_open())
        .any(|s| !s.files.is_empty());
    let undeclared: Vec<String> = if any_declared {
        scope_report
            .changed
            .iter()
            .filter(|f| !declared(ctx.steps, f))
            .cloned()
            .collect()
    } else {
        Vec::new()
    };

    // 4. Progress fingerprint: the diff, plus the identity and output of every
    // failing check and KPI.
    let mut fp = String::new();
    fp.push_str(&changes.digest);
    for s in &specs {
        for c in s.checks.iter().filter(|c| !c.passed) {
            fp.push_str(&format!(
                "|{}:{}:{:?}:{}",
                c.spec_id, c.idx, c.exit, c.output_hash
            ));
        }
    }
    for k in kpis.iter().filter(|k| !k.met()) {
        fp.push_str(&format!("|{}:{:?}:{:?}", k.id, k.value, k.error));
    }
    for u in &uncovered {
        fp.push_str(&format!("|uncovered:{u}"));
    }
    Evaluation {
        kpis,
        specs,
        scope: scope_report,
        uncovered,
        undeclared,
        fingerprint: sha256_hex(fp.as_bytes()),
        git_ok: changes.git_ok,
    }
}

/// The baseline measure taken at approval: KPIs only, no spec checks.
pub fn measure_all_kpis(
    runner: &dyn CheckRunner,
    root: &Path,
    contract: &Contract,
) -> Vec<KpiResult> {
    contract
        .kpis()
        .map(|(o, k)| {
            let want = Duration::from_secs(k.measure.timeout_s.unwrap_or(DEFAULT_TIMEOUT_S));
            measure_kpi(runner, root, &o.id, k, &[], want)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contract;
    use crate::testing::FakeRunner;

    fn out(stdout: &str, exit: i32) -> RunOutput {
        RunOutput {
            exit: Some(exit),
            stdout: stdout.into(),
            ..Default::default()
        }
    }

    #[test]
    fn number_takes_the_last_number() {
        assert_eq!(
            parse_value(&Parse::Number, &out("a 3\nb 12 tests, 4.5\n", 0)),
            Ok(4.5)
        );
        assert_eq!(parse_value(&Parse::Number, &out("-2e1", 0)), Ok(-20.0));
        assert!(parse_value(&Parse::Number, &out("none", 0)).is_err());
    }

    #[test]
    fn number_is_read_even_when_the_exit_is_nonzero() {
        // grep -c exits 1 and prints 0
        assert_eq!(parse_value(&Parse::Number, &out("0\n", 1)), Ok(0.0));
    }

    #[test]
    fn json_pointer() {
        let p = Parse::Json("/stats/passed".into());
        assert_eq!(
            parse_value(&p, &out(r#"{"stats":{"passed":7}}"#, 0)),
            Ok(7.0)
        );
        assert_eq!(
            parse_value(&p, &out("log line\n{\"stats\":{\"passed\":\"8\"}}\n", 0)),
            Ok(8.0)
        );
        assert!(parse_value(&p, &out(r#"{"stats":{}}"#, 0)).is_err());
        assert!(parse_value(&p, &out("not json", 0)).is_err());
    }

    #[test]
    fn regex_first_capture() {
        let p = Parse::Regex(r"(\d+) passed".into());
        assert_eq!(parse_value(&p, &out("5 passed; 2 passed", 0)), Ok(5.0));
        assert!(parse_value(&p, &out("nothing", 0)).is_err());
    }

    #[test]
    fn exit_parse_maps_zero_to_one() {
        assert_eq!(parse_value(&Parse::Exit, &out("", 0)), Ok(1.0));
        assert_eq!(parse_value(&Parse::Exit, &out("", 3)), Ok(0.0));
    }

    #[test]
    fn a_timeout_is_an_error_not_a_value() {
        let o = RunOutput {
            timed_out: true,
            stdout: "5".into(),
            ..Default::default()
        };
        assert!(parse_value(&Parse::Number, &o).is_err());
    }

    fn kpi(op: &str, target: f64, no_regress: bool, tol: f64) -> Kpi {
        Kpi {
            id: "K1".into(),
            text: "t".into(),
            measure: contract::Measure {
                run: "m".into(),
                parse: "number".into(),
                timeout_s: None,
            },
            target: contract::Target {
                op: op.into(),
                value: target,
            },
            no_regress,
            tolerance: tol,
        }
    }

    fn measure(k: &Kpi, stdout: &str, prior: &[f64]) -> KpiResult {
        let r = FakeRunner::new();
        r.set("m", 0, stdout);
        measure_kpi(&r, Path::new("."), "O1", k, prior, Duration::from_secs(5))
    }

    #[test]
    fn target_ops_decide_met() {
        assert!(measure(&kpi(">=", 3.0, false, 0.0), "3", &[]).met());
        assert!(!measure(&kpi(">", 3.0, false, 0.0), "3", &[]).met());
        assert!(measure(&kpi("<=", 3.0, false, 0.0), "2", &[]).met());
        assert!(!measure(&kpi("<", 3.0, false, 0.0), "3", &[]).met());
        assert!(measure(&kpi("==", 3.0, false, 0.0), "3", &[]).met());
        assert!(!measure(&kpi(">=", 3.0, false, 0.0), "junk", &[]).met());
    }

    #[test]
    fn no_regress_compares_against_the_best_earlier_sample() {
        let k = kpi(">=", 3.0, true, 0.0);
        // best earlier is 10; 8 meets the target but is worse than the best
        let r = measure(&k, "8", &[4.0, 10.0, 9.0]);
        assert!(r.target_met && r.regressed && !r.met());
        assert_eq!(r.best, Some(10.0));
        assert_eq!(r.prev, Some(9.0));
        // equal to the best is not a regression
        assert!(measure(&k, "10", &[4.0, 10.0]).met());
    }

    #[test]
    fn no_regress_tolerance_and_direction() {
        let k = kpi(">=", 3.0, true, 2.0);
        assert!(measure(&k, "8", &[10.0]).met()); // worse by exactly 2: allowed
        assert!(!measure(&k, "7.9", &[10.0]).met());
        let low = kpi("<=", 100.0, true, 0.0);
        assert!(measure(&low, "5", &[6.0]).met());
        assert!(!measure(&low, "7", &[6.0]).met());
    }

    #[test]
    fn no_regress_with_eq_uses_distance_to_target() {
        let k = kpi("==", 10.0, true, 0.0);
        // best earlier was 11 (distance 1); now 10 (distance 0): fine
        assert!(measure(&k, "10", &[11.0]).met());
        // best earlier was 10 (distance 0); now 12: target missed anyway, and regressed
        let r = measure(&k, "12", &[10.0]);
        assert!(r.regressed && !r.target_met);
    }

    #[test]
    fn a_failed_measure_is_unmet_with_an_error() {
        let k = kpi(">=", 3.0, false, 0.0);
        let r = measure(&k, "no digits here", &[]);
        assert!(r.value.is_none() && r.error.is_some() && !r.met());
    }

    #[test]
    fn tail_chars_keeps_the_end() {
        assert_eq!(tail_chars("abcdef", 3), "\u{2026}ef");
        assert_eq!(tail_chars("abc", 3), "abc");
    }

    #[test]
    fn glob_exists_literal_and_wildcard() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("a/b")).unwrap();
        std::fs::write(d.path().join("a/b/c.txt"), "x").unwrap();
        assert!(glob_exists(d.path(), "a/b/c.txt").unwrap());
        assert!(!glob_exists(d.path(), "a/b/d.txt").unwrap());
        assert!(glob_exists(d.path(), "a/**/*.txt").unwrap());
        assert!(!glob_exists(d.path(), "a/*.txt").unwrap());
        assert!(glob_exists(d.path(), "[").is_err());
    }

    #[test]
    fn shell_runner_captures_output_and_exit() {
        let d = tempfile::tempdir().unwrap();
        let o = ShellRunner.run(
            "echo out; echo err >&2; exit 3",
            d.path(),
            Duration::from_secs(10),
        );
        assert_eq!(o.exit, Some(3));
        assert!(o.stdout.contains("out") && o.stderr.contains("err"));
        assert!(!o.timed_out);
    }

    #[test]
    fn shell_runner_kills_the_whole_process_group_on_timeout() {
        let d = tempfile::tempdir().unwrap();
        let pidfile = d.path().join("child.pid");
        let cmd = format!("sleep 30 & echo $! > {}; wait", pidfile.display());
        let t = Instant::now();
        let o = ShellRunner.run(&cmd, d.path(), Duration::from_millis(400));
        assert!(o.timed_out);
        assert!(t.elapsed() < Duration::from_secs(5));
        let pid: i32 = std::fs::read_to_string(&pidfile)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        // The grandchild must be gone (reaped by init or dead): kill(pid, 0) fails.
        std::thread::sleep(Duration::from_millis(200));
        let alive = unsafe { libc::kill(pid, 0) } == 0;
        if alive {
            // A zombie still answers kill(0); confirm through /proc where it exists.
            let state = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
            assert!(
                state.contains(") Z"),
                "grandchild {pid} survived the timeout"
            );
        }
    }

    #[test]
    fn shell_runner_caps_output_and_keeps_the_tail() {
        let d = tempfile::tempdir().unwrap();
        let o = ShellRunner.run(
            "yes line | head -c 3000000; echo LAST",
            d.path(),
            Duration::from_secs(20),
        );
        assert!(o.stdout.len() <= STREAM_CAP + 16);
        assert!(o.stdout.trim_end().ends_with("LAST"));
    }

    #[test]
    fn shell_runner_reports_a_missing_directory() {
        let o = ShellRunner.run(
            "true",
            Path::new("/nonexistent/keel/dir"),
            Duration::from_secs(2),
        );
        assert!(o.spawn_error.is_some());
    }
}
