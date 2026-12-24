//! The `keel` command line. All logic lives in the library; this file reads
//! the environment, parses arguments and prints.
//!
//! Hook commands (`stop`, `event`, `context`) always exit 0 and print nothing
//! or one JSON document. User commands exit 0 on success, 1 on a refusal or an
//! error, 2 on a usage error.
use keel::approve::{self, Caller, Tty};
use keel::checks::ShellRunner;
use keel::hooks::{self, ContextHook, Runtime};
use keel::plan::{self, Child, Stamp};
use keel::state::{self, ApprovedStore, Db, Paths};
use keel::ticket::{self, GhCli};
use keel::util::{scrub_cut, Clock, SystemClock};
use keel::{contract, gate, review, status, Error};
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, IsTerminal, Read, Write};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::process::exit;
use std::time::Duration;

const USAGE: &str = "\
keel: a Stop-hook gate that checks agent work against approved objectives, KPIs and specs

Usage: keel <command> [options]

Set up (before approval)
  init [--force]                     write a skeleton keel.toml
  import REF [--objective O1,O2] [--id S5] [--print]
                                     copy a ticket (PATH.md or gh:OWNER/REPO#N) into a spec
  review                             print the contract, every command that will run, and the diff
  approve                            validate, snapshot, take baselines (human terminal only)

Switch (human terminal only)
  off | on                           switch the gate off or on for this project
  blocker close ID [--note TEXT]     close a blocker

During the work
  status [--json]                    show state (runs nothing)
  check [--json]                     evaluate now without counting toward the budget
  plan add --title T --spec S1[,S2] [--files a,b] [--reason R]
  plan split ID --new \"TITLE=S1,S2\" --new \"TITLE=S3\" --reason R
  plan drop ID --reason R
  plan relink ID --spec S1[,S2] --reason R
  plan show [--json]
  blocker add TEXT | blocker add --propose TEXT
  blocker list [--json]
  restore                            rewrite keel.toml from the approved snapshot

Hooks (read a JSON payload on stdin, always exit 0)
  stop | event | context --hook prompt|session-start

  install --claude                   print the Claude Code hooks snippet; writes nothing

Environment: KEEL=0 disables the gate; KEEL_STATE_DIR, XDG_STATE_HOME and HOME choose
where approved contracts are kept (KEEL_STATE_DIR/<id>/approved.db).
";

/// A hook payload larger than this is read only up to the cap and then fails to
/// parse, so the gate fails open. A Stop payload carries one assistant message.
const STDIN_CAP: u64 = 8 * 1024 * 1024;

fn env_str(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|s| !s.is_empty())
}

fn state_base() -> Option<PathBuf> {
    state::state_base(
        env_str("KEEL_STATE_DIR").as_deref(),
        env_str("XDG_STATE_HOME").as_deref(),
        env_str("HOME").as_deref(),
    )
}

fn read_stdin_capped() -> String {
    let mut buf = Vec::new();
    let _ = std::io::stdin()
        .lock()
        .take(STDIN_CAP)
        .read_to_end(&mut buf);
    String::from_utf8_lossy(&buf).into_owned()
}

fn watchdog(secs_millis: u64) {
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(secs_millis));
        // Fail open: the host would kill the hook anyway, and a kill is a
        // non-blocking error. Exit cleanly and print nothing.
        exit(0);
    });
}

fn hook_main(kind: &str, args: &Args) -> ! {
    std::panic::set_hook(Box::new(|_| {
        eprintln!("keel: internal panic, failing open");
    }));
    // Stay inside the host's hook timeouts (Stop 180 s, event 2 s).
    match kind {
        "event" => watchdog(1800),
        "stop" => watchdog(176_000),
        _ => watchdog(8_000),
    }
    let stdin = read_stdin_capped();
    let result = catch_unwind(AssertUnwindSafe(|| {
        let rt = Runtime {
            cwd: std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
            state_base: state_base(),
            disabled: env_str("KEEL").as_deref() == Some("0"),
            clock: &SystemClock,
            runner: &ShellRunner,
            eval_budget: gate::DEFAULT_EVAL_BUDGET,
        };
        match kind {
            "stop" => hooks::stop(&rt, &stdin),
            "event" => {
                hooks::event(&rt, &stdin);
                String::new()
            }
            _ => {
                let hook = match args.value("hook") {
                    Some("session-start") => ContextHook::SessionStart,
                    _ => ContextHook::Prompt,
                };
                hooks::context(&rt, &stdin, hook)
            }
        }
    }));
    if let Ok(out) = result {
        if !out.is_empty() {
            let mut so = std::io::stdout().lock();
            let _ = writeln!(so, "{out}");
            let _ = so.flush();
        }
    }
    exit(0)
}

// --------------------------------------------------------------- arguments

struct Args {
    positional: Vec<String>,
    flags: HashMap<String, Vec<String>>,
    bools: HashSet<String>,
}

const BOOL_FLAGS: &[&str] = &["json", "force", "print", "claude", "help", "version"];

impl Args {
    fn parse(raw: &[String]) -> Result<Args, String> {
        let mut a = Args {
            positional: Vec::new(),
            flags: HashMap::new(),
            bools: HashSet::new(),
        };
        let mut i = 0;
        while i < raw.len() {
            let t = &raw[i];
            if t == "--" {
                a.positional.extend(raw[i + 1..].iter().cloned());
                break;
            }
            if let Some(f) = t.strip_prefix("--") {
                let (name, inline) = match f.split_once('=') {
                    Some((n, v)) => (n.to_string(), Some(v.to_string())),
                    None => (f.to_string(), None),
                };
                if BOOL_FLAGS.contains(&name.as_str()) && inline.is_none() {
                    a.bools.insert(name);
                } else if let Some(v) = inline {
                    a.flags.entry(name).or_default().push(v);
                } else {
                    i += 1;
                    let v = raw
                        .get(i)
                        .ok_or_else(|| format!("--{name} needs a value"))?;
                    a.flags.entry(name).or_default().push(v.clone());
                }
            } else {
                a.positional.push(t.clone());
            }
            i += 1;
        }
        Ok(a)
    }
    fn flag(&self, n: &str) -> bool {
        self.bools.contains(n)
    }
    fn value(&self, n: &str) -> Option<&str> {
        self.flags.get(n).and_then(|v| v.last()).map(|s| s.as_str())
    }
    fn all(&self, n: &str) -> Vec<&str> {
        self.flags
            .get(n)
            .map(|v| v.iter().map(|s| s.as_str()).collect())
            .unwrap_or_default()
    }
    fn list(&self, n: &str) -> Vec<String> {
        self.all(n)
            .iter()
            .flat_map(|v| v.split(','))
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect()
    }
}

// ------------------------------------------------------------------- main

fn fail(msg: impl AsRef<str>) -> ! {
    // A message can quote the file it is about.
    eprintln!("keel: {}", review::visible(msg.as_ref()));
    exit(1)
}

fn usage_error(msg: impl AsRef<str>) -> ! {
    eprintln!("keel: {}\n\nRun `keel help` for usage.", msg.as_ref());
    exit(2)
}

fn ok<T>(r: Result<T, Error>) -> T {
    match r {
        Ok(v) => v,
        Err(e) => fail(e.0),
    }
}

fn project_paths() -> Paths {
    let base = state_base().unwrap_or_else(|| {
        fail("cannot decide where to keep approvals: set HOME or KEEL_STATE_DIR")
    });
    let cwd =
        std::env::current_dir().unwrap_or_else(|e| fail(format!("no working directory: {e}")));
    match state::find_root(&cwd, &base) {
        Some(root) => Paths::new(root, base),
        None => fail("no keel.toml, .keel directory or approval found from here: run `keel init`"),
    }
}

/// The write-gate classification of LORE: `terminal` means a human shell.
fn caller() -> (Caller, Tty) {
    let authority = lore_core::standalone::authority();
    let caller = match authority {
        lore_core::gate::Authority::HumanReview { .. } => Caller::Human,
        other => Caller::Other(other.writer().to_string()),
    };
    (
        caller,
        Tty {
            stdin: std::io::stdin().is_terminal(),
            stdout: std::io::stdout().is_terminal(),
        },
    )
}

fn require_human_or_exit() -> (Caller, Tty) {
    let (c, t) = caller();
    ok(approve::require_human(&c, &t));
    (c, t)
}

fn run_stamp_context(paths: &Paths) -> (Vec<String>, u32) {
    let store = ok(ApprovedStore::open_existing(paths, gate::BUSY_MS)).unwrap_or_else(|| {
        fail("nothing is approved: steps are planned after a human runs `keel approve`")
    });
    let approval = ok(store.latest()).unwrap_or_else(|| fail("nothing is approved"));
    let c = ok(state::parse_approved(&approval));
    let db = ok(Db::open(paths, gate::BUSY_MS));
    let iteration = ok(db.current_run()).map(|r| r.iteration).unwrap_or(0);
    (c.spec_ids(), iteration)
}

fn print_json(v: &serde_json::Value) {
    println!("{}", serde_json::to_string_pretty(v).unwrap_or_default());
}

fn main() {
    let raw: Vec<String> = std::env::args().skip(1).collect();
    let Some(cmd) = raw.first().cloned() else {
        print!("{USAGE}");
        exit(2);
    };
    if matches!(cmd.as_str(), "help" | "--help" | "-h") {
        print!("{USAGE}");
        exit(0);
    }
    if matches!(cmd.as_str(), "--version" | "version" | "-V") {
        println!("keel {}", env!("CARGO_PKG_VERSION"));
        exit(0);
    }
    let args = match Args::parse(&raw[1..]) {
        Ok(a) => a,
        Err(e) => {
            if matches!(cmd.as_str(), "stop" | "event" | "context") {
                exit(0)
            }
            usage_error(e)
        }
    };
    match cmd.as_str() {
        "stop" | "event" | "context" => hook_main(&cmd, &args),
        "init" => cmd_init(&args),
        "import" => cmd_import(&args),
        "review" => print!("{}", ok(review::render(&project_paths()))),
        "approve" => cmd_approve(),
        "off" | "on" => {
            let (c, t) = require_human_or_exit();
            let paths = project_paths();
            ok(approve::set_switch(&paths, &c, &t, cmd == "off"));
            println!(
                "Keel is {} for {}",
                if cmd == "off" { "off" } else { "on" },
                paths.root.display()
            );
        }
        "status" => cmd_status(&args),
        "check" => cmd_check(&args),
        "plan" => cmd_plan(&args),
        "blocker" => cmd_blocker(&args),
        "restore" => {
            let paths = project_paths();
            let sha = ok(approve::restore(&paths));
            println!(
                "keel.toml restored from the approved contract ({})",
                &sha[..8]
            );
        }
        "install" => cmd_install(&args),
        other => usage_error(format!("unknown command {other:?}")),
    }
}

fn cmd_init(args: &Args) {
    let cwd = std::env::current_dir().unwrap_or_else(|e| fail(e.to_string()));
    let path = cwd.join("keel.toml");
    if path.exists() && !args.flag("force") {
        fail(format!(
            "{} exists (use --force to overwrite)",
            path.display()
        ));
    }
    ok(approve::write_atomic(&path, contract::SKELETON.as_bytes()));
    println!("wrote {}", path.display());
    eprintln!(
        "Next: edit it, add `.keel/` to .gitignore, then run `keel review` and, in a terminal, `keel approve`."
    );
}

fn cmd_import(args: &Args) {
    let Some(reference) = args.positional.first() else {
        usage_error("import needs a reference: a Markdown path or gh:OWNER/REPO#N");
    };
    let paths = project_paths();
    let t = if reference.starts_with("gh:") {
        ok(ticket::from_gh(reference, &GhCli))
    } else {
        ok(ticket::from_file(
            &paths.root,
            std::path::Path::new(reference),
        ))
    };
    let objectives = args.list("objective");
    let imported = ok(ticket::import(
        &paths,
        &t,
        &objectives,
        args.value("id"),
        args.flag("print"),
    ));
    if imported.written {
        println!(
            "added spec {} ({}) to keel.toml, sha256 {}",
            imported.id, t.reference, t.sha256
        );
    } else {
        println!("{}", imported.stanza);
    }
    if imported.missing_checks {
        eprintln!(
            "keel: the ticket has no ```keel block with checks; spec {} cannot be approved until it has a check.",
            imported.id
        );
    }
}

fn cmd_approve() {
    let (c, t) = require_human_or_exit();
    let paths = project_paths();
    // One read: the review, the prefix and the approval all use these bytes.
    let bytes = ok(approve::read_contract(&paths));
    let text = ok(review::render_bytes(&paths, &bytes));
    print!("{text}");
    let prepared = ok(approve::prepare_bytes(&bytes));
    let prefix = approve::confirmation_prefix(&prepared.sha256).to_string();
    let base = keel::scope::base_commit(&paths.root);
    let shown: Vec<String> =
        keel::scope::uncommitted(&paths.root, base.as_deref()).into_keys().collect();
    if !shown.is_empty() {
        println!(
            "\nNot committed yet ({}). These count as yours, not as the agent's changes, while they stay as they are:",
            shown.len()
        );
        for file in shown.iter().take(50) {
            println!("  {}", review::visible(file));
        }
        if shown.len() > 50 {
            println!("  ... and {} more", shown.len() - 50);
        }
    }
    print!(
        "\nThis approves the contract above and runs its KPI measures once for the baseline.\n\
Type the first 8 hex digits of the contract hash ({prefix}) to approve, anything else aborts: "
    );
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    let _ = std::io::stdin().lock().read_line(&mut line);
    let approved = ok(approve::approve_bytes(
        &paths,
        &c,
        &t,
        &line,
        &SystemClock,
        &ShellRunner,
        &bytes,
    ));
    println!(
        "\nApproved {} (approval #{}).",
        &approved.sha256[..8],
        approved.approval_id
    );
    println!(
        "Base commit: {}",
        approved
            .base_commit
            .as_deref()
            .unwrap_or("none (not a git repository)")
    );
    println!("Baseline samples (n = 0):");
    for k in &approved.baseline {
        println!(
            "  {} = {}",
            k.id,
            k.value.map(keel::util::fmt_num).unwrap_or_else(|| format!(
                "not measured ({})",
                k.error.clone().unwrap_or_default()
            ))
        );
    }
    println!(
        "Budget window opened; cumulative blocks carried over: {}.",
        approved.run.total_blocks
    );
    for w in &approved.warnings {
        println!("warning: {}", review::visible(w));
    }
    for file in approved.uncommitted.iter().filter(|file| !shown.contains(file)) {
        println!(
            "warning: {} changed after the list above was shown and counts as yours: check it, and approve again if it is not",
            review::visible(file)
        );
    }
}

fn cmd_status(args: &Args) {
    let paths = project_paths();
    let doc = ok(status::collect(&paths, &SystemClock));
    if args.flag("json") {
        print_json(&doc);
    } else {
        print!("{}", status::render_text(&doc));
    }
}

fn cmd_check(args: &Args) {
    let paths = project_paths();
    let out = ok(gate::manual_check(
        &paths,
        &SystemClock,
        &ShellRunner,
        gate::DEFAULT_EVAL_BUDGET,
    ));
    if args.flag("json") {
        print_json(&status::evaluation_json(&out.evaluation, &out.contract));
    } else {
        print!("{}", status::evaluation_text(&out.evaluation));
    }
}

fn cmd_plan(args: &Args) {
    let Some(sub) = args.positional.first().map(|s| s.as_str()) else {
        usage_error("plan needs add, split, drop, relink or show");
    };
    let paths = project_paths();
    if sub == "show" {
        let doc = ok(status::collect(&paths, &SystemClock));
        if args.flag("json") {
            let mut am = Vec::new();
            if let Some(db) = ok(Db::open_existing(&paths, gate::BUSY_MS)) {
                for a in ok(db.amendments()) {
                    am.push(serde_json::json!({
                        "iteration": a.iteration, "step": a.step_id, "action": a.action,
                        "detail": a.detail, "reason": a.reason,
                        "at": keel::util::fmt_ts(a.ts),
                    }));
                }
            }
            print_json(&serde_json::json!({
                "steps": doc["steps"], "uncovered_specs": doc["uncovered_specs"], "amendments": am
            }));
        } else {
            print!("{}", status::render_text(&doc));
            if let Some(db) = ok(Db::open_existing(&paths, gate::BUSY_MS)) {
                let am = ok(db.amendments());
                if !am.is_empty() {
                    println!("Amendments");
                    for a in am {
                        println!(
                            "  #{} iteration {} {} {}{}",
                            a.id,
                            a.iteration,
                            a.action,
                            a.detail,
                            if a.reason.is_empty() {
                                String::new()
                            } else {
                                format!(" -- {}", a.reason)
                            }
                        );
                    }
                }
            }
        }
        return;
    }
    let (known, iteration) = run_stamp_context(&paths);
    let stamp = Stamp {
        known_specs: &known,
        iteration,
        now: SystemClock.now(),
    };
    let mut db = ok(Db::open(&paths, gate::BUSY_MS));
    let reason = args.value("reason").unwrap_or("");
    match sub {
        "add" => {
            let title = args
                .value("title")
                .unwrap_or_else(|| usage_error("plan add needs --title"));
            let specs = args.list("spec");
            let files = args.list("files");
            let s = ok(plan::add(&mut db, &stamp, title, &specs, &files, reason));
            println!(
                "added step {} \"{}\" for {}",
                s.id,
                s.title,
                s.specs.join(",")
            );
        }
        "split" => {
            let id = args
                .positional
                .get(1)
                .unwrap_or_else(|| usage_error("plan split needs a step id"));
            let mut kids = Vec::new();
            for n in args.all("new") {
                let (title, specs) = n.rsplit_once('=').unwrap_or_else(|| {
                    usage_error("--new takes \"TITLE=S1,S2\" (the last '=' separates the specs)")
                });
                kids.push(Child {
                    title: title.to_string(),
                    specs: specs.split(',').map(|s| s.trim().to_string()).collect(),
                });
            }
            let made = ok(plan::split(&mut db, &stamp, id, &kids, reason));
            println!(
                "split {id} into {}",
                made.iter()
                    .map(|s| s.id.clone())
                    .collect::<Vec<_>>()
                    .join(", ")
            );
        }
        "drop" => {
            let id = args
                .positional
                .get(1)
                .unwrap_or_else(|| usage_error("plan drop needs a step id"));
            ok(plan::drop_step(&mut db, &stamp, id, reason));
            println!("dropped {id}");
        }
        "relink" => {
            let id = args
                .positional
                .get(1)
                .unwrap_or_else(|| usage_error("plan relink needs a step id"));
            ok(plan::relink(
                &mut db,
                &stamp,
                id,
                &args.list("spec"),
                reason,
            ));
            println!("relinked {id} to {}", args.list("spec").join(","));
        }
        other => usage_error(format!("unknown plan command {other:?}")),
    }
}

fn cmd_blocker(args: &Args) {
    let Some(sub) = args.positional.first().map(|s| s.as_str()) else {
        usage_error("blocker needs add, list or close");
    };
    match sub {
        "add" => {
            let paths = project_paths();
            let (text, kind) = match args.value("propose") {
                Some(t) => (t.to_string(), "proposal"),
                None => (args.positional[1..].join(" "), "blocker"),
            };
            if text.trim().is_empty() {
                usage_error("blocker add needs text: `keel blocker add TEXT` or `--propose TEXT`");
            }
            let db = ok(Db::open_existing(&paths, gate::BUSY_MS))
                .unwrap_or_else(|| fail("nothing is approved yet"));
            let iteration = ok(db.current_run()).map(|r| r.iteration).unwrap_or(0);
            let id = ok(db.add_blocker(
                SystemClock.now(),
                iteration,
                kind,
                &scrub_cut(text.trim(), 1000),
            ));
            println!("raised {kind} #{id}; the next Stop will hand off to the human");
        }
        "list" => {
            let paths = project_paths();
            let rows = match ok(Db::open_existing(&paths, gate::BUSY_MS)) {
                Some(db) => ok(db.blockers(false)),
                None => Vec::new(),
            };
            if args.flag("json") {
                print_json(&serde_json::json!(rows
                    .iter()
                    .map(|b| serde_json::json!({
                        "id": b.id, "kind": b.kind, "text": b.text, "status": b.status, "note": b.note,
                    }))
                    .collect::<Vec<_>>()));
            } else if rows.is_empty() {
                println!("no blockers");
            } else {
                for b in rows {
                    println!(
                        "#{} [{}] {}: {}{}",
                        b.id,
                        b.kind,
                        b.status,
                        b.text,
                        if b.note.is_empty() {
                            String::new()
                        } else {
                            format!(" (closed: {})", b.note)
                        }
                    );
                }
            }
        }
        "close" => {
            let (c, t) = require_human_or_exit();
            let paths = project_paths();
            let id: i64 = args
                .positional
                .get(1)
                .and_then(|s| s.trim_start_matches('#').parse().ok())
                .unwrap_or_else(|| usage_error("blocker close needs a numeric id"));
            ok(approve::close_blocker(
                &paths,
                &c,
                &t,
                id,
                args.value("note").unwrap_or(""),
                &SystemClock,
            ));
            println!("closed blocker #{id}");
        }
        other => usage_error(format!("unknown blocker command {other:?}")),
    }
}

fn shell_quote(s: &str) -> String {
    if s.bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"/._-+:@".contains(&b))
    {
        s.to_string()
    } else {
        format!("'{}'", s.replace('\'', "'\\''"))
    }
}

fn cmd_install(args: &Args) {
    if !args.flag("claude") {
        usage_error("install needs --claude (the only supported host in v1)");
    }
    let exe = std::env::current_exe()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| "keel".to_string());
    let bin = shell_quote(&exe);
    let hook = |sub: &str, timeout: u32| serde_json::json!([{"hooks": [{"type": "command", "command": format!("{bin} {sub}"), "timeout": timeout}]}]);
    let tool_hook = |sub: &str, timeout: u32| serde_json::json!([{"matcher": "*", "hooks": [{"type": "command", "command": format!("{bin} {sub}"), "timeout": timeout}]}]);
    let snippet = serde_json::json!({
        "hooks": {
            "Stop": hook("stop", 180),
            "PostToolUse": tool_hook("event", 2),
            "PostToolUseFailure": tool_hook("event", 2),
            "UserPromptSubmit": hook("context --hook prompt", 10),
            "SessionStart": hook("context --hook session-start", 10),
        }
    });
    print_json(&snippet);
    eprintln!(
        "keel: nothing was written. Merge the \"hooks\" object above into .claude/settings.json of the\n\
project you want gated (or .claude/settings.local.json). The gate does nothing in a project\n\
that has no approved keel.toml."
    );
}
