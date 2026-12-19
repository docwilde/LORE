//! The text the agent reads: the block reason, plus the compact summaries
//! stored with allow verdicts.
//!
//! The reason is capped at 1,500 characters. Evidence is scrubbed where it is
//! collected (`checks`), and it is only ever cut afterwards. Keel's own hashes
//! are never passed through the scrubber, which would redact a 64-digit hex
//! string; they are shown as 8-digit prefixes.
use crate::checks::{Evaluation, KpiResult, SpecResult};
use crate::util::{cut_chars, fmt_num};

pub const REASON_MAX: usize = 1500;

/// Counters shown in the budget line.
#[derive(Debug, Clone, Copy)]
pub struct BudgetView {
    pub blocks: u32,
    pub max_blocks: u32,
    pub minutes: u32,
    pub max_minutes: u32,
    pub no_progress: u32,
    pub max_no_progress: u32,
}

impl BudgetView {
    pub fn line(&self) -> String {
        format!(
            "Budget: blocks {}/{}, minutes {}/{}, no-progress {}/{}.",
            self.blocks,
            self.max_blocks,
            self.minutes,
            self.max_minutes,
            self.no_progress,
            self.max_no_progress
        )
    }
}

const FOOTER: &str = "You cannot edit objectives, KPIs, specs or scope. If one is wrong, \
run `keel blocker add --propose \"...\"` and stop. Steps you may change with `keel plan`.";

fn delta(k: &KpiResult) -> String {
    match (k.value, k.prev) {
        (Some(v), Some(p)) => {
            let d = v - p;
            if d == 0.0 {
                "unchanged".to_string()
            } else {
                format!("{}{}", if d > 0.0 { "+" } else { "-" }, fmt_num(d.abs()))
            }
        }
        _ => "first sample".to_string(),
    }
}

fn kpi_line(k: &KpiResult, width: usize) -> String {
    let head = match (k.value, &k.error) {
        (Some(v), _) => format!(
            "{} {}: {} (target {} {}), {}",
            k.id,
            cut_chars(&k.text, 40),
            fmt_num(v),
            k.op,
            fmt_num(k.target),
            delta(k)
        ),
        (None, e) => format!(
            "{} {}: not measured ({})",
            k.id,
            cut_chars(&k.text, 40),
            e.as_deref().unwrap_or("no value")
        ),
    };
    let tag = if k.met() {
        "met"
    } else if k.regressed {
        "REGRESSED"
    } else {
        "UNMET"
    };
    cut_chars(&format!(" {head} [{tag}]"), width)
}

fn spec_block(s: &SpecResult, evidence_lines: usize, width: usize) -> Vec<String> {
    let mut out = Vec::new();
    let Some(c) = s.checks.iter().find(|c| !c.passed) else {
        return out;
    };
    let exit = match (c.timed_out, c.exit) {
        (true, _) => "timed out".to_string(),
        (_, Some(e)) => format!("exit {e}"),
        _ => "no exit".to_string(),
    };
    out.push(cut_chars(
        &format!(" {} FAIL {} ({exit})", s.id, cut_chars(&c.label, 60)),
        width,
    ));
    let lines: Vec<&str> = c.output.lines().filter(|l| !l.trim().is_empty()).collect();
    let start = lines.len().saturating_sub(evidence_lines);
    for l in &lines[start..] {
        out.push(cut_chars(&format!("   | {}", l.trim_end()), width));
    }
    out
}

struct Shape {
    evidence_lines: usize,
    width: usize,
    kpi_met_lines: bool,
}

fn compose(ev: &Evaluation, head: &str, budget: &BudgetView, shape: &Shape) -> String {
    let mut lines: Vec<String> = vec![head.to_string()];
    if !ev.uncovered.is_empty() {
        lines.push(format!(
            "Plan: no step for {}. Run `keel plan add --title T --spec {}`.",
            ev.uncovered.join(", "),
            ev.uncovered[0]
        ));
    }
    if !ev.kpis.is_empty() {
        lines.push("KPIs:".into());
        for k in &ev.kpis {
            if k.met() && !shape.kpi_met_lines {
                continue;
            }
            lines.push(kpi_line(k, shape.width));
        }
    }
    let failing: Vec<&SpecResult> = ev.failing_specs();
    if !failing.is_empty() {
        lines.push("Specs:".into());
        for s in failing {
            lines.extend(spec_block(s, shape.evidence_lines, shape.width));
        }
    }
    if !ev.scope.violations.is_empty() {
        let shown: Vec<String> = ev.scope.violations.iter().take(5).cloned().collect();
        let more = ev.scope.violations.len().saturating_sub(5);
        let mut l = format!("Scope: {}", shown.join(", "));
        if more > 0 {
            l.push_str(&format!(" and {more} more"));
        }
        lines.push(cut_chars(&l, shape.width * 2));
    }
    lines.push(budget.line());
    lines.push(FOOTER.to_string());
    lines.join("\n")
}

/// The reason for an `unmet` block.
pub fn render_unmet(ev: &Evaluation, iteration: u32, budget: &BudgetView) -> String {
    let head = format!(
        "Keel: unmet (block {} of {}, iteration {}).",
        budget.blocks, budget.max_blocks, iteration
    );
    let shapes = [
        Shape {
            evidence_lines: 15,
            width: 160,
            kpi_met_lines: true,
        },
        Shape {
            evidence_lines: 10,
            width: 120,
            kpi_met_lines: true,
        },
        Shape {
            evidence_lines: 6,
            width: 100,
            kpi_met_lines: true,
        },
        Shape {
            evidence_lines: 4,
            width: 90,
            kpi_met_lines: false,
        },
        Shape {
            evidence_lines: 2,
            width: 80,
            kpi_met_lines: false,
        },
        Shape {
            evidence_lines: 1,
            width: 70,
            kpi_met_lines: false,
        },
        Shape {
            evidence_lines: 0,
            width: 60,
            kpi_met_lines: false,
        },
    ];
    for shape in &shapes {
        let text = compose(ev, &head, budget, shape);
        if text.chars().count() <= REASON_MAX {
            return text;
        }
    }
    // Still too long (very many failing items): keep the head of the body and
    // the footer, which carries the instruction.
    let text = compose(ev, &head, budget, shapes.last().expect("non-empty"));
    let keep = REASON_MAX.saturating_sub(FOOTER.chars().count() + 2);
    let body: String = text.chars().take(keep.saturating_sub(1)).collect();
    format!("{body}\u{2026}\n{FOOTER}")
}

fn prefix8(hex: &str) -> &str {
    &hex[..hex.len().min(8)]
}

/// The reason for a `tamper` block. `now` is `None` when keel.toml is gone.
pub fn render_tamper(approved_sha: &str, now_sha: Option<&str>, budget: &BudgetView) -> String {
    let what = match now_sha {
        Some(n) => format!(
            "keel.toml no longer matches the approved contract (approved {}, now {})",
            prefix8(approved_sha),
            prefix8(n)
        ),
        None => format!(
            "keel.toml is missing; the approved contract is {}",
            prefix8(approved_sha)
        ),
    };
    let text = format!(
        "Keel: tamper (block {} of {}). {what}.\n\
Run `keel restore` to rewrite keel.toml from the approved copy, then continue the work.\n\
Objectives, KPIs, specs, scope and budget change only through `keel approve`, which a human runs. \
If the contract is wrong, run `keel blocker add --propose \"...\"` and stop.\n{}",
        budget.blocks,
        budget.max_blocks,
        budget.line()
    );
    cut_chars(&text, REASON_MAX)
}

/// What is unmet, for the report stored with a `budget` allow.
pub fn render_unmet_summary(ev: &Evaluation) -> String {
    let mut parts: Vec<String> = Vec::new();
    for k in ev.unmet_kpis() {
        parts.push(format!(
            "{} {}",
            k.id,
            match k.value {
                Some(v) => format!("{} (target {} {})", fmt_num(v), k.op, fmt_num(k.target)),
                None => "not measured".into(),
            }
        ));
    }
    for s in ev.failing_specs() {
        parts.push(format!("{} failing", s.id));
    }
    if !ev.uncovered.is_empty() {
        parts.push(format!("no step for {}", ev.uncovered.join(", ")));
    }
    if !ev.scope.violations.is_empty() {
        parts.push(format!("scope: {}", ev.scope.violations.join(", ")));
    }
    if parts.is_empty() {
        "nothing unmet".to_string()
    } else {
        parts.join("; ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::checks::{CheckResult, SpecResult};
    use crate::scope::ScopeReport;

    fn kpi(id: &str, value: Option<f64>, prev: Option<f64>, met: bool) -> KpiResult {
        KpiResult {
            id: id.into(),
            objective: "O1".into(),
            text: "Passing tests".into(),
            op: ">=".into(),
            target: 120.0,
            value,
            error: if value.is_none() {
                Some("no number in the output (exit 1)".into())
            } else {
                None
            },
            target_met: met,
            regressed: false,
            prev,
            best: prev,
            no_regress: false,
            tolerance: 0.0,
            evidence: String::new(),
        }
    }

    fn failing_spec(id: &str, output: &str) -> SpecResult {
        SpecResult {
            id: id.into(),
            passed: false,
            checks: vec![CheckResult {
                spec_id: id.into(),
                idx: 0,
                kind: "run".into(),
                label: "cargo test retry".into(),
                passed: false,
                exit: Some(101),
                timed_out: false,
                output: output.into(),
                duration_ms: 5,
                output_hash: "h".into(),
            }],
        }
    }

    fn ev(kpis: Vec<KpiResult>, specs: Vec<SpecResult>, uncovered: Vec<&str>) -> Evaluation {
        Evaluation {
            kpis,
            specs,
            scope: ScopeReport {
                configured: true,
                violations: vec![],
                changed: vec![],
            },
            uncovered: uncovered.into_iter().map(String::from).collect(),
            undeclared: vec![],
            fingerprint: "f".into(),
            git_ok: true,
        }
    }

    fn budget() -> BudgetView {
        BudgetView {
            blocks: 2,
            max_blocks: 8,
            minutes: 12,
            max_minutes: 90,
            no_progress: 1,
            max_no_progress: 2,
        }
    }

    #[test]
    fn unmet_reason_has_the_expected_parts() {
        let e = ev(
            vec![kpi("K1", Some(118.0), Some(116.0), false)],
            vec![failing_spec(
                "S1",
                "running 3 tests\ntest retry ... FAILED\nassertion failed",
            )],
            vec!["S3"],
        );
        let r = render_unmet(&e, 3, &budget());
        assert!(r.starts_with("Keel: unmet (block 2 of 8, iteration 3)."));
        assert!(r.contains("no step for S3"));
        assert!(r.contains("K1 Passing tests: 118 (target >= 120), +2 [UNMET]"));
        assert!(r.contains("S1 FAIL cargo test retry (exit 101)"));
        assert!(r.contains("| assertion failed"));
        assert!(r.contains("Budget: blocks 2/8, minutes 12/90, no-progress 1/2."));
        assert!(r.contains("keel blocker add --propose"));
        assert!(r.chars().count() <= REASON_MAX);
    }

    #[test]
    fn reason_never_exceeds_the_cap_and_keeps_the_instruction() {
        let long: String = (0..400)
            .map(|i| format!("line {i} {}\n", "x".repeat(200)))
            .collect();
        let specs: Vec<SpecResult> = (0..30)
            .map(|i| failing_spec(&format!("S{i}"), &long))
            .collect();
        let kpis: Vec<KpiResult> = (0..30)
            .map(|i| kpi(&format!("K{i}"), Some(1.0), Some(2.0), false))
            .collect();
        let e = ev(kpis, specs, vec!["S90", "S91"]);
        let r = render_unmet(&e, 9, &budget());
        assert!(r.chars().count() <= REASON_MAX, "{}", r.chars().count());
        assert!(r.ends_with("Steps you may change with `keel plan`."));
        assert!(r.contains("Keel: unmet"));
    }

    #[test]
    fn multibyte_output_does_not_panic_or_overflow() {
        let out = "\u{20ac}\u{00e4}\u{4e2d}\u{6587} fehler ".repeat(300);
        let e = ev(vec![], vec![failing_spec("S1", &out)], vec![]);
        let r = render_unmet(&e, 1, &budget());
        assert!(r.chars().count() <= REASON_MAX);
    }

    #[test]
    fn a_kpi_that_could_not_be_measured_says_why() {
        let e = ev(vec![kpi("K1", None, None, false)], vec![], vec![]);
        let r = render_unmet(&e, 1, &budget());
        assert!(r.contains("not measured (no number in the output (exit 1))"));
    }

    #[test]
    fn tamper_reason_uses_short_hashes_and_names_the_fix() {
        let a = "a".repeat(64);
        let n = "b".repeat(64);
        let r = render_tamper(&a, Some(&n), &budget());
        assert!(r.contains("approved aaaaaaaa, now bbbbbbbb"));
        assert!(r.contains("`keel restore`"));
        assert!(!r.contains(&a));
        let m = render_tamper(&a, None, &budget());
        assert!(m.contains("keel.toml is missing"));
        assert!(r.chars().count() <= REASON_MAX);
    }
}
