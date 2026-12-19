//! `keel status` and the JSON of `keel check`. Read-only: neither runs a
//! command from the contract.
use crate::checks::{uncovered_specs, Evaluation};
use crate::contract::{self, Contract, Op};
use crate::gate::{self, Integrity};
use crate::plan::step_state;
use crate::state::{self, ApprovedStore, Db, Paths};
use crate::util::{fmt_num, fmt_ts, Clock};
use crate::Result;
use serde_json::{json, Value};

pub fn collect(paths: &Paths, clock: &dyn Clock) -> Result<Value> {
    let root = paths.root.to_string_lossy().to_string();
    let Some(store) = ApprovedStore::open_existing(paths, gate::BUSY_MS)? else {
        return Ok(json!({"root": root, "active": false, "reason": "no approved contract"}));
    };
    let Some(approval) = store.latest()? else {
        return Ok(json!({"root": root, "active": false, "reason": "no approved contract"}));
    };
    let off = store.is_off()?;
    let approved: Contract = state::parse_approved(&approval)?;
    let integrity = gate::verify_contract(paths, &approval)?;
    let (matches, current_sha) = match &integrity {
        Integrity::Match(_) => (true, Some(approval.sha256.clone())),
        Integrity::Mismatch(s) => (false, s.clone()),
    };
    let db = Db::open_existing(paths, gate::BUSY_MS)?;
    let mut doc = json!({
        "root": root,
        "off": off,
        "contract": {
            "title": approved.title,
            "approved_sha256": approval.sha256,
            "current_sha256": current_sha,
            "matches_approved": matches,
            "approved_at": fmt_ts(approval.ts),
            "base_commit": approval.base_commit,
        },
        "budget": {
            "max_blocks": approved.budget.max_blocks,
            "max_minutes": approved.budget.max_minutes,
            "max_no_progress": approved.budget.max_no_progress,
        },
    });
    let Some(db) = db else {
        doc["active"] = json!(!off);
        doc["reason"] = json!("no run state yet");
        return Ok(doc);
    };
    let Some(run) = db.current_run()? else {
        doc["active"] = json!(!off);
        doc["reason"] = json!("no run state yet");
        return Ok(doc);
    };
    let now = clock.now();
    doc["active"] = json!(!off && run.status != "done");
    doc["run"] = json!({
        "status": run.status,
        "iteration": run.iteration,
        "window_blocks": run.window_blocks,
        "total_blocks": run.total_blocks,
        "no_progress": run.no_progress,
        "minutes": gate::budget_view(&run, &approved, now).minutes,
        "last_verdict": run.last_verdict,
        "opened_at": fmt_ts(run.opened_at),
        "iterations_counted": db.iteration_count(run.id, false)?,
        "manual_checks": db.iteration_count(run.id, true)?,
    });
    if let Some(s) = db.last_stop()? {
        doc["last_stop"] = json!({"at": fmt_ts(s.ts), "iteration": s.iteration, "verdict": s.verdict, "detail": s.detail});
    }
    let samples = db.last_samples(run.id)?;
    let kpis: Vec<Value> = approved
        .kpis()
        .map(|(o, k)| {
            let s = samples.get(&k.id);
            let value = s.and_then(|s| s.value);
            let target_met = value.map(|v| {
                Op::parse(&k.target.op)
                    .map(|op| op.holds(v, k.target.value))
                    .unwrap_or(false)
            });
            json!({
                "id": k.id, "objective": o.id, "text": k.text,
                "target": {"op": k.target.op, "value": k.target.value},
                "last": value,
                "last_is_manual": s.map(|s| s.manual),
                "target_met": target_met,
            })
        })
        .collect();
    doc["kpis"] = json!(kpis);
    let latest = db.latest_spec_status(run.id)?;
    doc["specs"] = json!(approved
        .spec
        .iter()
        .map(|s| json!({
            "id": s.id, "origin": s.origin, "text": crate::util::cut_chars(&s.text, 120),
            "passed": latest.get(&s.id).copied(),
        }))
        .collect::<Vec<_>>());
    let steps = db.steps()?;
    doc["steps"] = json!(steps
        .iter()
        .map(|s| json!({
            "id": s.id, "title": s.title, "state": step_state(s, &latest),
            "specs": s.specs, "files": s.files, "parent": s.parent,
        }))
        .collect::<Vec<_>>());
    doc["uncovered_specs"] = json!(uncovered_specs(&approved, &steps));
    doc["amendments"] = json!(db.amendments()?.len());
    doc["blockers"] = json!(db
        .blockers(false)?
        .iter()
        .map(|b| json!({"id": b.id, "kind": b.kind, "text": b.text, "status": b.status, "note": b.note}))
        .collect::<Vec<_>>());
    doc["events"] = json!(db.event_count()?);
    Ok(doc)
}

pub fn render_text(doc: &Value) -> String {
    let mut o = String::new();
    let s = |v: &Value| v.as_str().unwrap_or("").to_string();
    o.push_str(&format!("project   {}\n", s(&doc["root"])));
    if doc["contract"].is_null() {
        o.push_str(&format!("Keel is inactive: {}\n", s(&doc["reason"])));
        return o;
    }
    let c = &doc["contract"];
    o.push_str(&format!(
        "contract  {} (approved {}, sha256 {})\n",
        s(&c["title"]),
        s(&c["approved_at"]),
        s(&c["approved_sha256"]).chars().take(8).collect::<String>()
    ));
    if c["matches_approved"] == json!(false) {
        o.push_str("          keel.toml DIFFERS from the approved contract: run `keel restore`\n");
    }
    if doc["off"] == json!(true) {
        o.push_str("          the gate is switched off (`keel on`, human only)\n");
    }
    if doc["run"].is_null() {
        o.push_str(&format!("run       {}\n", s(&doc["reason"])));
        return o;
    }
    let r = &doc["run"];
    let b = &doc["budget"];
    o.push_str(&format!(
        "run       {}, iteration {}, blocks {}/{} (cumulative {}), minutes {}/{}, no-progress {}/{}, last verdict {}\n",
        s(&r["status"]),
        r["iteration"],
        r["window_blocks"],
        b["max_blocks"],
        r["total_blocks"],
        r["minutes"],
        b["max_minutes"],
        r["no_progress"],
        b["max_no_progress"],
        r["last_verdict"].as_str().unwrap_or("none"),
    ));
    if let Some(ls) = doc.get("last_stop") {
        o.push_str(&format!(
            "last stop {} {}: {}\n",
            s(&ls["at"]),
            s(&ls["verdict"]),
            s(&ls["detail"])
        ));
    }
    o.push_str("KPIs\n");
    for k in doc["kpis"].as_array().into_iter().flatten() {
        let last = k["last"]
            .as_f64()
            .map(fmt_num)
            .unwrap_or_else(|| "n/a".into());
        o.push_str(&format!(
            "  {} {}: {} (target {} {}){}\n",
            s(&k["id"]),
            s(&k["text"]),
            last,
            s(&k["target"]["op"]),
            fmt_num(k["target"]["value"].as_f64().unwrap_or(0.0)),
            if k["last_is_manual"] == json!(true) {
                " [manual sample]"
            } else {
                ""
            }
        ));
    }
    o.push_str("Specs\n");
    for sp in doc["specs"].as_array().into_iter().flatten() {
        let state = match sp["passed"].as_bool() {
            Some(true) => "pass",
            Some(false) => "FAIL",
            None => "not checked",
        };
        o.push_str(&format!(
            "  {} [{}] {}: {}\n",
            s(&sp["id"]),
            s(&sp["origin"]),
            state,
            s(&sp["text"])
        ));
    }
    o.push_str("Steps\n");
    for st in doc["steps"].as_array().into_iter().flatten() {
        o.push_str(&format!(
            "  {} {} [{}] ({})\n",
            s(&st["id"]),
            s(&st["title"]),
            st["specs"]
                .as_array()
                .map(|a| a
                    .iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(","))
                .unwrap_or_default(),
            s(&st["state"])
        ));
    }
    if let Some(u) = doc["uncovered_specs"].as_array().filter(|a| !a.is_empty()) {
        o.push_str(&format!(
            "  no step for {}\n",
            u.iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    let open: Vec<&Value> = doc["blockers"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|b| b["status"] == json!("open"))
        .collect();
    if !open.is_empty() {
        o.push_str("Open blockers\n");
        for b in open {
            o.push_str(&format!(
                "  #{} [{}] {}\n",
                b["id"],
                s(&b["kind"]),
                s(&b["text"])
            ));
        }
    }
    o
}

/// The evaluation as JSON, for `keel check --json`.
pub fn evaluation_json(ev: &Evaluation, contract: &Contract) -> Value {
    json!({
        "would_pass": ev.all_met(),
        "kpis": ev.kpis.iter().map(|k| json!({
            "id": k.id, "objective": k.objective, "text": k.text,
            "value": k.value, "error": k.error,
            "target": {"op": k.op, "value": k.target},
            "target_met": k.target_met, "regressed": k.regressed, "met": k.met(),
            "previous": k.prev, "best": k.best,
        })).collect::<Vec<_>>(),
        "specs": ev.specs.iter().map(|s| json!({
            "id": s.id, "passed": s.passed,
            "checks": s.checks.iter().map(|c| json!({
                "kind": c.kind, "label": c.label, "passed": c.passed,
                "exit": c.exit, "timed_out": c.timed_out, "output": c.output,
                "duration_ms": c.duration_ms,
            })).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
        "scope": {"configured": ev.scope.configured, "violations": ev.scope.violations, "changed": ev.scope.changed},
        "uncovered_specs": ev.uncovered,
        "undeclared_files": ev.undeclared,
        "all_specs": contract::Contract::spec_ids(contract),
        "git": ev.git_ok,
    })
}

pub fn evaluation_text(ev: &Evaluation) -> String {
    let mut o = String::new();
    o.push_str(if ev.all_met() {
        "Everything is met: a Stop now would pass.\n"
    } else {
        "Not met. A Stop now would block.\n"
    });
    for k in &ev.kpis {
        let tag = if k.met() {
            "met"
        } else if k.regressed {
            "REGRESSED"
        } else {
            "UNMET"
        };
        let v = k
            .value
            .map(fmt_num)
            .unwrap_or_else(|| format!("not measured ({})", k.error.clone().unwrap_or_default()));
        o.push_str(&format!(
            "  {} {}: {} (target {} {}) [{}]\n",
            k.id,
            k.text,
            v,
            k.op,
            fmt_num(k.target),
            tag
        ));
    }
    for s in &ev.specs {
        o.push_str(&format!(
            "  {} {}\n",
            s.id,
            if s.passed { "pass" } else { "FAIL" }
        ));
        for c in s.checks.iter().filter(|c| !c.passed) {
            o.push_str(&format!(
                "    {} (exit {:?}{})\n",
                c.label,
                c.exit,
                if c.timed_out { ", timed out" } else { "" }
            ));
            for l in c
                .output
                .lines()
                .rev()
                .take(15)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
            {
                o.push_str(&format!("      | {l}\n"));
            }
        }
    }
    if !ev.uncovered.is_empty() {
        o.push_str(&format!("  no step for {}\n", ev.uncovered.join(", ")));
    }
    if !ev.scope.violations.is_empty() {
        o.push_str(&format!("  scope: {}\n", ev.scope.violations.join(", ")));
    }
    o
}
