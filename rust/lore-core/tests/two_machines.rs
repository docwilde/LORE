//! Two machines with one repository at two paths: what one writes, the other
//! must read, review and end up with.
#![cfg(unix)]
use lore_core::{
    beliefs, config, config::Config, filemap, gate, gate::Authority, memory, pending, standalone_ops, store,
    sync_apply, Core,
};
use serde_json::{json, Value};
use std::{
    fs,
    io::Write,
    path::PathBuf,
    process::{Command, Stdio},
};

const KEY: &str = "lore-sync-protocol-test-key-DO-NOT-USE-IN-PRODUCTION";
const REMOTE: &str = "github.com/owned/fixture";
const CLASSES: [&str; 5] = ["memory", "filemap", "beliefs", "pending", "skills"];

struct Machine {
    dir: tempfile::TempDir,
    cfg: Config,
    checkout: PathBuf,
}

impl Machine {
    fn new(checkout: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = Config::for_root(dir.path().join("lore"));
        cfg.sync.enabled = true;
        cfg.sync.key = Some(KEY.into());
        cfg.sync.classes = CLASSES.map(String::from).into_iter().collect();
        let checkout = dir.path().join(checkout);
        fs::create_dir_all(checkout.join(".git")).unwrap();
        fs::write(checkout.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
        let machine = Self { dir, cfg, checkout };
        machine.remote(Some("git@github.com:Owned/Fixture.git"));
        machine
    }
    fn remote(&self, url: Option<&str>) {
        let text = url.map_or(String::new(), |url| format!("[remote \"origin\"]\n\turl = {url}\n"));
        fs::write(self.checkout.join(".git/config"), text).unwrap();
    }
    fn lore(&self, args: &[&str], input: &str) -> String {
        self.lore_as("claude-code_2.1.228_agent", args, input)
    }
    fn classes(&self) -> String {
        self.cfg.sync.classes.iter().cloned().collect::<Vec<_>>().join(",")
    }
    fn lore_as(&self, agent: &str, args: &[&str], input: &str) -> String {
        let mut child = Command::new(env!("CARGO_BIN_EXE_lore-rs"))
            .args(args)
            .env_clear()
            .env("HOME", self.dir.path())
            .env("LORE_ROOT", &self.cfg.root)
            .env("LORE_PROJECTS_DIR", &self.cfg.projects)
            .env("LORE_SYNC_HMAC_KEY", KEY)
            .env("LORE_SYNC_CLASSES", self.classes())
            // Nothing here contacts it.
            .env("LORE_SYNC_URL", "http://127.0.0.1:9")
            .env("LORE_SYNC_TOKEN", "fixture-token")
            .env("LORE_SYNC_PULL_AT_START", "0")
            .env("AI_AGENT", agent)
            .current_dir(&self.checkout)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap()
    }
    fn session(&self, engine: &str) {
        let input = json!({"cwd":self.checkout,"session_id":"owned-session"}).to_string();
        self.lore(&["hook", "--engine", engine, "--event", "session-start"], &input);
    }
    fn remember(&self, text: &str) {
        self.lore(&["memory", "add", "--scope", "project", text], "");
    }
    fn slug(&self) -> String {
        config::project_slug(&self.checkout)
    }
    /// What a session in the checkout is shown.
    fn project_memory(&self) -> Vec<String> {
        let path = memory::Scope::Project.path(&self.cfg, &self.slug()).unwrap();
        memory::read_entries(&path).unwrap()
    }
    fn map(&self) -> Vec<String> {
        memory::read_entries(&filemap::path(&self.cfg, &self.slug()).unwrap()).unwrap()
    }
    /// What `lore doctor` lists as filed under no checkout.
    fn waiting(&self) -> Vec<Value> {
        let doctor: Value = serde_json::from_str(&self.lore(&["doctor"], "")).unwrap();
        doctor["synced_without_checkout"].as_array().unwrap().clone()
    }
    fn believe(&self, claim: &str) -> i64 {
        let auth = Authority::Interactive { agent: "fixture".into(), engine: "claude".into() };
        let request = json!({"subject":"user","claim":claim,"confidence":0.9});
        beliefs::insert(&self.cfg, &request, &auth).unwrap()["id"].as_i64().unwrap()
    }
    /// The status of the belief with this claim.
    fn status(&self, claim: &str) -> String {
        store::connect(&self.cfg)
            .unwrap()
            .query_row("SELECT status FROM beliefs WHERE claim=?", [claim], |r| r.get(0))
            .unwrap()
    }
    /// The staged proposals a session in the checkout can review.
    fn proposals(&self) -> Vec<(String, Value)> {
        let request = json!({"cwd":self.checkout,"limit":50});
        let rows = pending::list(&self.cfg, &request).unwrap();
        rows.as_array()
            .unwrap()
            .iter()
            .map(|row| {
                let id = row["pid"].as_str().unwrap().to_owned();
                let path = self.cfg.root.join(format!("pending/{id}.json"));
                (id, pending::snapshot(&path).unwrap().item)
            })
            .collect()
    }
    /// A person's answer to one proposal, after a full review.
    fn decide(&self, pid: &str, decision: &str) -> Value {
        let mut request = json!({"cwd":self.checkout,"pid":pid});
        let review = pending::review(&self.cfg, &request).unwrap();
        request["op"] = json!("resolve_reviewed_v1");
        request["decision"] = json!(decision);
        request["expected"] = json!({"sha256":review["sha256"],"inode":review["inode"]});
        let person = Authority::HumanReview { agent: "fixture".into(), engine: "claude".into() };
        pending::mark_full_review(&self.cfg, &request, &person).unwrap();
        Core::new(self.cfg.clone(), person).execute(&request).unwrap()
    }
    /// The machine's own operations, as a hub would hand them out.
    fn sent(&self) -> Vec<Value> {
        let page = lore_core::sync_network::ops_page(&self.cfg, 0, 500, None).unwrap();
        page["ops"].as_array().unwrap().clone()
    }
    /// One pull from the other machine, over a socket.
    fn pull(&self, source: &Machine) -> Value {
        use lore_core::sync_network::{pull, PeerServer, Transport};
        let server = PeerServer {
            machine_id: "source".into(),
            cfg: source.cfg.clone(),
            loopback: true,
            auth: "none".into(),
            allow: Default::default(),
            secret: Some("fixture-secret".into()),
        };
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let serving = std::thread::spawn(move || server.connection(listener.accept().unwrap().0));
        let transport = Transport::new(&url, Some("fixture-secret".into()), "peer:source".into()).unwrap();
        // Each server has a port of its own, and the cursor belongs to the address.
        let moved = "UPDATE sync_peers SET peer=? WHERE pulled_cursor IS NOT NULL";
        store::connect(&self.cfg).unwrap().execute(moved, [transport.cursor_key()]).unwrap();
        let report = pull(&self.cfg, &transport).unwrap();
        serving.join().unwrap().unwrap();
        report
    }
    fn receive(&self, ops: &[Value]) {
        let report = sync_apply::apply_ops(&self.cfg, ops).unwrap();
        assert_eq!(report["failed"], 0, "{report}");
        assert_eq!(report["unverified"], 0, "{report}");
    }
}

/// An operation of a third machine.
fn signed(seq: i64, class: &str, verb: &str, key: Option<&str>, payload: Value) -> Value {
    let mut op = json!({"op_id":uuid::Uuid::new_v4().to_string(),"machine_id":"third-machine","machine_seq":seq,"lamport":seq,"class":class,"op":verb,"project_key":key,"payload":payload,"mac":null,"created":"2026-12-01T00:00:00Z"});
    op["mac"] = json!(sync_apply::compute_mac(&op, KEY).unwrap());
    op
}

#[test]
fn a_session_start_gives_both_checkouts_one_identity() {
    for engine in ["claude", "codex", "omp"] {
        let (here, there) = (Machine::new("work/fixture"), Machine::new("src/fixture"));
        here.session(engine);
        there.session(engine);
        here.remember("Builds need two jobs");
        let ops = here.sent();
        assert_eq!(ops[0]["project_key"], REMOTE);
        there.receive(&ops);
        assert_eq!(there.project_memory(), ["Builds need two jobs"], "{engine}");
    }
}

#[test]
fn an_antigravity_session_records_its_project_too() {
    let here = Machine::new("work/fixture");
    let input = json!({"conversationId":uuid::Uuid::new_v4().to_string(),
        "workspacePaths":[here.checkout]});
    here.lore(&["hook", "--engine", "antigravity", "--event", "session-start"], &input.to_string());
    let conn = store::connect(&here.cfg).unwrap();
    assert_eq!(store::project_key_for_slug(&conn, &here.slug()).unwrap(), REMOTE);
}

#[test]
fn a_remote_added_later_replaces_the_path_as_the_identity() {
    let (here, there) = (Machine::new("work/fixture"), Machine::new("src/fixture"));
    here.remote(None);
    here.session("claude");
    here.remote(Some("https://github.com/owned/fixture"));
    here.session("claude");
    here.remember("Sent under the remote");
    assert_eq!(here.sent()[0]["project_key"], REMOTE);
    // A machine without this version, or without the remote, names the project
    // by its path. That is still this checkout.
    there.remote(None);
    there.remember("Sent under a path");
    let mut op = there.sent()[0].clone();
    op["project_key"] = json!(here.slug());
    op["mac"] = json!(sync_apply::compute_mac(&op, KEY).unwrap());
    here.receive(&[op]);
    assert_eq!(here.project_memory(), ["Sent under a path", "Sent under the remote"]);
}

#[test]
fn data_that_came_before_the_checkout_is_named_and_can_be_moved_into_it() {
    let (here, there) = (Machine::new("work/fixture"), Machine::new("src/fixture"));
    // Before its first session `here` sent the path, later the remote.
    here.remember("Sent under the path");
    here.session("claude");
    here.remember("Sent under the remote");
    let keys: Vec<_> = here.sent().iter().map(|op| op["project_key"].clone()).collect();
    assert_eq!(keys, [json!(here.slug()), json!(REMOTE)]);
    there.receive(&here.sent());
    there.session("claude");
    assert!(there.project_memory().is_empty());
    let doctor: Value = serde_json::from_str(&there.lore(&["doctor"], "")).unwrap();
    let waiting = doctor["synced_without_checkout"].as_array().unwrap().clone();
    assert_eq!(waiting.len(), 2, "{doctor}");
    // Both names belong to one checkout: neither move may refuse the other.
    for row in &waiting {
        assert_eq!(row["memory"], 1);
        let checkout = there.checkout.to_str().unwrap();
        there.lore(&["project", "move", row["slug"].as_str().unwrap(), checkout], "");
    }
    assert_eq!(there.project_memory(), ["Sent under the path", "Sent under the remote"]);
    let doctor: Value = serde_json::from_str(&there.lore(&["doctor"], "")).unwrap();
    assert_eq!(doctor["synced_without_checkout"], json!([]));
    // What arrives later under either name finds the checkout at once.
    here.remember("Sent afterwards");
    let mut by_path = here.sent().pop().unwrap();
    by_path["op_id"] = json!("later-by-path");
    by_path["machine_seq"] = json!(40);
    by_path["project_key"] = json!(here.slug());
    by_path["payload"]["text"] = json!("Sent afterwards by path");
    by_path["mac"] = json!(sync_apply::compute_mac(&by_path, KEY).unwrap());
    let mut ops = here.sent();
    ops.push(by_path);
    there.receive(&ops);
    assert_eq!(there.project_memory().len(), 4, "{:?}", there.project_memory());
    // And what `there` writes goes out under the remote.
    there.remember("Answer from the other side");
    let own = there.sent();
    assert_eq!(own.last().unwrap()["project_key"], REMOTE);
}

#[test]
fn what_a_full_file_map_leaves_behind_stays_listed_and_can_be_moved_later() {
    let (here, mut there) = (Machine::new("work/fixture"), Machine::new("src/fixture"));
    here.session("claude");
    // No memory: its folder would name the project after the move as well.
    here.lore(&["filemap", "add", "src/lib.rs", "Entry point"], "");
    there.receive(&here.sent());
    let waiting = there.waiting();
    assert_eq!(waiting.len(), 1, "{waiting:?}");
    let slug = waiting[0]["slug"].as_str().unwrap().to_owned();
    let request = json!({"cwd":there.checkout,"old":slug,"new":there.checkout});
    let person = Authority::Interactive { agent: "fixture".into(), engine: "claude".into() };
    let room = there.cfg.filemap_cap;
    there.cfg.filemap_cap = 4;
    let partial = standalone_ops::relocate(&there.cfg, &request, &[], &person).unwrap();
    assert_eq!((&partial["filemap"], &partial["partial"]), (&json!(0), &json!(true)), "{partial}");
    assert_eq!(partial["left"][0]["error"], "over_cap");
    // Only the file map still names the project here, and sync no longer does.
    let waiting = there.waiting();
    assert_eq!(waiting.len(), 1, "{waiting:?}");
    assert_eq!(
        waiting[0],
        json!({"slug":slug,"project_key":null,"memory":0,"filemap":1,"beliefs":0})
    );
    there.cfg.filemap_cap = room;
    let moved = standalone_ops::relocate(&there.cfg, &request, &[], &person).unwrap();
    assert_eq!((&moved["filemap"], &moved["partial"]), (&json!(1), &json!(false)), "{moved}");
    assert_eq!(there.map(), ["src/lib.rs — Entry point"]);
    assert!(there.waiting().is_empty());
    // The checkout still goes by its remote.
    there.remember("Answer from the other side");
    assert_eq!(there.sent().last().unwrap()["project_key"], REMOTE);
}

#[test]
fn a_retraction_proposed_on_one_machine_never_ends_another_belief() {
    let (here, there) = (Machine::new("work/fixture"), Machine::new("src/fixture"));
    let gone = here.believe("The build needs Python 2").to_string();
    // The same number names something else there.
    assert_eq!(there.believe("Answers in German").to_string(), gone);
    here.lore_as(
        "claude-code_2.1.228_harness",
        &["belief", "retract", &gone, "--reason", "outdated"],
        "",
    );
    let mut ops = here.sent();
    there.receive(&ops);
    let (pid, item) = there.proposals().pop().unwrap();
    assert_eq!(item["claim"], "The build needs Python 2");
    assert_ne!(item["id"].to_string(), gone);
    assert_eq!(there.decide(&pid, "approve")["status"], "approved");
    assert_eq!(there.status("The build needs Python 2"), "retracted");
    assert_eq!(there.status("Answers in German"), "active");

    // An older LORE sends only its own number. That names no belief here.
    let mut old = ops.pop().unwrap();
    assert_eq!(old["class"], "pending");
    old["op_id"] = json!("older-sender");
    old["machine_seq"] = json!(50);
    old["payload"]["uid"] = json!("older-proposal");
    let item = old["payload"]["item"].as_object_mut().unwrap();
    item.insert("uid".into(), json!("older-proposal"));
    item.remove("belief_uid");
    item.remove("claim");
    old["mac"] = json!(sync_apply::compute_mac(&old, KEY).unwrap());
    there.receive(&[old]);
    let (pid, item) = there.proposals().pop().unwrap();
    assert!(item["id"].is_null(), "{item}");
    let answer = there.decide(&pid, "approve");
    assert_eq!((&answer["applied"], &answer["error"]), (&json!(false), &json!("match_not_found")));
    assert_eq!(there.status("Answers in German"), "active");
    assert_eq!(there.decide(&pid, "reject")["status"], "rejected");
}

#[test]
fn an_older_retraction_proposal_already_received_is_not_applied_by_number() {
    let (here, there) = (Machine::new("work/fixture"), Machine::new("src/fixture"));
    let gone = here.believe("The build needs Python 2");
    there.believe("Answers in German");
    let model = Authority::Model {
        agent: "fixture".into(),
        engine: "claude".into(),
        session_id: String::new(),
    };
    let old = json!({"kind":"belief","action":"retract","id":gone,"reason":"outdated","subject":"user"});
    gate::stage(&here.cfg, &old, &model).unwrap();
    // As an earlier version filed it: the sender's item, unchanged.
    let op = here.sent().pop().unwrap();
    there.receive(&here.sent());
    let (pid, _) = there.proposals().pop().unwrap();
    let path = there.cfg.root.join(format!("pending/{pid}.json"));
    fs::write(&path, op["payload"]["item"].to_string()).unwrap();
    assert_eq!(there.decide(&pid, "approve")["error"], "match_not_found");
    assert_eq!(there.status("Answers in German"), "active");
    // On the machine that staged it the number is its own.
    let (pid, _) = here.proposals().pop().unwrap();
    assert_eq!(here.decide(&pid, "approve")["status"], "approved");
    assert_eq!(here.status("The build needs Python 2"), "retracted");
}

#[test]
fn a_beliefs_reset_forgets_which_belief_a_synced_one_was_folded_into() {
    let (here, there) = (Machine::new("work/fixture"), Machine::new("src/fixture"));
    let id = here.believe("The build needs Python 2");
    assert_eq!(there.believe("the build needs python 2"), id);
    there.receive(&here.sent());
    there.lore(&["reset", "--beliefs"], "");
    // The new belief gets the number the folded one had.
    assert_eq!(there.believe("Answers in German"), id);
    here.lore(&["belief", "retract", &id.to_string(), "--reason", "outdated"], "");
    there.receive(&here.sent());
    assert_eq!(there.status("Answers in German"), "active");
}

/// Both hold the same beliefs, decide apart, then exchange what they decided.
fn decide_apart(claims: &[&str], here_ends: &[(usize, usize)], there_ends: &[(usize, usize)]) {
    let (here, there) = (Machine::new("work/fixture"), Machine::new("src/fixture"));
    let ids: Vec<i64> = claims.iter().map(|claim| here.believe(claim)).collect();
    there.receive(&here.sent());
    let auth = Authority::Interactive { agent: "fixture".into(), engine: "claude".into() };
    for (machine, ends) in [(&here, here_ends), (&there, there_ends)] {
        for (loser, winner) in ends {
            let request = json!({"belief_id":ids[*loser],"by":ids[*winner],"reason":"same thing"});
            assert_eq!(beliefs::supersede(&machine.cfg, &request, &auth).unwrap()["changed"], true);
        }
    }
    let (from_here, from_there) = (here.sent(), there.sent());
    here.receive(&from_there);
    there.receive(&from_here);
    let state = |machine: &Machine| {
        let conn = store::connect(&machine.cfg).unwrap();
        let mut query = conn
            .prepare(
                "SELECT b.claim,b.status,w.claim,
                 (SELECT count(*) FROM belief_evidence e WHERE e.belief_id=b.id)
                 FROM beliefs b LEFT JOIN beliefs w ON w.id=b.superseded_by ORDER BY b.claim",
            )
            .unwrap();
        let rows = query
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, i64>(3)?,
                ))
            })
            .unwrap();
        rows.collect::<Result<Vec<_>, _>>().unwrap()
    };
    assert_eq!(state(&here), state(&there));
    let active: Vec<_> = state(&here).into_iter().filter(|row| row.1 == "active").collect();
    assert_eq!(active.len(), 1, "{:?}", state(&here));
    assert_eq!(active[0].3, claims.len() as i64, "the evidence follows: {:?}", state(&here));
}

#[test]
fn opposite_supersessions_leave_one_belief_active_on_both_machines() {
    // Which of two decisions came first depends on the random machine ids.
    for _ in 0..2 {
        decide_apart(&["Builds take two jobs", "Use two build jobs"], &[(0, 1)], &[(1, 0)]);
        decide_apart(&["One", "Two", "Three"], &[(0, 1), (1, 2)], &[(2, 0)]);
        decide_apart(&["One", "Two", "Three"], &[(2, 0)], &[(0, 1), (1, 2)]);
    }
}

#[test]
fn one_path_described_on_two_machines_keeps_both_purposes_everywhere() {
    let (here, there) = (Machine::new("work/fixture"), Machine::new("src/fixture"));
    here.session("claude");
    there.session("claude");
    here.lore(&["filemap", "add", "src/main.rs", "starts the server"], "");
    there.lore(&["filemap", "add", "src/main.rs", "reads the arguments"], "");
    let (from_here, from_there) = (here.sent(), there.sent());
    here.receive(&from_there);
    there.receive(&from_here);
    let both = ["src/main.rs — reads the arguments", "src/main.rs — starts the server"];
    let conflicts = |machine: &Machine| {
        store::connect(&machine.cfg)
            .unwrap()
            .query_row("SELECT count(*) FROM sync_conflicts WHERE kind='filemap'", [], |r| {
                r.get::<_, i64>(0)
            })
            .unwrap()
    };
    for machine in [&here, &there] {
        assert_eq!(machine.map(), both);
        assert_eq!(conflicts(machine), 1);
    }
    // The person keeps one: the other goes on both.
    here.lore(&["filemap", "remove", "--match", "reads the arguments"], "");
    there.receive(&here.sent());
    assert_eq!(here.map(), [both[1]]);
    assert_eq!(there.map(), [both[1]]);
    // A changed purpose is no conflict: it is sent as a replacement.
    here.lore(&["filemap", "add", "src/main.rs", "starts the server and the worker"], "");
    there.receive(&here.sent());
    assert_eq!(there.map(), ["src/main.rs — starts the server and the worker"]);
    assert_eq!(conflicts(&there), 1);
}

#[test]
fn proposals_made_by_sync_itself_can_be_reviewed_approved_and_rejected() {
    let mut there = Machine::new("src/fixture");
    there.session("claude");
    fs::create_dir_all(there.cfg.skills.join("edited-here")).unwrap();
    let own = "---\nname: edited-here\ndescription: \"mine (lore-learned)\"\n---\n\nMine\n";
    fs::write(there.cfg.skills.join("edited-here/SKILL.md"), own).unwrap();
    let theirs = own.replace("Mine", "Theirs");
    // Nothing fits, and the skill was not installed by sync.
    let caps = (there.cfg.user_cap, there.cfg.project_cap, there.cfg.filemap_cap);
    (there.cfg.user_cap, there.cfg.project_cap, there.cfg.filemap_cap) = (5, 5, 5);
    let fact = |text: &str| json!({"text":text,"via":"direct","writer":"terminal"});
    let ops = [
        signed(1, "memory", "add", None, fact("A fact about the person")),
        signed(2, "memory", "add", Some(REMOTE), fact("A fact about the project")),
        signed(3, "filemap", "add", Some(REMOTE), fact("src/main.rs — starts the server")),
        signed(4, "skill", "put", None, json!({"name":"edited-here","body":theirs})),
    ];
    there.receive(&ops);
    (there.cfg.user_cap, there.cfg.project_cap, there.cfg.filemap_cap) = caps;
    let staged = there.proposals();
    assert_eq!(staged.len(), 4);
    for (pid, item) in &staged {
        assert_eq!(there.decide(pid, "approve")["status"], "approved", "{item}");
    }
    assert_eq!(there.proposals(), []);
    let user = memory::read_entries(&there.cfg.root.join("USER.md")).unwrap();
    assert_eq!(user, ["A fact about the person"]);
    assert_eq!(there.project_memory(), ["A fact about the project"]);
    assert_eq!(there.map(), ["src/main.rs — starts the server"]);
    let skill = fs::read_to_string(there.cfg.skills.join("edited-here/SKILL.md")).unwrap();
    assert_eq!(skill, theirs);
    // Every machine gives such a proposal the same id, so the answer can end
    // it on the others too.
    let answered: Vec<_> = there
        .sent()
        .into_iter()
        .filter(|op| op["class"] == "pending" && op["op"] == "resolve")
        .map(|op| op["payload"]["uid"].clone())
        .collect();
    let mut expected: Vec<_> = staged.iter().map(|(_, item)| item["uid"].clone()).collect();
    expected.sort_by_key(|uid| answered.iter().position(|other| other == uid));
    assert_eq!(answered, expected);

    there.cfg.user_cap = 5;
    there.receive(&[signed(5, "memory", "add", None, fact("Another fact"))]);
    let (pid, _) = there.proposals().pop().unwrap();
    assert_eq!(there.decide(&pid, "reject")["status"], "rejected");
}

#[test]
fn a_project_proposal_can_be_answered_in_the_other_checkout() {
    let (here, there) = (Machine::new("work/fixture"), Machine::new("src/fixture"));
    here.session("claude");
    there.session("claude");
    let hook = "claude-code_2.1.228_harness";
    here.lore_as(hook, &["memory", "add", "--scope", "project", "Builds need two jobs"], "");
    here.lore_as(hook, &["filemap", "add", "src/main.rs", "starts the server"], "");
    here.lore_as(hook, &["belief", "add", "--subject", "project", "The server is slow"], "");
    there.receive(&here.sent());
    let staged = there.proposals();
    assert_eq!(staged.len(), 3);
    for (pid, item) in &staged {
        assert!(!item.to_string().contains(&here.slug()), "{item}");
        assert_eq!(there.decide(pid, "approve")["status"], "approved");
    }
    assert_eq!(there.project_memory(), ["Builds need two jobs"]);
    assert_eq!(there.map(), ["src/main.rs — starts the server"]);
    let subject: String = store::connect(&there.cfg)
        .unwrap()
        .query_row("SELECT subject FROM beliefs WHERE claim='The server is slow'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(subject, format!("project:{}", there.slug()));
    // The answers reach the machine that asked, with what they brought.
    here.receive(&there.sent());
    assert_eq!(here.proposals(), []);
    assert_eq!(here.project_memory(), ["Builds need two jobs"]);
}

#[test]
fn opt_in_classes_are_applied_only_where_they_are_switched_on() {
    let (mut here, mut there) = (Machine::new("work/fixture"), Machine::new("src/fixture"));
    here.session("claude");
    let record = |machine: &Machine, class: &str| {
        let request = json!({"op":"sync_record_v1","class":class,"action":"put","slug":machine.slug(),
            "payload":{"machine_id":"here","project_key":REMOTE,"record":{"open":3}}});
        machine.lore(&["request", "--json", &request.to_string()], "")
    };
    here.cfg.sync.classes.extend(["tabsets", "worktrees"].map(String::from));
    record(&here, "tabsets");
    record(&here, "worktrees");
    let mut ops = here.sent();
    let sent: Vec<_> = ops.iter().map(|op| op["class"].as_str().unwrap()).collect();
    assert_eq!(sent, ["tabset", "worktree"]);
    ops.push(signed(
        1,
        "transcript",
        "chunk",
        Some(REMOTE),
        json!({"session_id":"private-session","from_line":1,"to_line":1,"lines":["{}"]}),
    ));
    let records = |machine: &Machine| {
        store::connect(&machine.cfg)
            .unwrap()
            .query_row("SELECT count(*) FROM sync_remote_records", [], |r| r.get::<_, i64>(0))
            .unwrap()
    };
    let transcripts = there.cfg.root.join("transcripts");
    // Not switched on: declined like any other class, and not kept.
    assert_eq!(sync_apply::apply_ops(&there.cfg, &ops).unwrap()["skipped"], 3);
    assert_eq!(records(&there), 0);
    assert!(!transcripts.exists());
    let switched_on = ["tabsets", "worktrees", "transcripts"].map(String::from);
    there.cfg.sync.classes.extend(switched_on);
    assert_eq!(sync_apply::apply_ops(&there.cfg, &ops).unwrap()["applied"], 3);
    assert_eq!(records(&there), 2);
    assert!(transcripts.exists());
    // A class this build does not know is still recorded for a later one.
    let unknown = signed(2, "future", "put", None, json!({}));
    assert_eq!(sync_apply::apply_ops(&there.cfg, &[unknown]).unwrap()["unknown"], 1);
}

#[test]
fn a_skill_put_back_after_its_removal_is_installed_again() {
    let there = Machine::new("src/fixture");
    let put = |seq: i64, body: &str| signed(seq, "skill", "put", None, json!({"name":"owned-skill","body":body}));
    let remove = |seq: i64| signed(seq, "skill", "remove", None, json!({"name":"owned-skill"}));
    let installed = || fs::read_to_string(there.cfg.skills.join("owned-skill/SKILL.md")).ok();
    there.receive(&[put(1, "first")]);
    there.receive(&[remove(2)]);
    assert_eq!(installed(), None);
    there.receive(&[put(3, "first")]);
    assert_eq!(installed().as_deref(), Some("first"));
    // A body from before a removal does not compete with a later one.
    there.receive(&[remove(4), put(5, "second")]);
    assert_eq!(installed().as_deref(), Some("second"));
    assert_eq!(there.proposals(), []);
    // The same body again changes nothing.
    there.receive(&[put(6, "second")]);
    assert_eq!((installed().as_deref(), there.proposals().len()), (Some("second"), 0));
}

/// Text an earlier release kept as it was and this one scrubs.
#[test]
fn text_from_before_a_scrub_rule_arrives_scrubbed_and_stays_removable() {
    let here = Machine::new("app");
    here.session("claude");
    let raw = "Test database: docker run --name mysql -p3306:3306 mysql:8";
    let clean = "Test database: docker run --name mysql -p[REDACTED:value] mysql:8";
    let (row, clean_row) = (format!("run.sh — {raw}"), format!("run.sh — {clean}"));
    let key = |kind: &str, text: &str| json!(gate::entry_key(kind, if kind == "memory" { "project:theirs" } else { "theirs" }, text));
    let said = |text: &str| json!({"text":text,"via":"direct","writer":"interactive","source_engine":"claude"});
    here.receive(&[
        signed(1, "belief", "insert", None, json!({"uid":"b1","subject":"user","claim":raw,"confidence":0.8})),
        signed(2, "memory", "add", Some(REMOTE), said(raw)),
        signed(3, "filemap", "add", Some(REMOTE), said(&row)),
    ]);
    assert_eq!(here.status(clean), "active");
    assert_eq!((here.project_memory(), here.map()), (vec![clean.to_owned()], vec![clean_row]));
    // The author names an entry by the text it has there.
    let mut changed = said("Test database: compose.yaml");
    changed["old_key"] = key("memory", raw);
    here.receive(&[
        signed(4, "memory", "replace", Some(REMOTE), changed),
        signed(5, "filemap", "remove", Some(REMOTE), json!({"key":key("filemap", &row)})),
    ]);
    assert_eq!(here.project_memory(), ["Test database: compose.yaml"]);
    assert!(here.map().is_empty());
}
/// Another process holds the database for longer than this one waits.
#[test]
fn a_memory_change_made_while_the_store_is_busy_still_reaches_the_other_machine() {
    let (mut here, there) = (Machine::new("app"), Machine::new("app"));
    here.session("claude");
    there.session("claude");
    here.remember("The staging key is on the wiki");
    there.receive(&here.sent());
    here.cfg.timeout = std::time::Duration::from_millis(50);
    let change = |action: &str, needle: &str, text: &str| {
        let auth = Authority::Interactive { agent: "fixture".into(), engine: "claude".into() };
        let request = json!({"cwd":here.checkout,"scope":"project","action":action,"match":needle,"text":text});
        memory::direct_action(&here.cfg, &request, &auth).unwrap()["status"].clone()
    };
    let busy = store::connect(&here.cfg).unwrap();
    busy.execute_batch("BEGIN IMMEDIATE").unwrap();
    assert_eq!(change("remove", "staging key", ""), "applied");
    assert_eq!(change("add", "", "The staging key is in the vault"), "applied");
    busy.execute_batch("ROLLBACK").unwrap();
    // A later change comes after them in the log, whoever writes them there.
    assert_eq!(change("replace", "in the vault", "The staging key is gone"), "applied");
    let sent = here.sent();
    let verbs: Vec<_> = sent.iter().map(|op| op["op"].as_str().unwrap()).collect();
    assert_eq!(verbs, ["add", "remove", "add", "replace"]);
    there.receive(&sent);
    assert_eq!(there.project_memory(), ["The staging key is gone"]);

    busy.execute_batch("BEGIN IMMEDIATE").unwrap();
    assert_eq!(change("add", "", "Builds need two jobs"), "applied");
    busy.execute_batch("ROLLBACK").unwrap();
    // Nothing else changes here: whoever reads the log finds it.
    let sent = here.sent();
    assert_eq!((sent.len(), here.sent().len()), (5, 5));
    there.receive(&sent);
    assert_eq!(there.project_memory(), here.project_memory());
}
/// `sync status` counts what was refused for good.
#[test]
fn a_refused_operation_is_counted_in_the_sync_status() {
    let here = Machine::new("app");
    here.session("claude");
    let bad = signed(1, "belief", "insert", None, json!({"uid":"b1","subject":"user","claim":"A claim","confidence":"high"}));
    assert_eq!(sync_apply::apply_ops(&here.cfg, &[bad]).unwrap()["refused"], 1);
    let status: Value = serde_json::from_str(&here.lore(&["sync", "status"], "")).unwrap();
    assert_eq!(status["refused"], 1, "{status}");
}
#[test]
fn what_arrived_before_the_key_is_applied_once_the_key_is_there() {
    let (here, mut there) = (Machine::new("app"), Machine::new("app"));
    here.session("claude");
    there.session("claude");
    here.remember("Deploys on Thursday");
    here.remember("Not wanted there");
    here.believe("The gateway needs a token");
    // An earlier claim to the id of the last one, with other content.
    let mut other = here.sent()[2].clone();
    other["payload"]["claim"] = json!("The gateway is open");
    other["mac"] = Value::Null;
    there.cfg.sync.key = None;
    assert_eq!(sync_apply::apply_ops(&there.cfg, &[other]).unwrap()["unverified"], 1);
    let report = there.pull(&here);
    assert_eq!((&report["unverified"], &report["applied"]), (&json!(2), &json!(0)), "{report}");
    // A person has answered one of them in the meantime.
    let of = |text: &str| {
        let mut rows = there.proposals().into_iter();
        rows.find(|(_, item)| item["op"]["payload"]["text"] == text).unwrap().0
    };
    assert_eq!(there.decide(&of("Not wanted there"), "reject")["status"], "rejected");
    assert_eq!(there.proposals().len(), 2);

    there.cfg.sync.key = Some(KEY.into());
    // The source sends nothing: its cursor is past all of it.
    let report = there.pull(&here);
    assert_eq!((&report["fetched"], &report["applied"]), (&json!(0), &json!(1)), "{report}");
    assert_eq!(there.project_memory(), ["Deploys on Thursday"]);
    // The genuine belief comes when it is delivered again.
    let report = sync_apply::apply_ops(&there.cfg, &here.sent()).unwrap();
    assert_eq!((&report["applied"], &report["duplicate"]), (&json!(1), &json!(2)), "{report}");
    assert_eq!(there.status("The gateway needs a token"), "active");
    assert!(there.proposals().is_empty());
    // All of it counts as verified now, also for a machine that asks this one.
    let third = Machine::new("app");
    third.session("claude");
    let taken = |op: &Value| op["class"] != "pending" && op["payload"]["text"] != "Not wanted there";
    third.receive(&there.sent().into_iter().filter(taken).collect::<Vec<_>>());
    assert_eq!(third.project_memory(), ["Deploys on Thursday"]);
}
#[test]
fn what_its_author_signed_later_is_applied_on_the_next_delivery() {
    let (mut here, there) = (Machine::new("app"), Machine::new("app"));
    here.session("claude");
    there.session("claude");
    here.cfg.sync.key = None;
    for text in ["Early fact", "Early fact approved by hand"] {
        let auth = Authority::Interactive { agent: "fixture".into(), engine: "claude".into() };
        let request = json!({"cwd":here.checkout,"scope":"project","action":"add","text":text});
        memory::direct_action(&here.cfg, &request, &auth).unwrap();
    }
    assert_eq!(there.pull(&here)["unverified"], 2);
    let (pid, _) = there.proposals().pop().unwrap();
    assert_eq!(there.decide(&pid, "approve")["status"], "approved");
    here.cfg.sync.key = Some(KEY.into());
    lore_core::sync_admin::resign(&here.cfg, true, false).unwrap();
    let bundle = here.dir.path().join("bundle.json");
    lore_core::sync_network::export_bundle(&here.cfg, &bundle).unwrap();
    let report = lore_core::sync_network::import_bundle(&there.cfg, &bundle).unwrap();
    assert_eq!((&report["applied"], &report["duplicate"], &report["failed"]), (&json!(1), &json!(1), &json!(0)), "{report}");
    assert_eq!(there.project_memory().len(), 2);
    assert!(there.proposals().is_empty());
    // The signatures came along, so this machine can hand both on, and its answer.
    let bundle = there.dir.path().join("bundle.json");
    assert_eq!(lore_core::sync_network::export_bundle(&there.cfg, &bundle).unwrap()["count"], 3);
}
#[test]
fn an_operation_whose_number_is_taken_is_reported_and_not_called_a_duplicate() {
    let there = Machine::new("src/fixture");
    let fact = |text: &str| json!({"text":text,"via":"direct","writer":"terminal"});
    let before = signed(1, "memory", "add", None, fact("Written before the backup was restored"));
    there.receive(&[before.clone()]);
    // The author's store went back in time and counts from one again.
    let after = signed(1, "memory", "add", None, fact("Written after it"));
    let report = sync_apply::apply_ops(&there.cfg, &[before, after]).unwrap();
    assert_eq!((&report["conflicting"], &report["duplicate"]), (&json!(1), &json!(1)));
    let user = memory::read_entries(&there.cfg.root.join("USER.md")).unwrap();
    assert_eq!(user, ["Written before the backup was restored"]);
}

#[test]
fn a_moved_memory_entry_moves_on_the_other_machine_and_a_moved_project_does_not() {
    let (here, there) = (Machine::new("work/fixture"), Machine::new("src/fixture"));
    here.session("claude");
    there.session("claude");
    // A second project here. There it has no checkout yet.
    let other = here.dir.path().join("work/other");
    fs::create_dir_all(other.join(".git")).unwrap();
    fs::write(other.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
    fs::write(other.join(".git/config"), "[remote \"origin\"]\nurl = https://github.com/owned/other\n").unwrap();
    store::record_project(&store::connect(&here.cfg).unwrap(), &other).unwrap();
    here.remember("Filed under the wrong project");
    here.remember("Filed where it belongs");
    here.lore(&["memory", "add", "--scope", "user", "A fact about the project"], "");
    there.receive(&here.sent());
    assert_eq!(there.project_memory().len(), 2);

    let other = other.to_str().unwrap();
    here.lore(&["memory", "move", "--scope", "project", "--match", "wrong", "--to", other], "");
    let checkout = here.checkout.to_str().unwrap();
    here.lore(&["memory", "move", "--scope", "user", "--match", "A fact", "--to", checkout], "");
    there.receive(&here.sent());
    let read = |path: PathBuf| memory::read_entries(&path).unwrap();
    assert_eq!(there.project_memory(), ["A fact about the project", "Filed where it belongs"]);
    assert_eq!(read(there.cfg.root.join("USER.md")), Vec::<String>::new());
    let filed = there.cfg.root.join("projects/sync-github-com-owned-other/MEMORY.md");
    assert_eq!(read(filed), ["Filed under the wrong project"]);

    // Filing a whole project under another name is this machine's own affair.
    here.lore(&["filemap", "add", "src/main.rs", "starts the server"], "");
    let before = here.sent().len();
    here.lore(&["project", "move", &here.slug(), other], "");
    assert_eq!(here.sent().len(), before);
}
