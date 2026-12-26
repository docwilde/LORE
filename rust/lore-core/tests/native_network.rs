use lore_core::{
    config::Config,
    store,
    sync_network::{self as net, PeerServer, Transport},
    Error,
};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    sync::Mutex,
    thread,
};
const KEY: &str = "lore-sync-protocol-test-key-DO-NOT-USE-IN-PRODUCTION";
static PEER_ENV_LOCK: Mutex<()> = Mutex::new(());
fn config() -> (tempfile::TempDir, Config) {
    let t = tempfile::tempdir().unwrap();
    let mut c = Config::for_root(t.path().join("root"));
    c.sync.enabled = true;
    c.sync.key = Some(KEY.into());
    c.sync.classes = ["memory", "filemap", "beliefs", "pending", "skills"]
        .map(String::from)
        .into_iter()
        .collect();
    (t, c)
}
fn op(text: &str, lamport: i64) -> Value {
    let mut v = json!({"op_id":uuid::Uuid::new_v4().to_string(),"machine_id":"aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa","machine_seq":lamport,"lamport":lamport,"class":"memory","op":"add","project_key":null,"payload":{"text":text,"writer":"approved","via":"test"},"created":"2026-09-28T00:00:00Z","mac":null});
    v["mac"] = json!(store::canonical_mac(
        &json!([
            v["op_id"],
            v["machine_id"],
            v["machine_seq"],
            v["lamport"],
            v["class"],
            v["op"],
            v["project_key"],
            v["payload"]
        ]),
        KEY
    )
    .unwrap());
    v
}
fn fixture(replies: Vec<(u16, Value)>) -> (String, thread::JoinHandle<Vec<String>>) {
    fixture_bytes(
        replies
            .into_iter()
            .map(|(status, value)| (status, serde_json::to_vec(&value).unwrap()))
            .collect(),
    )
}
fn fixture_bytes(replies: Vec<(u16, Vec<u8>)>) -> (String, thread::JoinHandle<Vec<String>>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    let h = thread::spawn(move || {
        let mut requests = Vec::new();
        for (status, response_body) in replies {
            let (mut s, _) = l.accept().unwrap();
            s.set_read_timeout(Some(std::time::Duration::from_secs(5)))
                .unwrap();
            let mut r = BufReader::new(s.try_clone().unwrap());
            let mut lines = String::new();
            let mut length = 0;
            loop {
                let mut line = String::new();
                r.read_line(&mut line).unwrap();
                if line == "\r\n" {
                    break;
                }
                if line.to_lowercase().starts_with("content-length:") {
                    length = line.split_once(':').unwrap().1.trim().parse().unwrap()
                }
                lines.push_str(&line)
            }
            let mut body = vec![0; length];
            r.read_exact(&mut body).unwrap();
            lines.push_str(&String::from_utf8(body).unwrap());
            requests.push(lines);
            write!(
                s,
                "HTTP/1.1 {status} reply\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                response_body.len()
            )
            .unwrap();
            s.write_all(&response_body).unwrap();
        }
        requests
    });
    (url, h)
}
#[test]
fn peer_auth_requires_secret_and_refuses_public_identity() {
    let (_t, cfg) = config();
    let server = PeerServer {
        machine_id: "own".into(),
        cfg,
        loopback: true,
        auth: "tailscale".into(),
        allow: ["owner@example.test".into()].into_iter().collect(),
        secret: Some("fixture-secret".into()),
    };
    let mut h = BTreeMap::from([("tailscale-user-login".into(), "owner@example.test".into())]);
    assert_eq!(server.handle("GET", "/v1/ops", &h).unwrap().0, 401);
    h.insert("authorization".into(), "Bearer fixture-secret".into());
    assert_eq!(server.handle("GET", "/v1/ops", &h).unwrap().0, 200);
    assert_eq!(server.handle("POST", "/v1/ops", &h).unwrap().0, 405);
    let public = PeerServer {
        loopback: false,
        ..server
    };
    assert_eq!(public.handle("GET", "/v1/ops", &h).unwrap().0, 401);
    assert_eq!(
        public
            .handle("GET", "/v1/health", &BTreeMap::new())
            .unwrap()
            .0,
        200
    );
}
#[test]
fn signed_bundle_roundtrip_preserves_gate_and_refuses_overwrite() {
    let (t, cfg) = config();
    let conn = store::connect(&cfg).unwrap();
    let op = op("Portable native fact", 1);
    let report = lore_core::sync_apply::apply_ops(&cfg, &[op]).unwrap();
    assert_eq!(report["applied"], 1);
    let path = t.path().join("bundle.json");
    assert_eq!(net::export_bundle(&cfg, &path).unwrap()["count"], 1);
    assert!(net::export_bundle(&cfg, &path).is_err());
    let (_t2, dest) = config();
    let imported = net::import_bundle(&dest, &path).unwrap();
    assert_eq!(imported["applied"], 1);
    assert_eq!(net::import_bundle(&dest, &path).unwrap()["duplicate"], 1);
    let mut bundle: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    bundle["ops"][0]["mac"] = Value::Null;
    bundle["sha256"] = json!(lore_core::digest(
        &store::canonical_bytes(&bundle["ops"]).unwrap()
    ));
    std::fs::write(&path, serde_json::to_vec(&bundle).unwrap()).unwrap();
    let (_t3, unverified) = config();
    assert_eq!(
        net::import_bundle(&unverified, &path).unwrap()["unverified"],
        1
    );
    assert!(!unverified.root.join("USER.md").exists());
    drop(conn);
}
#[test]
fn pull_drains_before_canonical_application_and_banks_cursor() {
    let (_t, cfg) = config();
    let mut a = op("Older fact", 1);
    let mut b = op("Later fact", 2);
    a["hub_seq"] = json!(2);
    b["hub_seq"] = json!(1);
    let (url, h) = fixture(vec![
        (200, json!({"ops":[b],"next":1})),
        (200, json!({"ops":[a],"next":null})),
    ]);
    let transport = Transport::new(&url, None, "peer:test".into()).unwrap();
    let report = net::pull(&cfg, &transport).unwrap();
    assert_eq!(report["applied"], 2);
    assert_eq!(report["drained_to"], 2);
    let conn = store::read_only(&cfg).unwrap();
    let text: String = conn
        .query_row(
            "SELECT pulled_cursor FROM sync_peers WHERE peer=?",
            [transport.cursor_key()],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(text, "2");
    let requests = h.join().unwrap();
    assert!(requests[1].contains("since=1"));
    let rows = lore_core::memory::read_entries(&cfg.root.join("USER.md")).unwrap();
    assert_eq!(rows, ["Later fact", "Older fact"]);
    let stored: Vec<String> = conn
        .prepare("SELECT json_extract(payload, '$.text') FROM sync_ops ORDER BY seq")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<std::result::Result<_, _>>()
        .unwrap();
    assert_eq!(stored, ["Older fact", "Later fact"]);
}
#[test]
fn terminal_excluded_page_banks_scanned_cursor_and_legacy_page_still_works() {
    let (_t, cfg) = config();
    let (url, handle) = fixture(vec![(200, json!({"ops":[],"next":null,"scanned_to":4}))]);
    let transport = Transport::new(&url, None, "peer:excluded".into()).unwrap();
    let report = net::pull(&cfg, &transport).unwrap();
    assert_eq!(report["fetched"], 0);
    assert_eq!(report["drained_to"], 4);
    assert_eq!(cursor(&cfg, &transport), "4");
    handle.join().unwrap();

    let mut old = op("legacy visible", 1);
    old["hub_seq"] = json!(5);
    let (url, handle) = fixture(vec![(200, json!({"ops":[old],"next":null}))]);
    let transport = Transport::new(&url, None, "peer:legacy".into()).unwrap();
    let report = net::pull(&cfg, &transport).unwrap();
    assert_eq!(report["drained_to"], 5);
    handle.join().unwrap();
}
#[test]
fn pull_reports_cross_chunk_dependencies_after_final_retry() {
    let (_t, cfg) = config();
    let sign = |mut value: Value, seq: i64| {
        value["machine_seq"] = json!(seq);
        value["lamport"] = json!(seq);
        value["hub_seq"] = json!(seq);
        value["mac"] = json!(store::canonical_mac(
            &json!([value["op_id"],value["machine_id"],value["machine_seq"],
                    value["lamport"],value["class"],value["op"],
                    value["project_key"],value["payload"]]),
            KEY,
        ).unwrap());
        value
    };
    let mut edge = op("edge", 1);
    edge["class"] = json!("belief");
    edge["op"] = json!("edge");
    edge["payload"] = json!({"src_uid":"late-a","dst_uid":"late-b",
                              "rel":"explains","source":"derived"});
    let mut ops = vec![sign(edge, 1)];
    for seq in 2..=512 {
        let mut filler = op("filler", seq);
        filler["class"] = json!("future");
        ops.push(sign(filler, seq));
    }
    for (seq, uid) in [(513, "late-a"), (514, "late-b")] {
        let mut insert = op("insert", seq);
        insert["class"] = json!("belief");
        insert["op"] = json!("insert");
        insert["payload"] = json!({"uid":uid,"subject":"user",
                                    "claim":format!("belief {uid}"),"confidence":0.8});
        ops.push(sign(insert, seq));
    }
    let (url, server) = fixture(vec![
        (200, json!({"ops":ops[..500],"next":500})),
        (200, json!({"ops":ops[500..],"next":null})),
    ]);
    let report = net::pull(&cfg, &Transport::new(&url, None, "peer:test".into()).unwrap()).unwrap();
    assert_eq!(report["fetched"], 514);
    assert_eq!(report["applied"], 3);
    assert_eq!(report["deferred"], 0);
    assert_eq!(report["unknown"], 511);
    let conn = store::read_only(&cfg).unwrap();
    assert_eq!(conn.query_row("SELECT count(*) FROM sync_ops WHERE applied=0", [],
                              |row| row.get::<_, i64>(0)).unwrap(), 0);
    server.join().unwrap();
}
#[test]
fn partial_push_conflict_banks_only_settled_prefix() {
    let (_t, cfg) = config();
    let mut conn = store::connect(&cfg).unwrap();
    let tx = conn.transaction().unwrap();
    for text in ["one", "two"] {
        store::append_op(&cfg, &tx, "memory", "add", None, &json!({"text":text})).unwrap()
    }
    tx.commit().unwrap();
    let (url, h) = fixture(vec![
        (200, json!({"ok":true})),
        (
            409,
            json!({"error":"machine_seq_gap","accepted":1,"duplicate":0,"expected":3,"got":4}),
        ),
    ]);
    let transport = Transport::new(&url, Some("fixture-token".into()), "hub".into()).unwrap();
    let report = net::push(&cfg, &transport, None).unwrap();
    assert_eq!(report["accepted"], 1);
    assert_eq!(report["pushed_seq"], 1);
    assert_eq!(report["error"], "machine_seq_gap");
    assert_eq!(
        conn.query_row(
            "SELECT pushed_seq FROM sync_peers WHERE peer=?",
            [transport.cursor_key()],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        1
    );
    let requests = h.join().unwrap();
    assert!(!requests[0].to_lowercase().contains("authorization:"));
    assert!(requests[1]
        .to_lowercase()
        .contains("authorization: bearer fixture-token"));
}
#[test]
fn push_never_sends_an_unverified_op_under_this_machines_id() {
    let (_t, cfg) = config();
    let mut conn = store::connect(&cfg).unwrap();
    let mut claimed = op("claimed by somebody else", 2);
    claimed["machine_id"] = json!(store::machine_id(&conn).unwrap());
    claimed["mac"] = Value::Null;
    let report = lore_core::sync_apply::apply_ops(&cfg, &[claimed]).unwrap();
    assert_eq!(report["unverified"], 1);
    let tx = conn.transaction().unwrap();
    store::append_op(&cfg, &tx, "memory", "add", None, &json!({"text":"own"})).unwrap();
    tx.commit().unwrap();
    let (url, h) = fixture(vec![
        (200, json!({"ok":true})),
        (200, json!({"accepted":1,"duplicate":0,"hub_seq_max":1})),
    ]);
    let transport = Transport::new(&url, None, "hub".into()).unwrap();
    assert_eq!(net::push(&cfg, &transport, None).unwrap()["accepted"], 1);
    let requests = h.join().unwrap();
    assert!(requests[1].contains("\"own\"") && !requests[1].contains("claimed by somebody else"));
    // A peer still passes it on as it came: the reader decides.
    let page = net::ops_page(&cfg, 0, 500, None).unwrap();
    assert_eq!(page["ops"].as_array().unwrap().len(), 2);
}
#[test]
fn a_machine_id_in_use_elsewhere_is_explained_and_the_advice_works() {
    let (t, cfg) = config();
    let person = lore_core::gate::Authority::Interactive { agent: "fixture".into(), engine: "test".into() };
    let request = json!({"scope":"user","action":"add","text":"A fact since the rebuild","cwd":"/w"});
    lore_core::memory::direct_action(&cfg, &request, &person).unwrap();
    let belief = json!({"subject":"user","claim":"A belief since the rebuild","confidence":0.9});
    lore_core::beliefs::insert(&cfg, &belief, &person).unwrap();
    let used = store::machine_id(&store::connect(&cfg).unwrap()).unwrap();
    let (url, h) = fixture(vec![
        (200, json!({"ok":true})),
        (
            409,
            json!({"error":"machine_seq_conflict","accepted":0,"duplicate":0,"expected":8,"got":1}),
        ),
    ]);
    let transport = Transport::new(&url, None, "hub".into()).unwrap();
    let report = net::push(&cfg, &transport, None).unwrap();
    h.join().unwrap();
    assert_eq!(report["partial"], true);
    let message = report["message"].as_str().unwrap();
    assert!(message.contains("LORE_MACHINE_ID") && message.contains("docs/manual.md"));
    let heading = "A machine id that is already in use";
    assert!(message.contains(heading));
    assert!(include_str!("../../../docs/manual.md").contains(&format!("#### {heading}")));

    // The steps of that section, without the pull.
    let bundle = t.path().join("beliefs.json");
    net::export_bundle(&cfg, &bundle).unwrap();
    for name in ["state.db", "state.db-wal", "state.db-shm"] {
        let path = cfg.root.join(name);
        if path.exists() {
            std::fs::rename(&path, t.path().join(name)).unwrap();
        }
    }
    assert_eq!(lore_core::sync_admin::seed(&cfg, true).unwrap()["total_seeded"], 1);
    assert_eq!(net::import_bundle(&cfg, &bundle).unwrap()["failed"], 0);
    let conn = store::connect(&cfg).unwrap();
    let own = store::machine_id(&conn).unwrap();
    assert_ne!(own, used);
    let first: i64 = conn
        .query_row("SELECT machine_seq FROM sync_ops WHERE machine_id=?", [&own], |r| r.get(0))
        .unwrap();
    assert_eq!(first, 1);
    let claims: i64 = conn.query_row("SELECT count(*) FROM beliefs", [], |r| r.get(0)).unwrap();
    assert_eq!(claims, 1);
    let user = lore_core::memory::read_entries(&cfg.root.join("USER.md")).unwrap();
    assert_eq!(user, ["A fact since the rebuild"]);
}
#[test]
fn op_id_conflict_never_advances_push_cursor() {
    let (_t, cfg) = config();
    let mut conn = store::connect(&cfg).unwrap();
    let tx = conn.transaction().unwrap();
    store::append_op(&cfg, &tx, "memory", "add", None, &json!({"text":"one"})).unwrap();
    tx.commit().unwrap();
    let (url, h) = fixture(vec![
        (200, json!({"ok":true})),
        (
            409,
            json!({"error":"op_id_conflict","accepted":0,"duplicate":0}),
        ),
    ]);
    let transport = Transport::new(&url, None, "hub".into()).unwrap();
    assert!(net::push(&cfg, &transport, None).is_err());
    assert_eq!(
        conn.query_row(
            "SELECT pushed_seq FROM sync_peers WHERE peer=?",
            [transport.cursor_key()],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        0
    );
    h.join().unwrap();
}
#[test]
fn failed_drain_never_applies_or_advances() {
    let (_t, cfg) = config();
    let mut a = op("Do not apply partial drain", 1);
    a["hub_seq"] = json!(1);
    let (url, h) = fixture(vec![
        (200, json!({"ops":[a],"next":1})),
        (200, json!({"ops":[],"next":1})),
    ]);
    let transport = Transport::new(&url, None, "peer:test".into()).unwrap();
    assert_eq!(net::pull(&cfg, &transport), Err(Error::InvalidRequest));
    let conn = store::read_only(&cfg).unwrap();
    assert_eq!(
        conn.query_row("SELECT count(*) FROM sync_ops", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        0
    );
    assert_eq!(
        conn.query_row(
            "SELECT pulled_cursor FROM sync_peers WHERE peer=?",
            [transport.cursor_key()],
            |r| r.get::<_, Option<String>>(0)
        )
        .unwrap(),
        None
    );
    h.join().unwrap();
}
#[test]
fn a_peer_page_ends_before_the_size_limit_and_the_next_one_goes_on() {
    let (_t, cfg) = config();
    let conn = store::connect(&cfg).unwrap();
    // 60 whole sessions of 600 KiB: valid one by one, too much for one answer.
    let payload = json!({"session_id":"large","rows":[{"ts":"t","role":"user","content":"x".repeat(600 * 1024)}]}).to_string();
    for seq in 1..=60 {
        conn.execute("INSERT INTO sync_ops(op_id,machine_id,machine_seq,lamport,class,op,payload,created,applied) VALUES(?1,'author',?2,?2,'session','msgs',?3,'2026-09-28T00:00:00Z',1)", rusqlite::params![format!("op-{seq}"), seq, payload]).unwrap();
    }
    let mut since = 0;
    let mut seen = Vec::new();
    loop {
        let page = net::ops_page(&cfg, since, 500, None).unwrap();
        assert!(serde_json::to_vec(&page).unwrap().len() <= 32 * 1024 * 1024);
        let ops = page["ops"].as_array().unwrap();
        seen.extend(ops.iter().map(|op| op["hub_seq"].as_i64().unwrap()));
        assert_eq!(page["scanned_to"], *seen.last().unwrap());
        match page["next"].as_i64() {
            Some(next) => since = next,
            None => break,
        }
    }
    assert_eq!(seen, (1..=60).collect::<Vec<_>>());
}
#[test]
fn a_page_the_source_cannot_send_is_asked_for_in_smaller_parts() {
    let (_t, cfg) = config();
    let page = |text: &str, seq: i64, next: Value| {
        let mut op = op(text, seq);
        op["hub_seq"] = json!(seq);
        (200, json!({"ops":[op],"next":next}))
    };
    let refused = || (413, json!({"error":"output_too_large"}));
    let (url, h) = fixture(vec![
        refused(),
        refused(),
        page("first", 1, json!(1)),
        page("second", 2, Value::Null),
    ]);
    let transport = Transport::new(&url, None, "peer:test".into()).unwrap();
    let report = net::pull(&cfg, &transport).unwrap();
    assert_eq!(report["applied"], 2);
    let asked: Vec<_> = h
        .join()
        .unwrap()
        .iter()
        .map(|request| {
            let (_, rest) = request.split_once("limit=").unwrap();
            rest.split(['&', ' ']).next().unwrap().to_owned()
        })
        .collect();
    assert_eq!(asked, ["500", "250", "125", "250"]);
}
#[test]
fn native_peer_real_socket_serves_signed_wire() {
    let (_t, cfg) = config();
    lore_core::sync_apply::apply_ops(&cfg, &[op("socket fact", 1)]).unwrap();
    let server = PeerServer {
        machine_id: "own".into(),
        cfg,
        loopback: true,
        auth: "none".into(),
        allow: BTreeSet::new(),
        secret: Some("secret".into()),
    };
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let task = thread::spawn(move || server.connection(listener.accept().unwrap().0).unwrap());
    let transport = Transport::new(&url, Some("secret".into()), "peer:fixture".into()).unwrap();
    let response = transport.request("GET", "ops", &[], None).unwrap();
    assert_eq!(response["ops"].as_array().unwrap().len(), 1);
    assert!(lore_core::sync_apply::verify_mac(
        &response["ops"][0],
        Some(KEY)
    ));
    task.join().unwrap();
}
#[test]
fn failed_receipt_retains_cursor_and_retry_receives_missing_operation() {
    let (_t, mut cfg) = config();
    cfg.timeout = std::time::Duration::from_millis(20);
    let mut row = op("Retryable owned transport fact", 1);
    row["hub_seq"] = json!(1);
    let lock_path = cfg.root.join(format!(
        ".sync-op-{}",
        lore_core::sync_apply::deterministic_uid(row["op_id"].as_str().unwrap())
    ));
    let lock = lore_core::files::Locks::acquire(&cfg.root, &[lock_path], cfg.timeout).unwrap();
    let (url, h) = fixture(vec![
        (200, json!({"ops":[row.clone()],"next":null})),
        (200, json!({"ops":[row],"next":null})),
    ]);
    let transport = Transport::new(&url, None, "peer:retry".into()).unwrap();
    let first = net::pull(&cfg, &transport).unwrap();
    assert_eq!(first["failed"], 1);
    assert_eq!(first["cursor_advanced"], false);
    let conn = store::read_only(&cfg).unwrap();
    let cursor: String = conn
        .query_row(
            "SELECT coalesce(pulled_cursor,'0') FROM sync_peers WHERE peer=?",
            [transport.cursor_key()],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(cursor, "0");
    assert_eq!(
        conn.query_row(
            "SELECT count(*) FROM sync_ops WHERE machine_id='aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa'",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        0
    );
    drop(lock);
    let second = net::pull(&cfg, &transport).unwrap();
    assert_eq!(second["applied"], 1);
    assert_eq!(second["cursor_advanced"], true);
    let requests = h.join().unwrap();
    assert!(requests.iter().all(|r| r.contains("since=0")));
    let cursor: String = conn
        .query_row(
            "SELECT coalesce(pulled_cursor,'0') FROM sync_peers WHERE peer=?",
            [transport.cursor_key()],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(cursor, "1");
}
#[test]
fn failed_signed_effect_retries_before_advancing_pull_cursor() {
    let (_t, cfg) = config();
    let mut row = op("retry fixture", 1);
    row["hub_seq"] = json!(1);
    std::fs::create_dir_all(&cfg.root).unwrap();
    let provenance = cfg.root.join("provenance.json");
    std::fs::write(&provenance, "{broken fixture").unwrap();
    let (url, handle) = fixture(vec![
        (200, json!({"ops":[row.clone()],"next":null})),
        (200, json!({"ops":[row],"next":null})),
    ]);
    let transport = Transport::new(&url, None, "peer:failed-effect".into()).unwrap();
    let first = net::pull(&cfg, &transport).unwrap();
    assert_eq!(first["failed"], 1);
    assert_eq!(first["cursor_advanced"], false);
    assert_eq!(cursor(&cfg, &transport), "0");
    std::fs::write(&provenance, "{}").unwrap();
    let second = net::pull(&cfg, &transport).unwrap();
    assert_eq!(second["applied"], 1);
    assert_eq!(second["duplicate"], 0);
    assert_eq!(second["failed"], 0);
    assert_eq!(second["cursor_advanced"], true);
    assert_eq!(cursor(&cfg, &transport), "1");
    assert_eq!(std::fs::read_to_string(cfg.root.join("USER.md")).unwrap(), "- retry fixture\n");
    assert!(handle.join().unwrap().iter().all(|r| r.contains("since=0")));
}
/// `row` in another class, signed again.
fn retold(mut row: Value, class: &str, verb: &str, payload: Value) -> Value {
    row["class"] = json!(class);
    row["op"] = json!(verb);
    row["payload"] = payload;
    row["mac"] = json!(lore_core::sync_apply::compute_mac(&row, KEY).unwrap());
    row
}
#[test]
fn an_operation_that_can_never_apply_does_not_hold_the_ones_after_it() {
    let (_t, cfg) = config();
    let no_number = json!({"uid":"b1","subject":"user","claim":"A claim","confidence":"high"});
    let mut rows = [
        retold(op("", 1), "belief", "insert", no_number),
        // Waits for its belief, and then turns out to be no better.
        retold(op("", 2), "belief", "outcome", json!({"belief_uid":"b2","event":"guessed"})),
        op("First fact", 3),
        retold(op("", 4), "belief", "insert", json!({"uid":"b2","subject":"user","claim":"Another","confidence":0.8})),
        op("Second fact", 5),
    ];
    for (i, row) in rows.iter_mut().enumerate() {
        row["hub_seq"] = json!(i + 1);
    }
    let [a, b, c, d, e] = rows;
    let (url, handle) = fixture(vec![
        (200, json!({"ops":[a, b, c],"next":null})),
        (200, json!({"ops":[d, e],"next":null})),
    ]);
    let transport = Transport::new(&url, None, "hub".into()).unwrap();
    let first = net::pull(&cfg, &transport).unwrap();
    assert_eq!((&first["applied"], &first["failed"], &first["refused"]), (&json!(1), &json!(1), &json!(1)));
    assert_eq!(first["cursor_advanced"], true);
    let second = net::exchange(&cfg, std::slice::from_ref(&transport), false).unwrap();
    // The run did its work: nothing is left that another run could do.
    assert_eq!(second["failed"], 0);
    assert_eq!((&second["hub"]["applied"], &second["hub"]["refused"]), (&json!(2), &json!(0)));
    assert_eq!(cursor(&cfg, &transport), "5");
    let requests = handle.join().unwrap();
    assert!(requests[0].contains("since=0") && requests[1].contains("since=3"));
    let count = |sql: &str| {
        let db = store::read_only(&cfg).unwrap();
        db.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap()
    };
    // Both stay on record, and `sync status` has the number.
    assert_eq!(count("SELECT count(*) FROM sync_ops WHERE applied=4"), 2);
    assert_eq!(count("SELECT count(*) FROM beliefs"), 1);
}
#[test]
fn session_start_schedules_only_native_pull_and_rate_limits_following_starts() {
    let (t, cfg) = config();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let server = thread::spawn(move || {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let mut socket = loop {
            match listener.accept() {
                Ok((s, _)) => break s,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    assert!(
                        std::time::Instant::now() < deadline,
                        "native hook pull did not connect"
                    );
                    thread::sleep(std::time::Duration::from_millis(10));
                }
                Err(e) => panic!("owned fixture accept: {e}"),
            }
        };
        socket
            .set_read_timeout(Some(std::time::Duration::from_secs(2)))
            .unwrap();
        let mut reader = BufReader::new(socket.try_clone().unwrap());
        let mut request = String::new();
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            if line == "\r\n" {
                break;
            }
            assert!(request.len() + line.len() < 16384);
            request.push_str(&line);
        }
        let payload = b"{\"ops\":[],\"next\":null}";
        write!(socket,"HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\nContent-Type: application/json\r\n\r\n",payload.len()).unwrap();
        socket.write_all(payload).unwrap();
        request
    });
    let hook = || {
        let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_lore-rs"))
            .args(["hook", "--engine", "claude", "--event", "session-start"])
            .env_clear()
            .env("HOME", t.path())
            .env("LORE_ROOT", &cfg.root)
            .env("LORE_PROJECTS_DIR", &cfg.projects)
            .env("LORE_CODEX_SESSIONS_DIR", &cfg.codex_sessions)
            .env("LORE_SYNC_PEER", &url)
            .env("LORE_CLAUDE_BIN", "/a/model/must/never/run/from/inject")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        write!(
            child.stdin.as_mut().unwrap(),
            "{}",
            json!({"cwd":t.path(),"session_id":"owned-pull-hook"})
        )
        .unwrap();
        drop(child.stdin.take());
        child.wait_with_output().unwrap()
    };
    let first = hook();
    assert!(
        first.status.success(),
        "{}",
        String::from_utf8_lossy(&first.stderr)
    );
    let request = server.join().unwrap();
    assert!(request.contains("GET /v1/ops?since=0"));
    let stamp = std::fs::read(cfg.root.join(".sync/pull")).unwrap();
    assert!(hook().status.success());
    assert_eq!(std::fs::read(cfg.root.join(".sync/pull")).unwrap(), stamp);
}

#[test]
fn oversized_push_splits_and_single_rejection_terminates() {
    let (_t, cfg) = config();
    let mut conn = store::connect(&cfg).unwrap();
    let tx = conn.transaction().unwrap();
    for text in ["first", "second", "third"] {
        store::append_op(&cfg, &tx, "memory", "add", None, &json!({"text":text})).unwrap();
    }
    tx.commit().unwrap();
    let (url, h) = fixture(vec![
        (200, json!({"limits":{"max_ops_per_push":3}})),
        (413, json!({"error":"payload_too_large"})),
        (200, json!({"accepted":1,"duplicate":0})),
        (200, json!({"accepted":1,"duplicate":0})),
        (200, json!({"accepted":1,"duplicate":0})),
    ]);
    let original_transport = Transport::new(&url, Some("secret".into()), "hub".into()).unwrap();
    let report = net::push(&cfg, &original_transport, None).unwrap();
    assert_eq!(report["accepted"], 3);
    assert_eq!(report["pushed_seq"], 3);
    let requests = h.join().unwrap();
    let batches: Vec<Value> = requests[1..]
        .iter()
        .map(|s| serde_json::from_str(s.rsplit("\r\n").next().unwrap()).unwrap())
        .collect();
    assert_eq!(batches[0]["ops"].as_array().unwrap().len(), 3);
    assert!(batches[1..]
        .iter()
        .all(|b| b["ops"].as_array().unwrap().len() == 1));
    let ids: Vec<&Value> = batches[0]["ops"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| &o["op_id"])
        .collect();
    assert_eq!(batches[1]["ops"][0]["op_id"], *ids[0]);
    assert_eq!(batches[2]["ops"][0]["op_id"], *ids[1]);
    assert_eq!(batches[3]["ops"][0]["op_id"], *ids[2]);
    let (url, h) = fixture(vec![
        (200, json!({})),
        (413, json!({"error":"payload_too_large"})),
    ]);
    let transport = Transport::new(&url, None, "hub".into()).unwrap();
    assert!(net::push(&cfg, &transport, Some(2)).is_err());
    assert_eq!(
        conn.query_row(
            "SELECT pushed_seq FROM sync_peers WHERE peer=?",
            [original_transport.cursor_key()],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        3
    );
    assert_eq!(h.join().unwrap().len(), 2);
}

#[test]
fn push_respects_small_advertised_body_limit() {
    let (_t, cfg) = config();
    let mut conn = store::connect(&cfg).unwrap();
    let tx = conn.transaction().unwrap();
    for text in ["one", "two"] {
        store::append_op(&cfg, &tx, "memory", "add", None, &json!({"text":text})).unwrap();
    }
    tx.commit().unwrap();
    let (url, h) = fixture(vec![
        (200, json!({"limits":{"max_body_bytes":500}})),
        (200, json!({"accepted":1,"duplicate":0})),
        (200, json!({"accepted":1,"duplicate":0})),
    ]);
    assert_eq!(
        net::push(
            &cfg,
            &Transport::new(&url, None, "hub".into()).unwrap(),
            None
        )
        .unwrap()["accepted"],
        2
    );
    let requests = h.join().unwrap();
    for request in &requests[1..] {
        let body = request.rsplit("\r\n").next().unwrap();
        assert!(body.len() <= 500);
        let body: Value = serde_json::from_str(body).unwrap();
        assert_eq!(body["ops"].as_array().unwrap().len(), 1);
        assert!(body["ops"][0].get("machine_id").is_none());
    }
}

#[test]
fn all_sources_continue_and_hub_push_runs_after_failed_pull() {
    let (_t, cfg) = config();
    let mut conn = store::connect(&cfg).unwrap();
    let tx = conn.transaction().unwrap();
    store::append_op(
        &cfg,
        &tx,
        "memory",
        "add",
        None,
        &json!({"text":"authored here"}),
    )
    .unwrap();
    tx.commit().unwrap();
    let (hub, h) = fixture(vec![
        (
            401,
            json!({"error":"unauthenticated","message":"fixture-secret"}),
        ),
        (200, json!({})),
        (200, json!({"accepted":1,"duplicate":0})),
    ]);
    let mut remote = op("Independent source survives", 1);
    remote["hub_seq"] = json!(1);
    let (peer, p) = fixture(vec![(200, json!({"ops":[remote],"next":null}))]);
    let targets = vec![
        Transport::new(&hub, Some("fixture-secret".into()), "hub".into()).unwrap(),
        Transport::new(&peer, None, "peer:good".into()).unwrap(),
    ];
    let report = net::exchange(&cfg, &targets, true).unwrap();
    assert_eq!(report["failed"], 1);
    assert_eq!(report["peer:good"]["applied"], 1);
    assert_eq!(report["push"]["accepted"], 1);
    assert!(!serde_json::to_string(&report)
        .unwrap()
        .contains("fixture-secret"));
    assert_eq!(
        conn.query_row(
            "SELECT pulled_cursor FROM sync_peers WHERE peer=?",
            [targets[1].cursor_key()],
            |r| r.get::<_, String>(0)
        )
        .unwrap(),
        "1"
    );
    assert_eq!(
        conn.query_row(
            "SELECT pulled_cursor FROM sync_peers WHERE peer=?",
            [targets[0].cursor_key()],
            |r| r.get::<_, Option<String>>(0)
        )
        .unwrap(),
        None
    );
    h.join().unwrap();
    p.join().unwrap();
}

#[test]
fn cursor_and_envelope_errors_never_apply_partial_drain() {
    for case in 0..3 {
        let (_t, cfg) = config();
        let mut first = op("Never apply framing errors", 1);
        first["hub_seq"] = json!(2);
        let mut second = op("Malformed later row", 2);
        second["hub_seq"] = json!(3);
        let reply = match case {
            0 => {
                second["hub_seq"] = json!(2);
                json!({"ops":[first,second],"next":null})
            }
            1 => json!({"ops":[first,second],"next":1}),
            _ => {
                second["machine_seq"] = json!(0);
                json!({"ops":[first,second],"next":null})
            }
        };
        let (url, h) = fixture(vec![(200, reply)]);
        assert_eq!(
            net::pull(
                &cfg,
                &Transport::new(&url, None, "peer:invalid".into()).unwrap()
            ),
            Err(Error::InvalidRequest)
        );
        let conn = store::read_only(&cfg).unwrap();
        assert_eq!(
            conn.query_row("SELECT count(*) FROM sync_ops", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            0
        );
        assert!(!cfg.root.join("USER.md").exists());
        h.join().unwrap();
    }
}

#[test]
fn large_bundle_uses_receiver_byte_budget_and_empty_report_is_complete() {
    let (t, cfg) = config();
    let path = t.path().join("large.json");
    let (_source_temp, source) = config();
    for n in 1..=18 {
        let mut row = op(&format!("large fixture {n}"), n);
        // Unknown payload members are signed and preserved by the wire contract.
        row["payload"]["padding"] = json!("x".repeat(500_000));
        row["mac"] = json!(store::canonical_mac(
            &json!([
                row["op_id"],
                row["machine_id"],
                row["machine_seq"],
                row["lamport"],
                row["class"],
                row["op"],
                row["project_key"],
                row["payload"]
            ]),
            KEY
        )
        .unwrap());
        assert_eq!(
            lore_core::sync_apply::apply_ops(&source, &[row]).unwrap()["applied"],
            1
        );
    }
    assert_eq!(net::export_bundle(&source, &path).unwrap()["count"], 18);
    assert!(std::fs::metadata(&path).unwrap().len() > 8 * 1024 * 1024);
    let report = net::import_bundle(&cfg, &path).unwrap();
    assert_eq!(report["applied"], 18);
    assert_eq!(report["failed"], 0);
    let empty = t.path().join("empty.json");
    let (_t2, src) = config();
    net::export_bundle(&src, &empty).unwrap();
    let report = net::import_bundle(&cfg, &empty).unwrap();
    assert_eq!(report["unverified"], 0);
    assert_eq!(report["quarantined"], 0);
    assert_eq!(report.as_object().unwrap().len(), 12);
}

#[test]
fn peer_identity_alone_never_authenticates_embedded_server() {
    let (_t, cfg) = config();
    let server = PeerServer {
        cfg,
        machine_id: "fixture".into(),
        loopback: true,
        auth: "tailscale".into(),
        allow: BTreeSet::new(),
        secret: None,
    };
    let headers = BTreeMap::from([("tailscale-user-login".into(), "owner@example.test".into())]);
    assert_eq!(server.handle("GET", "/v1/ops", &headers).unwrap().0, 401);
    let public = PeerServer {
        auth: "none".into(),
        loopback: false,
        ..server
    };
    assert_eq!(
        public
            .handle("GET", "/v1/whoami", &BTreeMap::new())
            .unwrap()
            .1["trust"],
        "no authentication"
    );
}

#[test]
fn peer_cursor_keys_preserve_ports_paths_and_endpoint_aliases() {
    let _guard = PEER_ENV_LOCK.lock().unwrap();
    assert_eq!(
        Transport::peer("host.test").unwrap().peer,
        Transport::peer("http://host.test:8765/v1").unwrap().peer
    );
    assert_eq!(
        Transport::peer("https://host.test/store/").unwrap().peer,
        Transport::peer("https://host.test/store/v1").unwrap().peer
    );
    assert_ne!(
        Transport::peer("https://host.test/store-a").unwrap().peer,
        Transport::peer("https://host.test/store-b").unwrap().peer
    );
    assert_ne!(
        Transport::peer("[::1]:8443").unwrap().peer,
        Transport::peer("[::1:8443]").unwrap().peer
    );
}

#[test]
fn configured_sources_deduplicate_and_bootstrap_requires_one() {
    let _guard = PEER_ENV_LOCK.lock().unwrap();
    struct Restore(Vec<(&'static str, Option<std::ffi::OsString>)>);
    impl Drop for Restore {
        fn drop(&mut self) {
            for (name, value) in &self.0 {
                match value {
                    Some(value) => std::env::set_var(name, value),
                    None => std::env::remove_var(name),
                }
            }
        }
    }
    let vars = [
        "LORE_SYNC_URL",
        "LORE_SYNC_TOKEN",
        "LORE_SYNC_AUTH",
        "LORE_SYNC_PEER",
        "LORE_SYNC_PEER_PORT",
        "LORE_SYNC_PEER_SECRET",
    ];
    let _restore = Restore(vars.map(|name| (name, std::env::var_os(name))).into());
    for name in vars {
        std::env::remove_var(name);
    }
    std::env::set_var(
        "LORE_SYNC_PEER",
        "host.test,http://host.test:8765/v1,https://host.test/store,https://host.test/store/v1",
    );
    let targets = net::configured_targets(None).unwrap();
    assert_eq!(targets.len(), 2);
    assert!(net::bootstrap_target(None).is_err());
    assert_eq!(
        net::bootstrap_target(Some("host.test")).unwrap().peer,
        "peer:v1:http://host.test:8765/v1"
    );
    std::env::set_var("LORE_SYNC_URL", "https://hub.example.test");
    std::env::set_var("LORE_SYNC_TOKEN", "fixture-only-token");
    std::env::set_var("LORE_SYNC_AUTH", " TOKEN ");
    assert_eq!(net::configured_targets(None).unwrap().len(), 3);
    assert!(net::bootstrap_target(None).is_err());
    std::env::set_var("LORE_SYNC_PEER", "");
    assert_eq!(net::bootstrap_target(None).unwrap().peer, "hub");
    std::env::remove_var("LORE_SYNC_URL");
    assert!(net::configured_targets(None).is_err());
}

#[test]
fn proxy_html_413_splits_without_advancing_rejected_prefix() {
    let (_t, cfg) = config();
    let mut conn = store::connect(&cfg).unwrap();
    let tx = conn.transaction().unwrap();
    for text in ["one", "two"] {
        store::append_op(&cfg, &tx, "memory", "add", None, &json!({"text":text})).unwrap();
    }
    tx.commit().unwrap();
    let (url, h) = fixture_bytes(vec![
        (200, b"{}".to_vec()),
        (413, b"<html>Request entity too large</html>".to_vec()),
        (200, b"{\"accepted\":1,\"duplicate\":0}".to_vec()),
        (200, b"{\"accepted\":1,\"duplicate\":0}".to_vec()),
    ]);
    let report = net::push(
        &cfg,
        &Transport::new(&url, None, "hub".into()).unwrap(),
        None,
    )
    .unwrap();
    assert_eq!(report["accepted"], 2);
    let requests = h.join().unwrap();
    let batch = |index: usize| -> Value {
        serde_json::from_str(requests[index].rsplit("\r\n").next().unwrap()).unwrap()
    };
    assert_eq!(batch(1)["ops"].as_array().unwrap().len(), 2);
    assert_eq!(batch(1)["ops"][0]["op_id"], batch(2)["ops"][0]["op_id"]);
    assert_eq!(batch(2)["ops"].as_array().unwrap().len(), 1);
    assert_eq!(batch(3)["ops"].as_array().unwrap().len(), 1);
}

#[test]
fn remote_error_code_cannot_echo_credentials_into_diagnostics() {
    let (url, h) = fixture(vec![(
        401,
        json!({"error":"fixture_secret","message":"Bearer fixture_secret"}),
    )]);
    let error = Transport::new(&url, Some("fixture_secret".into()), "hub".into())
        .unwrap()
        .request("GET", "whoami", &[], None)
        .unwrap_err();
    assert_eq!(error.status, 401);
    assert_eq!(error.code, "protocol_error");
    assert_eq!(error.to_string(), "sync protocol_error (401)");
    assert!(!format!("{error:?}").contains("fixture_secret"));
    h.join().unwrap();
}

#[test]
fn native_cli_import_reports_possible_effects_within_first_chunk() {
    let (t, dest) = config();
    let (_source_temp, source) = config();
    let rows = [
        op("Synthetic first receipt", 1),
        op("Synthetic second receipt", 2),
    ];
    assert_eq!(
        lore_core::sync_apply::apply_ops(&source, &rows).unwrap()["applied"],
        2
    );
    let path = t.path().join("receipt-failure.json");
    net::export_bundle(&source, &path).unwrap();
    let conn = store::connect(&dest).unwrap();
    conn.execute_batch("CREATE TRIGGER reject_second BEFORE INSERT ON sync_ops WHEN NEW.machine_seq=2 BEGIN SELECT RAISE(ABORT,'synthetic second receipt failure'); END").unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_lore-rs"))
        .args(["sync", "import"])
        .arg(&path)
        .env_clear()
        .env("HOME", t.path())
        .env("LORE_ROOT", &dest.root)
        .env("LORE_PROJECTS_DIR", &dest.projects)
        .env("LORE_CODEX_SESSIONS_DIR", &dest.codex_sessions)
        .env("LORE_SYNC_HMAC_KEY", KEY)
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("may_have_applied"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        conn.query_row("SELECT count(*) FROM sync_ops", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        1
    );
    assert_eq!(
        lore_core::memory::read_entries(&dest.root.join("USER.md")).unwrap(),
        ["Synthetic first receipt"]
    );
}

#[test]
fn changing_default_peer_port_cannot_reuse_another_endpoint_cursor() {
    let _guard = PEER_ENV_LOCK.lock().unwrap();
    struct Restore(Option<std::ffi::OsString>);
    impl Drop for Restore {
        fn drop(&mut self) {
            match &self.0 {
                Some(value) => std::env::set_var("LORE_SYNC_PEER_PORT", value),
                None => std::env::remove_var("LORE_SYNC_PEER_PORT"),
            }
        }
    }
    let _restore = Restore(std::env::var_os("LORE_SYNC_PEER_PORT"));
    std::env::set_var("LORE_SYNC_PEER_PORT", "8765");
    let legacy = Transport::peer("host.test").unwrap().peer;
    std::env::set_var("LORE_SYNC_PEER_PORT", "9000");
    let changed = Transport::peer("host.test").unwrap().peer;
    assert_ne!(legacy, changed);
    assert_eq!(
        changed,
        Transport::peer("http://host.test:9000/v1").unwrap().peer
    );
    assert_eq!(
        legacy,
        Transport::peer("http://host.test:8765/v1").unwrap().peer
    );
}

#[test]
fn legacy_cursor_is_retained_without_skipping_new_endpoint_history() {
    let (_t, cfg) = config();
    let conn = store::connect(&cfg).unwrap();
    conn.execute(
        "INSERT INTO sync_peers(peer,pushed_seq,pulled_cursor) VALUES('peer:127.0.0.1',42,'9000')",
        [],
    )
    .unwrap();
    let mut row = op("New endpoint starts from zero", 1);
    row["hub_seq"] = json!(1);
    let (url, h) = fixture(vec![(200, json!({"ops":[row],"next":null}))]);
    let transport = Transport::peer(&url).unwrap();
    assert!(transport.peer.starts_with("peer:v1:http://127.0.0.1:"));
    assert_eq!(net::pull(&cfg, &transport).unwrap()["applied"], 1);
    assert!(h.join().unwrap()[0].contains("since=0"));
    assert_eq!(
        conn.query_row(
            "SELECT pulled_cursor FROM sync_peers WHERE peer='peer:127.0.0.1'",
            [],
            |r| r.get::<_, String>(0)
        )
        .unwrap(),
        "9000"
    );
    assert_eq!(
        conn.query_row(
            "SELECT pulled_cursor FROM sync_peers WHERE peer=?",
            [transport.cursor_key()],
            |r| r.get::<_, String>(0)
        )
        .unwrap(),
        "1"
    );
}

#[test]
fn hub_url_and_auth_switches_never_borrow_another_stream_cursor() {
    let (_t, cfg) = config();
    let mut conn = store::connect(&cfg).unwrap();
    conn.execute(
        "INSERT INTO sync_peers(peer,pushed_seq,pulled_cursor) VALUES('hub',99,'9000')",
        [],
    )
    .unwrap();
    let tx = conn.transaction().unwrap();
    store::append_op(
        &cfg,
        &tx,
        "memory",
        "add",
        None,
        &json!({"text":"Authored for both owned hub fixtures"}),
    )
    .unwrap();
    tx.commit().unwrap();
    let mut a = op("First hub stream", 1);
    a["hub_seq"] = json!(1);
    let mut b = op("Second hub stream", 2);
    b["hub_seq"] = json!(1);
    let (url_a, first) = fixture(vec![
        (200, json!({"ops":[a],"next":null})),
        (200, json!({})),
        (200, json!({"accepted":1,"duplicate":0})),
    ]);
    let (url_b, second) = fixture(vec![
        (200, json!({"ops":[b],"next":null})),
        (200, json!({})),
        (200, json!({"accepted":1,"duplicate":0})),
    ]);
    let a = Transport::new(&url_a, Some("fixture-token".into()), "hub".into()).unwrap();
    let b = Transport::new(&url_b, Some("fixture-token".into()), "hub".into()).unwrap();
    assert_eq!(a.peer, b.peer);
    assert_ne!(a.cursor_key(), b.cursor_key());
    assert_eq!(net::pull(&cfg, &a).unwrap()["applied"], 1);
    assert_eq!(net::pull(&cfg, &b).unwrap()["applied"], 1);
    assert_eq!(net::push(&cfg, &a, None).unwrap()["accepted"], 1);
    assert_eq!(net::push(&cfg, &b, None).unwrap()["accepted"], 1);
    let first_requests = first.join().unwrap();
    let second_requests = second.join().unwrap();
    assert!(first_requests[0].contains("since=0"));
    assert!(second_requests[0].contains("since=0"));
    let pushed = |request: &str| -> Value {
        serde_json::from_str(request.rsplit("\r\n").next().unwrap()).unwrap()
    };
    assert_eq!(
        pushed(&first_requests[2])["ops"][0]["op_id"],
        pushed(&second_requests[2])["ops"][0]["op_id"]
    );
    assert_eq!(
        conn.query_row(
            "SELECT pulled_cursor FROM sync_peers WHERE peer='hub'",
            [],
            |r| r.get::<_, String>(0)
        )
        .unwrap(),
        "9000"
    );
    let rotated =
        Transport::new(&url_b, Some("different-account-token".into()), "hub".into()).unwrap();
    assert_ne!(b.cursor_key(), rotated.cursor_key());
    assert!(!rotated.cursor_key().contains("different-account-token"));
    assert!(!rotated.cursor_key().contains(&url_b));
}

fn native_status(
    cfg: &Config,
    home: &std::path::Path,
    hub: Option<&str>,
    peer: Option<&str>,
    token: Option<&str>,
) -> Value {
    let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_lore-rs"));
    command
        .args(["sync", "status"])
        .env_clear()
        .env("HOME", home)
        .env("LORE_ROOT", &cfg.root)
        .env("LORE_PROJECTS_DIR", &cfg.projects)
        .env("LORE_CODEX_SESSIONS_DIR", &cfg.codex_sessions);
    if let Some(url) = hub {
        command.env("LORE_SYNC_URL", url);
    }
    if let Some(url) = peer {
        command.env("LORE_SYNC_PEER", url);
    }
    if let Some(token) = token {
        command.env("LORE_SYNC_TOKEN", token);
    }
    let output = command.output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn native_cli_status_uses_only_active_hub_backlog_and_pull_freshness() {
    let (t, cfg) = config();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let peer_url = format!("{url}/peer-store");
    let token = "status-fixture-token";
    let hub = Transport::new(&url, Some(token.into()), "hub".into()).unwrap();
    let peer = Transport::new(&peer_url, None, "peer:fixture".into()).unwrap();
    let mut conn = store::connect(&cfg).unwrap();
    let tx = conn.transaction().unwrap();
    store::append_op(
        &cfg,
        &tx,
        "memory",
        "add",
        None,
        &json!({"text":"One unsent owned fixture operation"}),
    )
    .unwrap();
    tx.commit().unwrap();
    conn.execute(
        "INSERT INTO sync_peers(peer,pushed_seq,pulled_cursor,last_pull) VALUES('hub',99,'9000',?)",
        [lore_core::utcnow()],
    )
    .unwrap();
    let status = native_status(&cfg, t.path(), Some(&url), None, Some(token));
    assert_eq!(status["unpushed"], 1);
    assert!(status["last_pull_age_s"].is_null());
    let now = time::OffsetDateTime::now_utc();
    let stamp = |hours: i64| {
        (now - time::Duration::hours(hours))
            .format(&time::format_description::well_known::Rfc3339)
            .unwrap()
    };
    conn.execute(
        "INSERT INTO sync_peers(peer,pushed_seq,last_pull) VALUES(?,0,?)",
        rusqlite::params![hub.cursor_key(), stamp(1)],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO sync_peers(peer,pushed_seq,last_pull) VALUES(?,999,?)",
        rusqlite::params![peer.cursor_key(), stamp(2)],
    )
    .unwrap();
    let status = native_status(&cfg, t.path(), Some(&url), Some(&peer_url), Some(token));
    assert_eq!(status["unpushed"], 1);
    assert!((3600.0..3610.0).contains(&status["last_pull_age_s"].as_f64().unwrap()));
    conn.execute(
        "UPDATE sync_peers SET pushed_seq=1 WHERE peer=?",
        [hub.cursor_key()],
    )
    .unwrap();
    assert_eq!(
        native_status(&cfg, t.path(), Some(&url), None, Some(token))["unpushed"],
        0
    );
    assert_eq!(
        native_status(
            &cfg,
            t.path(),
            Some(&url),
            None,
            Some("rotated-fixture-token")
        )["unpushed"],
        1
    );
    conn.execute(
        "UPDATE sync_peers SET last_pull='malformed-time' WHERE peer=?",
        [hub.cursor_key()],
    )
    .unwrap();
    let status = native_status(&cfg, t.path(), Some(&url), Some(&peer_url), Some(token));
    assert!((7200.0..7210.0).contains(&status["last_pull_age_s"].as_f64().unwrap()));
    let peer_only = native_status(&cfg, t.path(), None, Some(&peer_url), None);
    assert_eq!(peer_only["unpushed"], 0);
    assert!((7200.0..7210.0).contains(&peer_only["last_pull_age_s"].as_f64().unwrap()));
    assert!(native_status(&cfg, t.path(), None, None, None).is_null());
    assert!(native_status(&cfg, t.path(), Some("file:///invalid"), None, Some(token)).is_null());
    assert!(native_status(&cfg, t.path(), Some(&url), None, None).is_null());
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    assert_eq!(
        conn.query_row(
            "SELECT pushed_seq FROM sync_peers WHERE peer='hub'",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        99
    );
}

#[test]
fn native_cli_status_never_creates_store_or_contacts_configured_transport() {
    let (t, cfg) = config();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    assert!(!cfg.root.exists());
    assert!(native_status(
        &cfg,
        t.path(),
        Some(&url),
        None,
        Some("status-fixture-token")
    )
    .is_null());
    assert!(!cfg.root.exists());
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}

// Legacy clients signed complete session snapshots. Keep this synthetic (no
// transcript fixtures or user data), with every row below the existing cap.
fn large_session_op(lamport: i64, bytes: usize) -> Value {
    let mut value = op("placeholder", lamport);
    value["class"] = json!("session");
    value["op"] = json!("msgs");
    let mut rows = Vec::new();
    let mut remaining = bytes;
    while remaining > 0 {
        let size = remaining.min(60000);
        rows.push(json!({"ts":"2026-09-29T00:00:00Z","role":"user","content":"Synthetic bounded session text. ".repeat(size / 32 + 1)[..size].to_owned()}));
        remaining -= size;
    }
    value["payload"] = json!({"session_id":"synthetic-large-session","rows":rows});
    let tuple = json!([
        value["op_id"],
        value["machine_id"],
        value["machine_seq"],
        value["lamport"],
        value["class"],
        value["op"],
        value["project_key"],
        value["payload"]
    ]);
    use hmac::{Hmac, Mac};
    let mut mac = Hmac::<sha2::Sha256>::new_from_slice(KEY.as_bytes()).unwrap();
    mac.update(&store::canonical_bytes_bounded(&tuple, 6 * 1024 * 1024).unwrap());
    value["mac"] = json!(mac
        .finalize()
        .into_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>());
    value
}
fn cursor(cfg: &Config, transport: &Transport) -> String {
    store::read_only(cfg)
        .unwrap()
        .query_row(
            "SELECT coalesce(pulled_cursor, '0') FROM sync_peers WHERE peer=?",
            [transport.cursor_key()],
            |row| row.get(0),
        )
        .unwrap()
}

#[test]
fn historical_belief_peer_replay_banks_cursor_and_preserves_signed_quarantine() {
    // #112: a fresh stream must retain signed history, including quarantined
    // entries, rather than repairing missing identities or unsigned hub copies.
    let (temp, source) = config();
    let cases = [
        ("insert", json!({"uid":"retained-belief","subject":"user",
                          "claim":"Synthetic historical belief","confidence":0.8})),
        ("reinforce", json!({"uid":null,"confidence":0.9})),
        ("edge", json!({"src_uid":"retained-belief","dst_uid":null,
                        "rel":"explains","source":"derived"})),
        ("supersede", json!({"uid":"retained-belief","by_uid":null,
                             "reason":"Synthetic missing historical identity"})),
    ];
    let ops: Vec<Value> = cases.iter().enumerate().map(|(i, (verb, payload))| {
        let mut value = op("unused", i as i64 + 1);
        value["class"] = json!("belief");
        value["op"] = json!(verb);
        value["payload"] = payload.clone();
        value["mac"] = json!(lore_core::sync_apply::compute_mac(&value, KEY).unwrap());
        value
    }).collect();
    let admitted = lore_core::sync_apply::apply_ops(&source, &ops).unwrap();
    assert_eq!(admitted["applied"], 1);
    assert_eq!(admitted["quarantined"], 3);

    // Old immutable unsigned copies must still fail admission, including null
    // references: quarantine is available only after successful verification.
    let unsigned: Vec<Value> = ops.iter().enumerate().map(|(i, op)| {
        let mut value = op.clone();
        value["mac"] = Value::Null;
        value["hub_seq"] = json!(i + 1);
        value
    }).collect();
    let (_old_temp, old_destination) = config();
    let (old_url, old_server) = fixture(vec![(200, json!({"ops":unsigned,"next":null}))]);
    let old_transport = Transport::new(&old_url, None, "hub".into()).unwrap();
    let refused = net::pull(&old_destination, &old_transport).unwrap();
    assert_eq!(refused["unverified"], 4);
    assert_eq!(refused["quarantined"], 0);
    assert_eq!(refused["applied"], 0);
    // A receipt cursor can bank after durable unverified staging. It cannot
    // establish the issue's stronger zero-unverified replay success gate.
    assert_eq!(refused["cursor_advanced"], true);
    assert_eq!(cursor(&old_destination, &old_transport), "4");
    assert_eq!(store::read_only(&old_destination).unwrap().query_row(
        "SELECT count(*) FROM beliefs", [], |r| r.get::<_, i64>(0)
    ).unwrap(), 0);
    old_server.join().unwrap();

    let server = PeerServer {
        machine_id: "historical-source".into(),
        cfg: source.clone(),
        loopback: true,
        auth: "none".into(),
        allow: BTreeSet::new(),
        secret: Some("historical-fixture-secret".into()),
    };
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let task = thread::spawn(move || {
        for _ in 0..2 {
            server.connection(listener.accept().unwrap().0).unwrap();
        }
    });
    let (_dest_temp, destination) = config();
    let transport = Transport::new(&url, Some("historical-fixture-secret".into()),
                                   "peer:historical-source".into()).unwrap();
    let report = net::pull(&destination, &transport).unwrap();
    assert_eq!(report["fetched"], 4);
    assert_eq!(report["applied"], 1);
    assert_eq!(report["quarantined"], 3);
    for field in ["unverified", "failed", "deferred", "unknown", "skipped"] {
        assert_eq!(report[field], 0, "{field}: {report}");
    }
    assert_eq!(report["cursor_advanced"], true);
    assert_eq!(cursor(&destination, &transport), "4");
    let conn = store::read_only(&destination).unwrap();
    for original in &ops {
        let (payload, mac, state): (String, String, i64) = conn.query_row(
            "SELECT payload,mac,applied FROM sync_ops WHERE op_id=?",
            [original["op_id"].as_str().unwrap()],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        ).unwrap();
        let mut retained = original.clone();
        retained["payload"] = serde_json::from_str(&payload).unwrap();
        retained["mac"] = json!(mac);
        assert_eq!(retained, *original);
        assert!(lore_core::sync_apply::verify_mac(&retained, Some(KEY)));
        assert_eq!(state, if original["op"] == "insert" { 1 } else { 5 });
    }
    // A log digest alone does not prove state convergence. Compare this
    // fixture's portable belief fields and related counts as well.
    let belief_state = |cfg: &Config| {
        let conn = store::read_only(cfg).unwrap();
        let state: Value = conn.query_row(
            "SELECT uid,subject,claim,confidence,status FROM beliefs",
            [], |r| Ok(json!([r.get::<_, String>(0)?, r.get::<_, String>(1)?,
                             r.get::<_, String>(2)?, r.get::<_, f64>(3)?,
                             r.get::<_, String>(4)?])),
        ).unwrap();
        for table in ["belief_evidence", "belief_edges", "belief_outcomes"] {
            let count: i64 = conn.query_row(&format!("SELECT count(*) FROM {table}"),
                                           [], |r| r.get(0)).unwrap();
            assert_eq!(count, if table == "belief_evidence" { 1 } else { 0 });
        }
        assert_eq!(conn.query_row("SELECT count(*) FROM beliefs", [],
                                 |r| r.get::<_, i64>(0)).unwrap(), 1);
        lore_core::digest(&store::canonical_bytes(&state).unwrap())
    };
    assert_eq!(belief_state(&source), belief_state(&destination));
    let source_bundle = temp.path().join("source.json");
    let replay_bundle = temp.path().join("replay.json");
    net::export_bundle(&source, &source_bundle).unwrap();
    net::export_bundle(&destination, &replay_bundle).unwrap();
    let bundle = |path| serde_json::from_slice::<Value>(&std::fs::read(path).unwrap()).unwrap();
    assert_eq!(bundle(&source_bundle), bundle(&replay_bundle));

    let repeated = net::pull_from(&destination, &transport, Some(0), false).unwrap();
    assert_eq!(repeated["duplicate"], 4);
    assert_eq!(repeated["applied"], 0);
    assert_eq!(cursor(&destination, &transport), "4");
    assert_eq!(belief_state(&source), belief_state(&destination));
    task.join().unwrap();
}

#[test]
fn large_signed_session_hub_pull_keeps_memory_order_signature_and_duplicates() {
    let (_temp, mut cfg) = config();
    cfg.sync.classes.insert("sessions".into());
    let mut before = op("Before large session", 1);
    let mut session = large_session_op(2, 2_650_000);
    let mut after = op("After large session", 3);
    before["hub_seq"] = json!(1);
    session["hub_seq"] = json!(2);
    after["hub_seq"] = json!(3);
    assert!(lore_core::sync_apply::verify_mac(&session, Some(KEY)));
    let (url, handle) = fixture(vec![
        (
            200,
            json!({"ops":[before.clone(),session.clone()],"next":2}),
        ),
        (200, json!({"ops":[after.clone()],"next":null})),
        (200, json!({"ops":[before,session,after],"next":null})),
    ]);
    let transport = Transport::new(&url, Some("fixture-token".into()), "hub".into()).unwrap();
    let report = net::pull(&cfg, &transport).unwrap();
    assert_eq!(report["applied"], 3);
    assert_eq!(report["failed"], 0);
    assert_eq!(report["unverified"], 0);
    assert_eq!(cursor(&cfg, &transport), "3");
    assert_eq!(
        lore_core::memory::read_entries(&cfg.root.join("USER.md")).unwrap(),
        ["After large session", "Before large session"]
    );
    let conn = store::read_only(&cfg).unwrap();
    let bytes: i64 = conn
        .query_row("SELECT sum(length(content)) FROM msg", [], |r| r.get(0))
        .unwrap();
    assert_eq!(bytes, 2_650_000);
    let repeated = net::pull_from(&cfg, &transport, Some(0), false).unwrap();
    assert_eq!(repeated["duplicate"], 3);
    assert_eq!(repeated["applied"], 0);
    assert_eq!(
        conn.query_row("SELECT sum(length(content)) FROM msg", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        bytes
    );
    assert_eq!(cursor(&cfg, &transport), "3");
    handle.join().unwrap();
}
#[test]
fn newer_session_snapshot_does_not_read_prior_large_payload() {
    let (_temp, mut cfg) = config();
    cfg.sync.classes.insert("sessions".into());
    let prior = large_session_op(1, 2_650_000);
    let next = large_session_op(2, 800);
    assert_eq!(lore_core::sync_apply::apply_ops(&cfg, &[prior]).unwrap()["applied"], 1);
    let report = lore_core::sync_apply::apply_ops(&cfg, &[next]).unwrap();
    assert_eq!(report["applied"], 1);
    assert_eq!(report["failed"], 0);
    let conn = store::read_only(&cfg).unwrap();
    let bytes: i64 = conn.query_row("SELECT sum(length(content)) FROM msg", [], |r| r.get(0)).unwrap();
    assert_eq!(bytes, 800);
}
#[test]
fn oversized_session_and_other_classes_refuse_before_effects() {
    for mut rejected in [
        large_session_op(2, 4 * 1024 * 1024),
        large_session_op(2, 2_650_000),
    ] {
        // The second case cannot obtain the larger bound merely by carrying
        // session-shaped fields under a memory or different session verb.
        if lore_core::sync_apply::validate_envelope(&rejected).is_ok() {
            rejected["class"] = json!("memory");
        }
        assert!(matches!(
            lore_core::sync_apply::validate_envelope(&rejected),
            Err(Error::TooLarge)
        ));
        let (_temp, cfg) = config();
        let mut before = op("Must remain absent", 1);
        before["hub_seq"] = json!(1);
        rejected["hub_seq"] = json!(2);
        let (url, handle) = fixture(vec![(200, json!({"ops":[before,rejected],"next":null}))]);
        let transport = Transport::new(&url, None, "hub".into()).unwrap();
        assert!(matches!(net::pull(&cfg, &transport), Err(Error::TooLarge)));
        assert!(!cfg.root.join("USER.md").exists());
        assert_eq!(cursor(&cfg, &transport), "0");
        assert_eq!(
            store::read_only(&cfg)
                .unwrap()
                .query_row("SELECT count(*) FROM sync_ops", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            0
        );
        handle.join().unwrap();
    }
    let mut other = large_session_op(2, 2_650_000);
    other["op"] = json!("upsert");
    assert!(matches!(
        lore_core::sync_apply::validate_envelope(&other),
        Err(Error::TooLarge)
    ));
}
#[test]
fn large_session_bad_signature_never_writes_messages_or_banks_cursor() {
    let (_temp, mut cfg) = config();
    cfg.sync.classes.insert("sessions".into());
    let mut session = large_session_op(2, 2_650_000);
    // Editing a signed class/payload never transfers the original authority.
    let mut spoofed = session.clone();
    spoofed["class"] = json!("memory");
    assert!(!lore_core::sync_apply::verify_mac(&spoofed, Some(KEY)));
    session["payload"]["rows"][0]["content"] = json!("Changed bounded session text. ".repeat(2000));
    assert!(!lore_core::sync_apply::verify_mac(&session, Some(KEY)));
    let mut before = op("Safe signed memory", 1);
    before["hub_seq"] = json!(1);
    session["hub_seq"] = json!(2);
    let (url, handle) = fixture(vec![(200, json!({"ops":[before,session],"next":null}))]);
    let transport = Transport::new(&url, None, "hub".into()).unwrap();
    let report = net::pull(&cfg, &transport).unwrap();
    assert_eq!(report["applied"], 1);
    assert_eq!(report["failed"], 1);
    assert_eq!(cursor(&cfg, &transport), "0");
    assert_eq!(
        store::read_only(&cfg)
            .unwrap()
            .query_row("SELECT count(*) FROM msg", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        0
    );
    handle.join().unwrap();
}
