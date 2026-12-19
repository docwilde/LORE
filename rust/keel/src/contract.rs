//! The contract: `keel.toml`.
//!
//! The hash of a contract is the SHA-256 of the exact file bytes. The gate
//! reads the file once, hashes those bytes and parses that same buffer, so
//! what is hashed is what is parsed.
use crate::scope;
use crate::util::sha256_hex;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

pub const DEFAULT_TIMEOUT_S: u64 = 60;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Scope {
    #[serde(default)]
    pub allow: Vec<String>,
    #[serde(default)]
    pub deny: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Budget {
    #[serde(default = "d_blocks")]
    pub max_blocks: u32,
    #[serde(default = "d_minutes")]
    pub max_minutes: u32,
    #[serde(default = "d_no_progress")]
    pub max_no_progress: u32,
}

fn d_blocks() -> u32 {
    8
}
fn d_minutes() -> u32 {
    90
}
fn d_no_progress() -> u32 {
    2
}

impl Default for Budget {
    fn default() -> Self {
        Self {
            max_blocks: d_blocks(),
            max_minutes: d_minutes(),
            max_no_progress: d_no_progress(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Measure {
    pub run: String,
    #[serde(default = "d_parse")]
    pub parse: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_s: Option<u64>,
}

fn d_parse() -> String {
    "number".into()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Target {
    pub op: String,
    pub value: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Kpi {
    pub id: String,
    #[serde(default)]
    pub text: String,
    pub measure: Measure,
    pub target: Target,
    #[serde(default)]
    pub no_regress: bool,
    #[serde(default)]
    pub tolerance: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Objective {
    pub id: String,
    pub text: String,
    #[serde(default)]
    pub kpi: Vec<Kpi>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Check {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expect_exit: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_s: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Spec {
    pub id: String,
    pub origin: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub objective: Vec<String>,
    #[serde(default, rename = "ref", skip_serializing_if = "Option::is_none")]
    pub ref_: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ref_sha256: Option<String>,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub check: Vec<Check>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Contract {
    pub keel: u32,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub scope: Option<Scope>,
    #[serde(default)]
    pub budget: Budget,
    #[serde(default)]
    pub objective: Vec<Objective>,
    #[serde(default)]
    pub spec: Vec<Spec>,
}

impl Contract {
    pub fn parse(bytes: &[u8]) -> Result<Contract, String> {
        let text =
            std::str::from_utf8(bytes).map_err(|_| "keel.toml is not valid UTF-8".to_string())?;
        toml::from_str(text).map_err(|e| format!("keel.toml: {}", e.message()))
    }

    pub fn kpis(&self) -> impl Iterator<Item = (&Objective, &Kpi)> {
        self.objective
            .iter()
            .flat_map(|o| o.kpi.iter().map(move |k| (o, k)))
    }

    pub fn spec_ids(&self) -> Vec<String> {
        self.spec.iter().map(|s| s.id.clone()).collect()
    }
}

/// The SHA-256 of the exact bytes.
pub fn hash(bytes: &[u8]) -> String {
    sha256_hex(bytes)
}

/// The text of a ticket as stored in `ref_sha256`.
pub fn ticket_text_hash(text: &str) -> String {
    sha256_hex(text.as_bytes())
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Op {
    Ge,
    Gt,
    Le,
    Lt,
    Eq,
}

impl Op {
    pub fn parse(s: &str) -> Option<Op> {
        Some(match s {
            ">=" => Op::Ge,
            ">" => Op::Gt,
            "<=" => Op::Le,
            "<" => Op::Lt,
            "==" => Op::Eq,
            _ => return None,
        })
    }
    pub fn symbol(self) -> &'static str {
        match self {
            Op::Ge => ">=",
            Op::Gt => ">",
            Op::Le => "<=",
            Op::Lt => "<",
            Op::Eq => "==",
        }
    }
    pub fn holds(self, value: f64, target: f64) -> bool {
        match self {
            Op::Ge => value >= target,
            Op::Gt => value > target,
            Op::Le => value <= target,
            Op::Lt => value < target,
            Op::Eq => (value - target).abs() <= 1e-9 * target.abs().max(1.0),
        }
    }
    /// A number that is larger when the value is better. For `==` the
    /// distance to the target is what counts.
    pub fn goodness(self, value: f64, target: f64) -> f64 {
        match self {
            Op::Ge | Op::Gt => value,
            Op::Le | Op::Lt => -value,
            Op::Eq => -(value - target).abs(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Parse {
    Number,
    Json(String),
    Regex(String),
    Exit,
}

impl Parse {
    pub fn from_spec(s: &str) -> Result<Parse, String> {
        let s = s.trim();
        if s == "number" {
            Ok(Parse::Number)
        } else if s == "exit" {
            Ok(Parse::Exit)
        } else if let Some(p) = s.strip_prefix("json:") {
            if p.is_empty() || !p.starts_with('/') {
                Err(format!("parse {s:?}: a JSON pointer starts with '/'"))
            } else {
                Ok(Parse::Json(p.to_string()))
            }
        } else if let Some(p) = s.strip_prefix("regex:") {
            let re = regex::Regex::new(p).map_err(|e| format!("parse {s:?}: {e}"))?;
            if re.captures_len() < 2 {
                return Err(format!("parse {s:?}: the pattern needs one capture group"));
            }
            Ok(Parse::Regex(p.to_string()))
        } else {
            Err(format!(
                "parse {s:?}: use number, json:/pointer, regex:PATTERN or exit"
            ))
        }
    }
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 32
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Everything wrong with a contract, as human-readable lines. Empty = valid.
pub fn validate(c: &Contract) -> Vec<String> {
    let mut e: Vec<String> = Vec::new();
    if c.keel != 1 {
        e.push(format!("keel = {} is not supported (expected 1)", c.keel));
    }
    if c.title.trim().is_empty() {
        e.push("title is empty".into());
    }
    if c.budget.max_blocks == 0 || c.budget.max_minutes == 0 || c.budget.max_no_progress == 0 {
        e.push("budget values must be at least 1".into());
    }
    if let Some(s) = &c.scope {
        for g in s.allow.iter().chain(s.deny.iter()) {
            if let Err(m) = scope::compile_glob(g) {
                e.push(format!("scope: {m}"));
            }
        }
    }
    if c.objective.is_empty() {
        e.push("no objective: at least one [[objective]] is required".into());
    }
    let mut obj_ids: HashSet<&str> = HashSet::new();
    let mut kpi_ids: HashSet<&str> = HashSet::new();
    for o in &c.objective {
        if !valid_id(&o.id) {
            e.push(format!("objective id {:?} is not a valid id", o.id));
        } else if !obj_ids.insert(o.id.as_str()) {
            e.push(format!("objective {} is defined twice", o.id));
        }
        if o.text.trim().is_empty() {
            e.push(format!("objective {} has no text", o.id));
        }
        if o.kpi.is_empty() {
            e.push(format!("objective {} has no KPI", o.id));
        }
        for k in &o.kpi {
            if !valid_id(&k.id) {
                e.push(format!("KPI id {:?} is not a valid id", k.id));
            } else if !kpi_ids.insert(k.id.as_str()) {
                e.push(format!("KPI {} is defined twice", k.id));
            }
            if k.measure.run.trim().is_empty() {
                e.push(format!("KPI {}: measure.run is empty", k.id));
            }
            if let Err(m) = Parse::from_spec(&k.measure.parse) {
                e.push(format!("KPI {}: {m}", k.id));
            }
            if k.measure.timeout_s == Some(0) {
                e.push(format!("KPI {}: timeout_s must be at least 1", k.id));
            }
            if Op::parse(&k.target.op).is_none() {
                e.push(format!(
                    "KPI {}: target.op {:?} is not one of >= > <= < ==",
                    k.id, k.target.op
                ));
            }
            if !k.target.value.is_finite() {
                e.push(format!("KPI {}: target.value is not a finite number", k.id));
            }
            if !k.tolerance.is_finite() || k.tolerance < 0.0 {
                e.push(format!("KPI {}: tolerance must be 0 or more", k.id));
            }
        }
    }
    let mut spec_ids: HashSet<&str> = HashSet::new();
    for s in &c.spec {
        if !valid_id(&s.id) {
            e.push(format!("spec id {:?} is not a valid id", s.id));
        } else if !spec_ids.insert(s.id.as_str()) {
            e.push(format!("spec {} is defined twice", s.id));
        }
        if s.text.trim().is_empty() {
            e.push(format!("spec {} has no text", s.id));
        }
        match s.origin.as_str() {
            "derived" => {
                if s.objective.is_empty() {
                    e.push(format!("spec {}: a derived spec names an objective", s.id));
                }
            }
            "ticket" => match (&s.ref_, &s.ref_sha256) {
                (Some(r), Some(h)) if !r.trim().is_empty() => {
                    if !h.eq_ignore_ascii_case(&ticket_text_hash(&s.text)) {
                        e.push(format!(
                                "spec {}: ref_sha256 does not match the text (the ticket text was edited)",
                                s.id
                            ));
                    }
                }
                _ => e.push(format!(
                    "spec {}: a ticket spec carries ref and ref_sha256",
                    s.id
                )),
            },
            other => e.push(format!(
                "spec {}: origin {other:?} is not ticket or derived",
                s.id
            )),
        }
        for oid in &s.objective {
            if !obj_ids.contains(oid.as_str()) {
                e.push(format!("spec {}: unknown objective {oid}", s.id));
            }
        }
        if s.check.is_empty() {
            e.push(format!("spec {} has no deterministic check", s.id));
        }
        for (i, ck) in s.check.iter().enumerate() {
            match (&ck.run, &ck.files) {
                (Some(r), None) => {
                    if r.trim().is_empty() {
                        e.push(format!("spec {} check {}: run is empty", s.id, i + 1));
                    }
                    if ck.timeout_s == Some(0) {
                        e.push(format!(
                            "spec {} check {}: timeout_s must be at least 1",
                            s.id,
                            i + 1
                        ));
                    }
                }
                (None, Some(f)) => {
                    if f == "scope" {
                        if c.scope.is_none() {
                            e.push(format!(
                                "spec {} check {}: files = \"scope\" needs a [scope] section",
                                s.id,
                                i + 1
                            ));
                        }
                    } else if let Some(g) = f.strip_prefix("exists:") {
                        if g.is_empty() {
                            e.push(format!(
                                "spec {} check {}: exists: needs a glob",
                                s.id,
                                i + 1
                            ));
                        } else if let Err(m) = scope::compile_glob(g) {
                            e.push(format!("spec {} check {}: {m}", s.id, i + 1));
                        }
                    } else {
                        e.push(format!(
                            "spec {} check {}: files must be \"scope\" or \"exists:<glob>\"",
                            s.id,
                            i + 1
                        ));
                    }
                }
                _ => e.push(format!(
                    "spec {} check {}: give exactly one of run or files",
                    s.id,
                    i + 1
                )),
            }
        }
    }
    e
}

/// Non-fatal observations for `keel review` and `keel approve`.
pub fn warnings(c: &Contract) -> Vec<String> {
    let mut w = Vec::new();
    if c.spec.is_empty() {
        w.push("the contract has no spec: only KPIs are checked".to_string());
    }
    if c.scope.is_none() {
        w.push("no [scope]: edits are not constrained to any paths".to_string());
    }
    w
}

/// One command that runs with the user's privileges.
#[derive(Debug, Clone, PartialEq)]
pub struct CommandEntry {
    pub kind: &'static str,
    pub owner: String,
    pub command: String,
    pub timeout_s: u64,
}

/// Every command the gate can run for this contract, in evaluation order.
pub fn commands(c: &Contract) -> Vec<CommandEntry> {
    let mut out = Vec::new();
    for (_, k) in c.kpis() {
        out.push(CommandEntry {
            kind: "kpi",
            owner: k.id.clone(),
            command: k.measure.run.clone(),
            timeout_s: k.measure.timeout_s.unwrap_or(DEFAULT_TIMEOUT_S),
        });
    }
    for s in &c.spec {
        for ck in &s.check {
            if let Some(r) = &ck.run {
                out.push(CommandEntry {
                    kind: "check",
                    owner: s.id.clone(),
                    command: r.clone(),
                    timeout_s: ck.timeout_s.unwrap_or(DEFAULT_TIMEOUT_S),
                });
            }
        }
    }
    out
}

/// A starter contract written by `keel init`.
pub const SKELETON: &str = r#"keel = 1
title = "Describe the work in one line"

# Files the agent may touch. keel.toml and .keel/ are never counted.
[scope]
allow = ["src/**", "tests/**"]
deny  = []

[budget]
max_blocks = 8        # blocks the gate may issue per approval window
max_minutes = 90      # from the first block of the window
max_no_progress = 2   # consecutive blocks with an unchanged fingerprint

[[objective]]
id = "O1"
text = "State the goal in one sentence"

  [[objective.kpi]]
  id = "K1"
  text = "A number that shows progress, e.g. passing tests"
  measure = { run = "echo 0", parse = "number" }   # replace with a real command
  target = { op = ">=", value = 1 }
  no_regress = true

[[spec]]
id = "S1"
origin = "derived"
objective = ["O1"]
text = "A requirement that can be tested"
check = [{ run = "false", expect_exit = 0 }]       # replace with a real command
"#;

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = r#"
keel = 1
title = "t"
[scope]
allow = ["src/**"]
deny = ["tests/golden/**"]
[[objective]]
id = "O1"
text = "goal"
  [[objective.kpi]]
  id = "K1"
  measure = { run = "echo 3", parse = "number" }
  target = { op = ">=", value = 3 }
[[spec]]
id = "S1"
origin = "derived"
objective = ["O1"]
text = "req"
check = [{ run = "true" }]
"#;

    fn good() -> Contract {
        Contract::parse(GOOD.as_bytes()).unwrap()
    }

    #[test]
    fn parses_and_validates_a_good_contract() {
        let c = good();
        assert_eq!(validate(&c), Vec::<String>::new());
        assert_eq!(c.budget, Budget::default());
        assert_eq!(c.kpis().count(), 1);
    }

    #[test]
    fn hash_is_over_the_exact_bytes() {
        assert_ne!(hash(GOOD.as_bytes()), hash(format!("{GOOD}\n").as_bytes()));
        assert_eq!(hash(b"abc").len(), 64);
    }

    #[test]
    fn unknown_fields_are_rejected() {
        let t = GOOD.replace("title = \"t\"", "title = \"t\"\nextra = 1");
        assert!(Contract::parse(t.as_bytes()).is_err());
    }

    #[test]
    fn rejects_no_objective_no_kpi_no_check() {
        let mut c = good();
        c.objective[0].kpi.clear();
        c.spec[0].check.clear();
        let e = validate(&c).join("\n");
        assert!(e.contains("objective O1 has no KPI"));
        assert!(e.contains("spec S1 has no deterministic check"));
        c.objective.clear();
        assert!(validate(&c).join("\n").contains("no objective"));
    }

    #[test]
    fn derived_spec_names_an_objective_that_exists() {
        let mut c = good();
        c.spec[0].objective.clear();
        assert!(validate(&c)
            .join("\n")
            .contains("derived spec names an objective"));
        c.spec[0].objective = vec!["O9".into()];
        assert!(validate(&c).join("\n").contains("unknown objective O9"));
    }

    #[test]
    fn ticket_spec_needs_a_matching_hash() {
        let mut c = good();
        let text = "Fix the thing".to_string();
        c.spec[0].origin = "ticket".into();
        c.spec[0].objective.clear();
        c.spec[0].text = text.clone();
        assert!(validate(&c).join("\n").contains("ref and ref_sha256"));
        c.spec[0].ref_ = Some("gh:o/r#1".into());
        c.spec[0].ref_sha256 = Some(ticket_text_hash(&text));
        assert_eq!(validate(&c), Vec::<String>::new());
        c.spec[0].text = "Fix the thing, quietly".into();
        assert!(validate(&c).join("\n").contains("does not match the text"));
    }

    #[test]
    fn bad_globs_and_empty_commands_are_rejected() {
        let mut c = good();
        c.scope.as_mut().unwrap().allow.push("src/[".into());
        c.spec[0].check = vec![Check {
            run: Some("  ".into()),
            expect_exit: None,
            timeout_s: None,
            files: None,
        }];
        let e = validate(&c).join("\n");
        assert!(e.contains("bad glob"));
        assert!(e.contains("run is empty"));
    }

    #[test]
    fn check_needs_exactly_one_kind() {
        let mut c = good();
        c.spec[0].check = vec![Check {
            run: Some("true".into()),
            expect_exit: None,
            timeout_s: None,
            files: Some("scope".into()),
        }];
        assert!(validate(&c)
            .join("\n")
            .contains("exactly one of run or files"));
    }

    #[test]
    fn scope_check_needs_a_scope_section() {
        let mut c = good();
        c.scope = None;
        c.spec[0].check = vec![Check {
            run: None,
            expect_exit: None,
            timeout_s: None,
            files: Some("scope".into()),
        }];
        assert!(validate(&c).join("\n").contains("needs a [scope] section"));
    }

    #[test]
    fn parse_specs() {
        assert_eq!(Parse::from_spec("number"), Ok(Parse::Number));
        assert_eq!(Parse::from_spec("exit"), Ok(Parse::Exit));
        assert_eq!(
            Parse::from_spec("json:/a/b"),
            Ok(Parse::Json("/a/b".into()))
        );
        assert!(Parse::from_spec("json:a").is_err());
        assert!(Parse::from_spec("regex:(\\d+) passed").is_ok());
        assert!(Parse::from_spec("regex:\\d+").is_err());
        assert!(Parse::from_spec("regex:(").is_err());
        assert!(Parse::from_spec("lines").is_err());
    }

    #[test]
    fn ops() {
        assert!(Op::Ge.holds(3.0, 3.0));
        assert!(!Op::Gt.holds(3.0, 3.0));
        assert!(Op::Le.holds(2.0, 3.0));
        assert!(!Op::Lt.holds(3.0, 3.0));
        assert!(Op::Eq.holds(3.0, 3.0));
        assert!(!Op::Eq.holds(3.1, 3.0));
        assert!(Op::Ge.goodness(5.0, 3.0) > Op::Ge.goodness(4.0, 3.0));
        assert!(Op::Le.goodness(4.0, 9.0) > Op::Le.goodness(5.0, 9.0));
        assert!(Op::Eq.goodness(4.0, 3.0) > Op::Eq.goodness(7.0, 3.0));
    }

    #[test]
    fn lists_every_command() {
        let c = good();
        let cmds = commands(&c);
        assert_eq!(cmds.len(), 2);
        assert_eq!(cmds[0].kind, "kpi");
        assert_eq!(cmds[1].command, "true");
        assert_eq!(cmds[1].timeout_s, 60);
    }

    #[test]
    fn skeleton_is_a_valid_contract() {
        let c = Contract::parse(SKELETON.as_bytes()).unwrap();
        assert_eq!(validate(&c), Vec::<String>::new());
    }
}
