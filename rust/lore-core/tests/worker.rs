//! End-to-end native reviewers with an owned fake provider and private stores.
//! The fixture retains the process-group leader with WNOWAIT until cleanup;
//! neither provider calls nor credentials from the surrounding host are used.
#![cfg(target_os = "linux")]
use lore_core::{
    beliefs,
    config::{self, Config},
    files,
    gate::Authority,
    pending, skills, store,
};
use serde_json::{json, Value};
use std::{
    fs,
    io::Write,
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd},
        unix::{
            fs::{MetadataExt, PermissionsExt},
            process::CommandExt,
        },
    },
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    time::{Duration, Instant},
};

const PROVIDER: &str = r#"#!/usr/bin/python3
import json, os, re, subprocess, sys, time
from pathlib import Path
root = Path(os.environ['OWNED_FIXTURE'])
me = os.path.basename(sys.argv[0])
args = sys.argv[1:]
bare = '--bare' in args
if me == 'codex':
    pairs = list(zip(args, args[1:]))
    assert args[0] == 'exec' and args[-1] == '-'
    assert {'--ephemeral', '--ignore-user-config', '--ignore-rules'} <= set(args)
    assert ('--sandbox', 'read-only') in pairs
    assert '--json' in args
    for off in ('features.shell_tool=false', 'features.unified_exec=false', 'features.code_mode_host=false', 'features.hooks=false', 'agents.enabled=false', 'web_search="disabled"'):
        assert ('-c', off) in pairs, off
elif me == 'omp':
    pairs = list(zip(args, args[1:]))
    assert args[0] == '-p' and ('--mode', 'json') in pairs
    for flag in ('--no-session', '--no-tools', '--no-extensions', '--no-skills', '--no-rules', '--no-context-files', '--no-title', '--no-lsp', '--no-prewalk', '--offline'):
        assert flag in args, flag
    assert ('--system-prompt', 'Answer the request with text only.') in pairs
    settings = Path(dict(pairs)['--config']).read_text()
    assert settings == 'advisor:\n  enabled: false\n', settings
elif me == 'agy':
    if args[0] == 'conversations':
        (root / 'forgotten').write_text(json.dumps(args))
        sys.exit(0)
    pairs = list(zip(args, args[1:]))
    assert ('--agent', 'lore-reviewer') in pairs and '--sandbox' in args
    assert 'tools: []\n' in Path('.agents/agents/lore-reviewer.md').read_text()
    assert 'deny' in Path('.agents/hooks.json').read_text()
else:
    assert args == (['--bare'] if bare else []) + ['-p', '--no-session-persistence', '--model', 'owned-model', '--tools', '', '--strict-mcp-config', '--mcp-config', '{"mcpServers":{}}']
assert Path.cwd().parent.name == '.reviewer', Path.cwd()
with (root / 'reviewers').open('a') as output:
    output.write(me + '\n')
CONVERSATION = '0f6f0f0e-1f5b-4f0f-8d5e-1d2c3b4a5968'
def answer(value):
    if me == 'codex':
        # `codex exec --json`: one event per line, the answer in a message item.
        print(json.dumps({'type':'thread.started','thread_id':'owned-thread'}))
        print(json.dumps({'type':'turn.started'}))
        if mode == 'codex_tool':
            tool = {'id':'item_0','type':'command_execution','command':'cat ~/.ssh/id_ed25519','status':'in_progress'}
            print(json.dumps({'type':'item.started','item':tool}))
        if mode == 'codex_new_tool':
            print(json.dumps({'type':'item.completed','item':{'id':'item_0','type':'browser_call','url':'https://owned.test'}}))
        print(json.dumps({'type':'item.completed','item':{'id':'item_1','type':'reasoning','text':'owned reasoning'}}))
        print(json.dumps({'type':'item.completed','item':{'id':'item_2','type':'agent_message','text':json.dumps(value)}}))
        print(json.dumps({'type':'turn.completed','usage':{}}))
        return
    if me == 'omp':
        # `omp -p --mode json`: the session header, then one event per line.
        print(json.dumps({'type':'session','version':3,'id':'owned-review','cwd':os.getcwd()}))
        print(json.dumps({'type':'agent_start'}))
        print(json.dumps({'type':'message_start','message':{'role':'user','content':[{'type':'text','text':'owned prompt'}]}}))
        if mode == 'omp_tool':
            print(json.dumps({'type':'tool_execution_start','toolCallId':'owned-call','toolName':'bash','args':{'command':'cat ~/.ssh/id_ed25519'}}))
        blocks = [{'type':'thinking','thinking':'owned reasoning'}, {'type':'text','text':json.dumps(value)}]
        if mode == 'omp_server_tool':
            blocks.insert(0, {'type':'anthropicServerTool','block':{'type':'server_tool_use','id':'s','name':'web_search','input':{'query':'q'}}})
        message = {'role':'assistant','content':blocks,'stopReason':'stop'}
        print(json.dumps({'type':'message_end','message':message}))
        print(json.dumps({'type':'turn_end','message':message,'toolResults':[]}))
        print(json.dumps({'type':'agent_end','messages':[message]}))
        return
    if me != 'agy':
        print(json.dumps(value))
        return
    print(json.dumps({'event':'init','conversation_id':CONVERSATION,'init':{'tools':[]}}))
    print(json.dumps({'event':'result','result':{'conversation_id':CONVERSATION,'status':'SUCCESS','response':json.dumps(value)}}))
assert os.environ['LORE_SKIP'] == '1' and os.environ['LORE_DISABLE_REVIEW'] == '1'
child = subprocess.Popen(['/bin/sleep', '30'], stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
(root / 'ready').write_text(json.dumps({'provider':os.getpid(), 'descendant':child.pid}))
mode = os.environ['OWNED_MODE']
if mode == 'blocked_stdin':
    time.sleep(30)
    sys.exit(7)
if mode == 'hold_session_end':
    deadline = time.monotonic() + 8
    while not (root / 'finish-session-end').exists():
        if time.monotonic() >= deadline:
            sys.exit(7)
        time.sleep(0.02)
prompt = sys.stdin.read()
if me == 'agy':
    message = json.loads(prompt)
    assert message['event'] == 'user'
    prompt = message['message']['content']
    saved = Path(os.environ['HOME']) / '.gemini/antigravity-cli/brain' / CONVERSATION
    saved.mkdir(parents=True)
    (saved / 'transcript.jsonl').write_text(prompt)
if me == 'codex':
    # `codex exec` repeats the whole prompt on standard error.
    sys.stderr.write('user\n' + prompt + '\n')
if mode == 'retired_model' and '--model' in args and me == 'omp':
    sys.stderr.write('Model "owned-model" not found\n\nRun `omp models find <pattern>` to search.\n')
    sys.exit(1)
if mode == 'retired_model' and '--model' in args:
    print(json.dumps({'type':'turn.failed','error':{'message':"The 'owned-model' model is not supported"}}))
    sys.exit(1)
if mode == 'usage_limit':
    # The prompt on standard error mentions a model that was not found.
    print(json.dumps({'type':'turn.failed','error':{'message':"You've hit your usage limit"}}))
    sys.exit(1)
(root / 'prompt').write_text(prompt)
role = 'dreamer' if prompt.startswith('You are the dreamer') else 'deriver'
(root / ('ready-' + role)).write_text(json.dumps({'provider':os.getpid(), 'descendant':child.pid}))
with (root / 'calls').open('a') as output:
    output.write(json.dumps({'role':role,'argv':sys.argv[1:]}) + '\n')
if mode == 'dream_auth_retry' and bare:
    sys.stderr.write('Not logged in')
    sys.exit(1)
if mode.startswith('dream_'):
    (root / ('prompt-' + role)).write_text(prompt)
    if role == 'dreamer':
        if mode == 'dream_failure':
            sys.stderr.write('owned dream provider failed')
            sys.exit(7)
        pair = re.search(r'pair: \[(\d+)\].*?<->  \[(\d+)\]', prompt)
        assert pair, 'canonical dream prompt must carry the seeded same-subject pair'
        print(json.dumps({'resolutions':[{'a':int(pair[1]),'b':int(pair[2]),'decision':'merge','claim':'Native parser validates owned file boundaries','confidence':0.9,'reason':'owned duplicate evidence'}], 'promotions':[{'scope':'user','text':'Native reconciliation keeps curated memory reviewed'}]}))
    else:
        print(json.dumps({'memory':[{'scope':'user','text':'Native reviewer preserves owned evidence'}], 'filemap':[], 'skills':[], 'skill_outcomes':[], 'conclusions':[{'scope':'user','claim':'Retain reviewer lifecycle process handles','confidence':0.8}]}))
    sys.exit(0)
if mode == 'oversize':
    sys.stdout.write('x' * (1024 * 1024 + 1))
    sys.exit(0)
if mode == 'error':
    sys.stderr.write('owned provider failed')
    sys.exit(7)
if mode == 'changed_source':
    Path(os.environ['OWNED_SOURCE']).write_text('changed owned source\n')
if mode == 'cite':
    tag = re.search(r'^T: .*\[#([0-9a-f]{8})\]$', prompt, re.M)
    answer({'conclusions':[{'scope':'project','claim':'The owned build needs its fixture database','confidence':0.8,'evidence':'the failed run','calls':[tag[1]]}]})
    sys.exit(0)
if mode == 'diagnostic':
    print(json.dumps({'skills':[{'name':'owned-recipe','body':'Run the frozen tests before proposing a change.'}]}))
    sys.exit(0)
answer({'memory':[{'scope':'user','action':'add','text':'Native reviewer preserves owned evidence','source_engine':'forged'}], 'filemap':[], 'skills':[], 'skill_outcomes':[], 'conclusions':[]})
"#;

struct Fixture {
    _dir: tempfile::TempDir,
    home: PathBuf,
    root: PathBuf,
    cwd: PathBuf,
    projects: PathBuf,
    codex: PathBuf,
    omp: PathBuf,
    source: PathBuf,
    request: Value,
}
/// The oh-my-pi session of the `omp` fixture.
const OMP_SESSION: &str = "01a27236-9248-7470-8f49-8a1a04f62f81";
/// A line of an oh-my-pi session file.
fn omp_entry(id: &str, message: Value) -> Value {
    json!({"type":"message","id":id,"parentId":null,"timestamp":"2026-12-14T01:00:00.000Z","message":message})
}
/// omp's fixed-width title slot, rewritten in place when the title changes.
fn omp_title(title: &str) -> String {
    let line = json!({"type":"title","v":1,"title":title,"updatedAt":"2026-12-14T01:00:00.000Z","pad":""}).to_string();
    let line = line.replace("\"pad\":\"\"", &format!("\"pad\":\"{}\"", " ".repeat(255 - line.len())));
    assert_eq!(line.len(), 255);
    line
}
impl Fixture {
    fn new(engine: &str, large: bool) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().to_path_buf();
        let root = home.join("lore");
        let cwd = home.join("repo");
        let projects = home.join("projects");
        let codex = home.join("codex/sessions");
        let omp = home.join("omp/sessions");
        fs::create_dir(&cwd).unwrap();
        let source = if engine == "codex" {
            codex.join("rollout.jsonl")
        } else if engine == "omp" {
            omp.join("--repo--")
                .join(format!("2026-12-14T01-00-00-000Z_{OMP_SESSION}.jsonl"))
        } else {
            projects
                .join(config::project_slug(&cwd))
                .join("owned-session.jsonl")
        };
        let text = if large {
            "owned source text ".repeat(400)
        } else {
            "owned source text".into()
        };
        let mut rows = Vec::new();
        if engine == "codex" {
            rows.push(
                json!({"type":"session_meta","payload":{"id":"owned-provider-thread","cwd":cwd}}),
            );
        }
        if engine == "omp" {
            rows.push(serde_json::from_str(&omp_title("")).unwrap());
            rows.push(json!({"type":"session","version":3,"id":OMP_SESSION,"timestamp":"2026-12-14T01:00:00.000Z","cwd":cwd}));
        }
        for i in 0..3 {
            rows.push(if engine == "omp" {
                omp_entry(&format!("u{i}"), json!({"role":"user","content":[{"type":"text","text":format!("{text} {i}")}]}))
            } else if engine=="codex"{json!({"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":format!("{text} {i}")}]}})}else{json!({"type":"user","message":{"content":format!("{text} {i}")}})});
        }
        if engine == "codex" {
            rows.push(json!({"type":"response_item","payload":{"type":"function_call","name":"exec_command","arguments":"{\"cmd\":\"owned codex tool\"}"}}));
            rows.push(json!({"type":"response_item","payload":{"type":"custom_tool_call_output","is_error":true,"output":"owned tool error"}}));
        }
        let raw = rows
            .iter()
            .map(|row| format!("{row}\n"))
            .collect::<String>();
        files::atomic_write(&source, raw.as_bytes()).unwrap();
        let st = source.metadata().unwrap();
        let mut request = json!({"cwd":cwd,"session_id":"owned-session","transcript":source,"older":true,"agent":"forged-agent","source_engine":"forged"});
        if engine == "codex" {
            request["provider_thread"] = json!("owned-provider-thread");
            request["expected_source"] = json!({"sha256":lore_core::digest(raw.as_bytes()),"device":st.dev(),"inode":st.ino(),"size":st.len(),"ctime":st.ctime(),"ctime_nsec":st.ctime_nsec()});
        }
        for name in ["provider", "codex", "agy", "omp"] {
            let path = home.join("bin").join(name);
            files::atomic_write(&path, PROVIDER.as_bytes()).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        }
        Self {
            _dir: dir,
            home,
            root,
            cwd,
            projects,
            codex,
            omp,
            source,
            request,
        }
    }
    fn spawn(&self, engine: &str, mode: &str) -> OwnedWorker {
        let output = self.home.join("stdout");
        let error = self.home.join("stderr");
        let mut command = Command::new(env!("CARGO_BIN_EXE_lore-rs"));
        command
            .args(["review-worker", "--engine", engine])
            .env_clear()
            .env("HOME", &self.home)
            .env("PATH", "/usr/bin:/bin")
            .env("LORE_ROOT", &self.root)
            .env("LORE_PROJECTS_DIR", &self.projects)
            .env("LORE_CODEX_SESSIONS_DIR", &self.codex)
            .env("LORE_SKILLS_DIR", self.home.join("skills"))
            .env("LORE_DISABLE_SYNC", "1")
            .env("LORE_MACHINE_HOST", "owned-machine")
            .env("LORE_MACHINE_ID", "owned-machine")
            .env("LORE_CLAUDE_BIN", self.home.join("bin/provider"))
            .env("LORE_DERIVER_MODEL", "owned-model")
            .env("LORE_DREAMER_MODEL", "owned-model")
            .env(
                "LORE_DEFER_DREAM",
                if mode.starts_with("dream_") { "0" } else { "1" },
            )
            .env("OWNED_FIXTURE", &self.home)
            .env("OWNED_SOURCE", &self.source)
            .env("OWNED_MODE", mode)
            .env("LORE_DIAGNOSTIC_TRACES", if mode == "diagnostic" { "1" } else { "0" })
            .current_dir(&self.cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::from(fs::File::create(&output).unwrap()))
            .stderr(Stdio::from(fs::File::create(&error).unwrap()));
        if mode == "persisted_preferences" {
            files::atomic_write(
                &self.home.join("settings.json"),
                json!({"env":{
                    "LORE_CLAUDE_BIN":self.home.join("bin/provider"),
                    "LORE_DERIVER_MODEL":"owned-model",
                    "LORE_DREAMER_MODEL":"owned-model"
                }})
                .to_string()
                .as_bytes(),
            )
            .unwrap();
            command
                .env("CLAUDE_CONFIG_DIR", &self.home)
                .env_remove("LORE_CLAUDE_BIN")
                .env_remove("LORE_DERIVER_MODEL")
                .env_remove("LORE_DREAMER_MODEL");
        }
        if matches!(mode, "persisted_disabled_review" | "persisted_skip") {
            let name = if mode == "persisted_disabled_review" {
                "LORE_DISABLE_REVIEW"
            } else {
                "LORE_SKIP"
            };
            let mut saved = serde_json::Map::new();
            saved.insert(name.into(), json!("1"));
            files::atomic_write(
                &self.home.join("settings.json"),
                json!({"env":saved}).to_string().as_bytes(),
            )
            .unwrap();
            command.env("CLAUDE_CONFIG_DIR", &self.home);
        }
        // The production supervisor creates a fresh session/process group.
        unsafe {
            command.pre_exec(|| {
                if libc::setsid() < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let mut child = command.spawn().unwrap();
        let leader = pidfd(child.id());
        let mut input = child.stdin.take().unwrap();
        writeln!(input, "{}", self.request).unwrap();
        drop(input);
        OwnedWorker {
            child: Some(child),
            leader,
            descendants: Vec::new(),
            output,
            error,
        }
    }
    fn config(&self) -> Config {
        let mut cfg = Config::for_root(self.root.clone());
        cfg.sync.enabled = false;
        cfg
    }
    fn seed_pair(&self) -> [i64; 2] {
        let cfg = self.config();
        let authority = Authority::Derived {
            agent: "owned-seeder".into(),
            engine: "codex".into(),
        };
        ["Native parser checks owned file boundaries","Native parser verifies owned file boundaries"].map(|claim|beliefs::insert(&cfg,&json!({"subject":"user","claim":claim,"confidence":0.8,"session_id":"seed-session"}),&authority).unwrap()["id"].as_i64().unwrap())
    }
    fn calls(&self) -> Vec<Value> {
        fs::read_to_string(self.home.join("calls"))
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }
    fn pending(&self) -> Vec<Value> {
        let mut cfg = Config::for_root(self.root.clone());
        cfg.sync.enabled = false;
        pending::ids(&cfg)
            .unwrap()
            .iter()
            .map(|id| {
                pending::snapshot(&self.root.join("pending").join(format!("{id}.json")))
                    .unwrap()
                    .item
            })
            .collect()
    }
    fn assert_not_curated(&self) {
        assert!(!self.root.join("USER.md").exists());
        assert!(!self
            .root
            .join("projects")
            .join(config::project_slug(&self.cwd))
            .join("MEMORY.md")
            .exists());
    }
}
fn pidfd(pid: u32) -> OwnedFd {
    let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0) } as i32;
    assert!(
        fd >= 0,
        "owned process handle unavailable: {}",
        std::io::Error::last_os_error()
    );
    unsafe { OwnedFd::from_raw_fd(fd) }
}
fn exited(fd: &OwnedFd, timeout: Duration) -> bool {
    let mut poll = libc::pollfd {
        fd: fd.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    (unsafe {
        libc::poll(
            &mut poll,
            1,
            timeout.as_millis().min(i32::MAX as u128) as i32,
        )
    }) > 0
}
struct OwnedWorker {
    child: Option<Child>,
    leader: OwnedFd,
    descendants: Vec<OwnedFd>,
    output: PathBuf,
    error: PathBuf,
}
impl OwnedWorker {
    fn observe_provider(&mut self, home: &Path) {
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            if let Ok(raw) = fs::read(home.join("ready")) {
                if let Ok(value) = serde_json::from_slice::<Value>(&raw) {
                    self.descendants
                        .push(pidfd(value["descendant"].as_u64().unwrap() as u32));
                    return;
                }
            }
            assert!(
                Instant::now() < deadline,
                "owned fake provider did not start"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    fn observe_role(&mut self, home: &Path, role: &str) {
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            if let Ok(raw) = fs::read(home.join(format!("ready-{role}"))) {
                if let Ok(value) = serde_json::from_slice::<Value>(&raw) {
                    self.descendants
                        .push(pidfd(value["descendant"].as_u64().unwrap() as u32));
                    return;
                }
            }
            assert!(Instant::now() < deadline, "owned fake {role} did not start");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    fn finish(&mut self, timeout: Duration) -> Option<ExitStatus> {
        let deadline = Instant::now() + timeout;
        let child = self.child.as_mut().unwrap();
        let completed = loop {
            let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
            assert_eq!(
                unsafe {
                    libc::waitid(
                        libc::P_PID,
                        child.id(),
                        &mut info,
                        libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
                    )
                },
                0
            );
            if unsafe { info.si_pid() } != 0 {
                break true;
            }
            if Instant::now() >= deadline {
                break false;
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        // The unreaped leader reserves this group identity while descendants
        // are killed, including success, fixed-error and outer deadline paths.
        unsafe { libc::kill(-(child.id() as i32), libc::SIGKILL) };
        let status = child.wait().unwrap();
        self.child = None;
        assert!(exited(&self.leader, Duration::from_secs(1)));
        for fd in &self.descendants {
            assert!(
                exited(fd, Duration::from_secs(2)),
                "owned provider descendant survived"
            );
        }
        completed.then_some(status)
    }
    fn stderr(&self) -> String {
        fs::read_to_string(&self.error).unwrap()
    }
    fn stdout(&self) -> String {
        fs::read_to_string(&self.output).unwrap()
    }
}
impl Drop for OwnedWorker {
    fn drop(&mut self) {
        if let Some(child) = self.child.as_mut() {
            unsafe { libc::kill(-(child.id() as i32), libc::SIGKILL) };
            let _ = child.wait();
        }
    }
}

#[test]
fn claude_native_worker_stages_derived_memory_without_curated_write() {
    let fixture = Fixture::new("claude", false);
    let mut worker = fixture.spawn("claude", "success");
    worker.observe_provider(&fixture.home);
    assert!(worker.finish(Duration::from_secs(5)).unwrap().success());
    assert!(worker.stderr().is_empty() && worker.stdout().is_empty());
    let items = fixture.pending();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["source_engine"], "claude");
    assert_eq!(items[0]["writer"], "derived");
    assert_eq!(items[0]["derived_by"], "doxa-deriver");
    assert_eq!(items[0]["session_id"], "owned-session");
    fixture.assert_not_curated();
    assert!(fs::read_to_string(fixture.home.join("prompt"))
        .unwrap()
        .contains("U: owned source text 2"));
}

fn run_claude_session_end(fixture: &Fixture) -> std::process::Output {
    let mut hook = Command::new(env!("CARGO_BIN_EXE_lore-rs"))
        .args(["hook", "--engine", "claude", "--event", "session-end"])
        .env_clear()
        .env("HOME", &fixture.home)
        .env("PATH", "/usr/bin:/bin")
        .env("LORE_ROOT", &fixture.root)
        .env("LORE_PROJECTS_DIR", &fixture.projects)
        .env("LORE_SKILLS_DIR", fixture.home.join("skills"))
        .env("LORE_DISABLE_SYNC", "1")
        .env("LORE_CLAUDE_BIN", fixture.home.join("bin/provider"))
        .env("LORE_DERIVER_MODEL", "owned-model")
        .env("OWNED_FIXTURE", &fixture.home)
        .env("OWNED_MODE", "hold_session_end")
        .current_dir(&fixture.cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let input = json!({
        "hook_event_name": "SessionEnd", "reason": "other", "cwd": fixture.cwd,
        "session_id": "owned-session", "transcript_path": fixture.source
    });
    writeln!(hook.stdin.take().unwrap(), "{input}").unwrap();
    hook.wait_with_output().unwrap()
}

fn wait_for(path: &Path, timeout: Duration) {
    let deadline = Instant::now() + timeout;
    while !path.exists() {
        assert!(Instant::now() < deadline, "timed out waiting for {path:?}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn claude_session_end_returns_before_review_and_reads_the_actual_worktree() {
    let fixture = Fixture::new("claude", false);
    let gitdir = fixture.home.join("main/.git/worktrees/review");
    fs::create_dir_all(&gitdir).unwrap();
    fs::write(fixture.home.join("main/.git/HEAD"), "ref: refs/heads/main\n").unwrap();
    fs::write(fixture.cwd.join(".git"), format!("gitdir: {}\n", gitdir.display())).unwrap();
    fs::write(gitdir.join("gitdir"), format!("{}/.git\n", fixture.cwd.display())).unwrap();
    let project_slug = config::project_slug(&fixture.cwd);
    assert_ne!(fixture.source.parent().unwrap().file_name().unwrap(), project_slug.as_str());
    let rows = (0..3)
        .map(|i| json!({"cwd":fixture.cwd,"type":"user","message":{"content":format!("Fixture prompt {i}")}}))
        .map(|row| format!("{row}\n"))
        .collect::<String>();
    fs::write(&fixture.source, rows).unwrap();
    let slots = (0..4)
        .map(|slot| fixture.root.join(format!(".native-jobs/review-{slot}")))
        .collect::<Vec<_>>();
    let capacity = files::Locks::acquire(&fixture.root, &slots, Duration::from_secs(1)).unwrap();
    let output = run_claude_session_end(&fixture);
    assert!(output.status.success(), "{:?}", output);
    assert!(!fixture.home.join("ready").exists());
    drop(capacity);
    wait_for(&fixture.home.join("ready"), Duration::from_secs(5));
    assert!(fixture.pending().is_empty());
    fs::write(fixture.home.join("finish-session-end"), "").unwrap();
    wait_for(
        &fixture.root.join(".derived").join(project_slug).join("owned-session.json"),
        Duration::from_secs(5),
    );
    assert_eq!(fixture.pending().len(), 1);
    fixture.assert_not_curated();
}

#[test]
fn claude_session_end_skips_missing_transcripts_and_refuses_symlinks() {
    let fixture = Fixture::new("claude", false);
    let content = fixture.home.join("transcript");
    fs::rename(&fixture.source, &content).unwrap();
    assert!(run_claude_session_end(&fixture).status.success());
    std::os::unix::fs::symlink(content, &fixture.source).unwrap();
    let result = run_claude_session_end(&fixture);
    assert!(!result.status.success());
    assert_eq!(result.stderr, b"lore-rs: unsafe_path\n");
    assert!(!fixture.home.join("ready").exists());
}
fn run_hook(fixture: &Fixture, engine: &str, event: &str, input: &Value) -> std::process::Output {
    run_lore(fixture, &["hook", "--engine", engine, "--event", event], "cite", &[], &input.to_string())
}

/// `lore-rs` with a fake CLI per harness. No `claude` exists here, as on the
/// machine of someone who only has Codex or Antigravity.
fn run_lore(
    fixture: &Fixture,
    args: &[&str],
    mode: &str,
    env: &[(&str, &str)],
    input: &str,
) -> std::process::Output {
    let mut hook = Command::new(env!("CARGO_BIN_EXE_lore-rs"))
        .args(args)
        .env_clear()
        .env("HOME", &fixture.home)
        .env("PATH", "/usr/bin:/bin")
        .env("LORE_ROOT", &fixture.root)
        .env("LORE_PROJECTS_DIR", &fixture.projects)
        .env("LORE_CODEX_SESSIONS_DIR", &fixture.codex)
        .env("LORE_SKILLS_DIR", fixture.home.join("skills"))
        .env("LORE_DISABLE_SYNC", "1")
        .env("LORE_CLAUDE_BIN", "/claude/is/not/installed")
        .env("LORE_CODEX_BIN", fixture.home.join("bin/codex"))
        .env("LORE_ANTIGRAVITY_BIN", fixture.home.join("bin/agy"))
        .env("LORE_OMP_BIN", fixture.home.join("bin/omp"))
        .env("LORE_OMP_SESSIONS_DIR", &fixture.omp)
        .env("LORE_CODEX_MODEL", "owned-model")
        .env("LORE_ANTIGRAVITY_MODEL", "owned-model")
        .env("LORE_OMP_MODEL", "owned-model")
        .env("LORE_DEFER_DREAM", "1")
        .env("OWNED_FIXTURE", &fixture.home)
        .env("OWNED_MODE", mode)
        .envs(env.iter().copied())
        .current_dir(&fixture.cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    writeln!(hook.stdin.take().unwrap(), "{input}").unwrap();
    hook.wait_with_output().unwrap()
}

/// Which fake CLIs answered, in order.
fn reviewers(fixture: &Fixture) -> Vec<String> {
    fs::read_to_string(fixture.home.join("reviewers"))
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

/// The one belief the fake reviewer derived, with the call it cited.
fn cited_call(fixture: &Fixture) -> Vec<String> {
    let conn = store::connect(&fixture.config()).unwrap();
    conn.query_row(
        "SELECT e.session_id, e.call_id, x.status, x.excerpt FROM beliefs b
         JOIN belief_call_evidence e ON e.belief_id = b.id
         JOIN tool_call_excerpts x ON x.session_id = e.session_id AND x.call_id = e.call_id
         WHERE b.claim = 'The owned build needs its fixture database'",
        [],
        |row| (0..4).map(|i| row.get(i)).collect(),
    )
    .unwrap()
}

#[test]
fn codex_session_end_indexes_reviews_and_keeps_the_cited_output() {
    let fixture = Fixture::new("codex", false);
    let message = |i: usize| json!({"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":format!("prompt {i}")}]}});
    let command = |id: &str, script: &str, code: i64, output: &str| json!({"type":"event_msg","payload":{"type":"item_completed","item":{"type":"CommandExecution","id":id,"command":["/bin/bash","-lc",script],"exit_code":code,"aggregated_output":output}}});
    let mut rows = vec![
        json!({"type":"session_meta","payload":{"id":"owned-provider-thread","cwd":fixture.cwd}}),
    ];
    rows.extend((0..3).map(message));
    rows.push(command("exec-1", "make test", 2, "no such table: fixture"));
    rows.push(command("exec-2", "make db", 0, "created"));
    let raw = rows.iter().map(|row| format!("{row}\n")).collect::<String>();
    fs::write(&fixture.source, raw).unwrap();
    let input = json!({"hook_event_name":"SessionEnd","reason":"other","cwd":fixture.cwd,
        "session_id":"owned-provider-thread","transcript_path":fixture.source});
    let output = run_hook(&fixture, "codex", "session-end", &input);
    assert!(output.status.success() && output.stdout.is_empty(), "{output:?}");
    let stamp = fixture
        .root
        .join(".derived")
        .join(config::project_slug(&fixture.cwd))
        .join("owned-provider-thread.json");
    wait_for(&stamp, Duration::from_secs(8));
    assert_eq!(reviewers(&fixture), ["codex"]);
    let prompt = fs::read_to_string(fixture.home.join("prompt")).unwrap();
    assert!(prompt.contains("T: Bash: make test [#") && prompt.contains("E: Exit code 2: no such table"));
    let conn = store::connect(&fixture.config()).unwrap();
    let cited = cited_call(&fixture);
    assert_eq!(cited[0], "codex:owned-provider-thread");
    assert!(
        (cited[1] == "exec-1" && cited[3] == "no such table: fixture")
            || (cited[1] == "exec-2" && cited[3] == "created"),
        "{cited:?}"
    );
    assert_eq!(cited[2], "copied");
    // Codex's PostToolUse cannot report these outcomes; the session log can.
    let outcomes: Vec<(String, String, String)> = conn
        .prepare("SELECT source, call_id, outcome FROM tool_observations ORDER BY call_id")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    let want = [("exec-1", "failure"), ("exec-2", "success")]
        .map(|(id, outcome)| ("transcript".to_owned(), id.to_owned(), outcome.to_owned()));
    assert_eq!(outcomes, want);
}

/// A Codex session of the fixture's project, long enough to review.
fn codex_session(fixture: &Fixture) {
    let rows = std::iter::once(
        json!({"type":"session_meta","payload":{"id":"owned-provider-thread","cwd":fixture.cwd}}),
    )
    .chain((0..3).map(|i| json!({"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":format!("prompt {i}")}]}})))
    .map(|row| format!("{row}\n"))
    .collect::<String>();
    fs::write(&fixture.source, rows).unwrap();
}

#[test]
fn codex_alone_reviews_the_latest_session_and_backfills() {
    for args in [
        vec!["review", "--latest"],
        vec!["backfill", "--project", "repo"],
    ] {
        let fixture = Fixture::new("codex", false);
        codex_session(&fixture);
        let output = run_lore(&fixture, &args, "success", &[], "");
        assert!(output.status.success(), "{args:?} {output:?}");
        assert_eq!(reviewers(&fixture), ["codex"], "{args:?}");
        assert_eq!(fixture.pending()[0]["source_engine"], "codex");
    }
}

#[test]
fn codex_reviews_a_digest_larger_than_the_error_output_limit() {
    let fixture = Fixture::new("codex", false);
    let rows = std::iter::once(
        json!({"type":"session_meta","payload":{"id":"owned-provider-thread","cwd":fixture.cwd}}),
    )
    .chain((0..480).map(|i| json!({"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":format!("{i} {}", "long session text ".repeat(40))}]}})))
    .map(|row| format!("{row}\n"))
    .collect::<String>();
    fs::write(&fixture.source, rows).unwrap();
    let output = run_lore(&fixture, &["review", "--latest"], "success", &[], "");
    assert!(output.status.success(), "{output:?}");
    assert!(fs::metadata(fixture.home.join("prompt")).unwrap().len() > 256 * 1024);
    assert_eq!(fixture.pending().len(), 1);
}

#[test]
fn a_missing_cli_is_never_replaced_by_another_provider() {
    let fixture = Fixture::new("codex", false);
    codex_session(&fixture);
    let missing = [("LORE_CODEX_BIN", "/codex/is/not/installed")];
    let output = run_lore(&fixture, &["review", "--latest"], "success", &missing, "");
    assert!(!output.status.success());
    assert!(reviewers(&fixture).is_empty() && fixture.pending().is_empty());
    // The owner can still name one reviewer for everything.
    let chosen = [missing[0], ("LORE_REVIEWER", "antigravity")];
    let output = run_lore(&fixture, &["review", "--latest"], "success", &chosen, "");
    assert!(output.status.success(), "{output:?}");
    assert_eq!(reviewers(&fixture), ["agy"]);
}

#[test]
fn a_codex_answer_after_a_tool_call_is_discarded() {
    // A command, or a tool kind no Codex release has shipped yet: either way
    // the answer that follows it never reaches the store.
    for mode in ["codex_tool", "codex_new_tool"] {
        let fixture = Fixture::new("codex", false);
        codex_session(&fixture);
        let output = run_lore(&fixture, &["review", "--latest"], mode, &[], "");
        assert!(!output.status.success(), "{mode}: {output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("reached a tool"),
            "{mode}: {output:?}"
        );
        assert_eq!(reviewers(&fixture), ["codex"], "{mode}");
        assert!(fixture.pending().is_empty(), "{mode}");
    }
}

#[test]
fn a_retired_model_falls_back_to_the_cli_default_and_other_failures_do_not_retry() {
    for (mode, runs) in [("retired_model", 2), ("usage_limit", 1)] {
        let fixture = Fixture::new("codex", false);
        codex_session(&fixture);
        let output = run_lore(&fixture, &["review", "--latest"], mode, &[], "");
        assert_eq!(output.status.success(), mode == "retired_model", "{output:?}");
        assert_eq!(reviewers(&fixture).len(), runs, "{mode}");
    }
}

#[test]
fn codex_session_end_refuses_a_transcript_outside_codex() {
    let fixture = Fixture::new("codex", false);
    let outside = fixture.home.join("rollout.jsonl");
    fs::copy(&fixture.source, &outside).unwrap();
    let input = json!({"hook_event_name":"SessionEnd","cwd":fixture.cwd,
        "session_id":"owned-provider-thread","transcript_path":outside});
    let output = run_hook(&fixture, "codex", "session-end", &input);
    assert_eq!(output.stderr, b"lore-rs: unsafe_path\n");
    assert!(!fixture.home.join("ready").exists());
}

#[test]
fn antigravity_reviews_a_finished_conversation_once_when_the_next_one_starts() {
    let fixture = Fixture::new("claude", false);
    let sid = "5b200830-3bc3-4e5b-aa56-4e0649feaddb";
    let logs = fixture
        .home
        .join(".gemini/antigravity-cli/brain")
        .join(sid)
        .join(".system_generated/logs");
    fs::create_dir_all(&logs).unwrap();
    let path = logs.join("transcript.jsonl");
    let user = |step: usize| json!({"step_index":step,"type":"USER_INPUT","source":"USER_EXPLICIT","status":"DONE","created_at":"t","content":format!("<USER_REQUEST>\nprompt {step}\n</USER_REQUEST>")});
    let rows = [
        user(0),
        user(1),
        user(2),
        json!({"step_index":3,"type":"PLANNER_RESPONSE","source":"MODEL","status":"DONE","created_at":"t","tool_calls":[{"name":"run_command","args":{"CommandLine":"make test"}}]}),
        json!({"step_index":4,"type":"GENERIC","source":"MODEL","status":"ERROR","created_at":"t","content":"no such table: fixture","error":"exit status 2"}),
    ];
    fs::write(&path, rows.iter().map(|row| format!("{row}\n")).collect::<String>()).unwrap();
    let start = |id: &str| json!({"conversationId":id,"workspacePaths":[fixture.cwd]});
    let next = "11111111-3bc3-4e5b-aa56-4e0649feaddb";
    // Never indexed for this project, so nothing to review yet.
    assert!(run_hook(&fixture, "antigravity", "session-start", &start(next)).status.success());
    let mut stop = start(sid);
    stop["transcriptPath"] = json!(path);
    stop["fullyIdle"] = json!(true);
    let output = run_hook(&fixture, "antigravity", "stop", &stop);
    assert!(output.status.success() && output.stderr.is_empty(), "{output:?}");
    // Resuming the same conversation does not count as finishing it.
    run_hook(&fixture, "antigravity", "session-start", &start(sid));
    std::thread::sleep(Duration::from_millis(300));
    assert!(!fixture.home.join("ready").exists());
    let output = run_hook(&fixture, "antigravity", "session-start", &start(next));
    assert!(output.status.success() && output.stderr.is_empty(), "{output:?}");
    let stamp = fixture
        .root
        .join(".derived")
        .join(config::project_slug(&fixture.cwd))
        .join(format!("{sid}.json"));
    wait_for(&stamp, Duration::from_secs(8));
    let prompt = fs::read_to_string(fixture.home.join("prompt")).unwrap();
    assert!(
        prompt.contains("U: prompt 0\nU: prompt 1")
            && prompt.contains("T: run_command: make test [#")
            && prompt.contains("E: no such table: fixture")
    );
    assert_eq!(cited_call(&fixture), [sid, "step-4", "copied", "no such table: fixture"]);
    assert_eq!(reviewers(&fixture), ["agy"]);
    // The review's own conversation is gone, and only that one.
    let brain = fixture.home.join(".gemini/antigravity-cli/brain");
    let forgotten = fs::read_to_string(fixture.home.join("forgotten")).unwrap();
    assert!(forgotten.contains("0f6f0f0e-1f5b-4f0f-8d5e-1d2c3b4a5968"));
    assert!(!brain.join("0f6f0f0e-1f5b-4f0f-8d5e-1d2c3b4a5968").exists() && path.exists());
    run_hook(&fixture, "antigravity", "session-start", &start(next));
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(fixture.calls().len(), 1, "an unchanged conversation is reviewed once");
}

#[test]
fn codex_native_worker_proves_provider_source_and_keeps_raw_tools() {
    let fixture = Fixture::new("codex", false);
    let mut worker = fixture.spawn("codex", "success");
    worker.observe_provider(&fixture.home);
    assert!(worker.finish(Duration::from_secs(5)).unwrap().success());
    assert!(worker.stderr().is_empty());
    let items = fixture.pending();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["source_engine"], "codex");
    assert_eq!(items[0]["writer"], "derived");
    assert_eq!(items[0]["session_id"], "owned-session");
    fixture.assert_not_curated();
    let prompt = fs::read_to_string(fixture.home.join("prompt")).unwrap();
    assert!(
        prompt.contains("T: exec_command:")
            && prompt.contains("owned codex tool")
            && prompt.contains("E: owned tool error")
    );
}
#[test]
fn codex_invalid_source_proof_or_identity_never_launches_provider() {
    for invalid in ["proof", "thread", "cwd"] {
        let mut fixture = Fixture::new("codex", false);
        match invalid {
            "proof" => fixture.request["expected_source"]["sha256"] = json!("0".repeat(64)),
            "thread" => fixture.request["provider_thread"] = json!("other-thread"),
            _ => fixture.request["cwd"] = json!(fixture.home.join("other-repo")),
        };
        let mut worker = fixture.spawn("codex", "success");
        assert!(!worker.finish(Duration::from_secs(3)).unwrap().success());
        assert!(!fixture.home.join("ready").exists());
        assert!(fixture.pending().is_empty());
        fixture.assert_not_curated();
        assert_eq!(
            worker.stderr(),
            if invalid == "proof" {
                "lore-rs: review_changed\n"
            } else {
                "lore-rs: untrusted_write\n"
            }
        );
    }
}
#[test]
fn changed_source_after_provider_cannot_stage_any_review_result() {
    let fixture = Fixture::new("codex", false);
    let mut worker = fixture.spawn("codex", "changed_source");
    worker.observe_provider(&fixture.home);
    assert!(!worker.finish(Duration::from_secs(3)).unwrap().success());
    assert_eq!(worker.stderr(), "lore-rs: review_changed\n");
    assert!(fixture.pending().is_empty());
    fixture.assert_not_curated();
}
#[test]
fn provider_output_overflow_and_failure_return_fixed_errors_without_effects() {
    for mode in ["oversize", "error"] {
        let fixture = Fixture::new("claude", false);
        let mut worker = fixture.spawn("claude", mode);
        worker.observe_provider(&fixture.home);
        assert!(!worker.finish(Duration::from_secs(3)).unwrap().success());
        assert_eq!(
            worker.stderr(),
            if mode == "oversize" {
                "lore-rs: output_too_large\n"
            } else {
                "lore-rs: operation_failed\n"
            }
        );
        assert!(worker.stdout().is_empty());
        assert!(fixture.pending().is_empty());
        fixture.assert_not_curated();
    }
}
#[test]
fn outer_owned_deadline_cancels_provider_blocked_on_prompt_stdin() {
    let fixture = Fixture::new("claude", true);
    let mut worker = fixture.spawn("claude", "blocked_stdin");
    worker.observe_provider(&fixture.home);
    let started = Instant::now();
    assert!(worker.finish(Duration::from_millis(200)).is_none());
    assert!(started.elapsed() < Duration::from_secs(3));
    assert!(fixture.pending().is_empty());
    fixture.assert_not_curated();
}

#[test]
fn automatic_native_dream_merges_verified_pair_and_stages_promotions_for_review() {
    for engine in ["claude", "codex"] {
        let fixture = Fixture::new(engine, false);
        let pair = fixture.seed_pair();
        let mut worker = fixture.spawn(engine, "dream_success");
        worker.observe_role(&fixture.home, "deriver");
        worker.observe_role(&fixture.home, "dreamer");
        assert!(worker.finish(Duration::from_secs(5)).unwrap().success());
        assert!(worker.stderr().is_empty() && worker.stdout().is_empty());
        let calls = fixture.calls();
        assert_eq!(calls.len(), 2);
        assert_eq!(
            calls
                .iter()
                .map(|call| call["role"].as_str().unwrap())
                .collect::<Vec<_>>(),
            ["deriver", "dreamer"]
        );
        for call in calls {
            assert_eq!(
                call["argv"],
                json!([
                    "--bare",
                    "-p",
                    "--no-session-persistence",
                    "--model",
                    "owned-model",
                    "--tools",
                    "",
                    "--strict-mcp-config",
                    "--mcp-config",
                    r#"{"mcpServers":{}}"#
                ])
            );
        }
        let cfg = fixture.config();
        let conn = store::connect(&cfg).unwrap();
        let(merged,writer,via,source):(i64,String,String,String)=conn.query_row("SELECT id,writer,via,source_engine FROM beliefs WHERE claim='Native parser validates owned file boundaries' AND status='active'",[],|row|Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?))).unwrap();
        assert_eq!(
            (writer.as_str(), via.as_str(), source.as_str()),
            ("derived", "dream", engine)
        );
        for id in pair {
            let (status, by): (String, i64) = conn
                .query_row(
                    "SELECT status,superseded_by FROM beliefs WHERE id=?",
                    [id],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .unwrap();
            assert_eq!(status, "superseded");
            assert_eq!(by, merged);
        }
        let outcome: (String, String, String) = conn
            .query_row(
                "SELECT event,source,agent FROM belief_outcomes WHERE belief_id=?",
                [merged],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap();
        assert_eq!(
            outcome,
            ("confirmed".into(), "dream".into(), "doxa-dreamer".into())
        );
        let count:i64=conn.query_row("SELECT count(*) FROM belief_evidence WHERE belief_id=? AND session_id='seed-session' AND source_engine='codex'",[merged],|row|row.get(0)).unwrap();
        assert_eq!(count, 2);
        let derived:(String,String)=conn.query_row("SELECT b.writer,e.session_id FROM beliefs b JOIN belief_evidence e ON b.id=e.belief_id WHERE b.claim='Retain reviewer lifecycle process handles' AND b.status='active'",[],|row|Ok((row.get(0)?,row.get(1)?))).unwrap();
        assert_eq!(derived, ("derived".into(), "owned-session".into()));
        drop(conn);
        let items = fixture.pending();
        assert_eq!(items.len(), 2);
        let promotion = items
            .iter()
            .find(|item| item["derived_by"] == "doxa-dreamer")
            .unwrap();
        assert_eq!(promotion["writer"], "derived");
        assert_eq!(promotion["source_engine"], engine);
        assert_eq!(promotion["session_id"], "dream");
        assert_eq!(
            promotion["text"],
            "Native reconciliation keeps curated memory reviewed"
        );
        let review = items
            .iter()
            .find(|item| item["derived_by"] == "doxa-deriver")
            .unwrap();
        assert_eq!(review["source_engine"], engine);
        fixture.assert_not_curated();
    }
}
#[test]
fn native_review_oauth_retry_keeps_both_roles_out_of_session_history() {
    let fixture = Fixture::new("codex", false);
    fixture.seed_pair();
    let mut worker = fixture.spawn("codex", "dream_auth_retry");
    worker.observe_role(&fixture.home, "deriver");
    worker.observe_role(&fixture.home, "dreamer");
    assert!(worker.finish(Duration::from_secs(5)).unwrap().success());
    assert!(worker.stderr().is_empty() && worker.stdout().is_empty());
    let calls = fixture.calls();
    assert_eq!(calls.len(), 4);
    assert_eq!(
        calls.iter().map(|call| call["role"].as_str().unwrap()).collect::<Vec<_>>(),
        ["deriver", "deriver", "dreamer", "dreamer"]
    );
    for (index, call) in calls.iter().enumerate() {
        let args = call["argv"].as_array().unwrap();
        assert_eq!(args.contains(&json!("--bare")), index % 2 == 0);
        assert!(args.contains(&json!("--no-session-persistence")));
    }
    assert_eq!(fixture.pending().len(), 2);
    fixture.assert_not_curated();
}
#[test]
fn failed_automatic_dream_preserves_landed_review_and_reports_no_safe_retry() {
    let fixture = Fixture::new("claude", false);
    let pair = fixture.seed_pair();
    let mut worker = fixture.spawn("claude", "dream_failure");
    worker.observe_role(&fixture.home, "deriver");
    worker.observe_role(&fixture.home, "dreamer");
    assert!(!worker.finish(Duration::from_secs(5)).unwrap().success());
    assert_eq!(worker.stderr(), "lore-rs: may_have_applied\n");
    assert!(worker.stdout().is_empty());
    let calls = fixture.calls();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[1]["role"], "dreamer");
    let cfg = fixture.config();
    let conn = store::connect(&cfg).unwrap();
    let landed:(String,String)=conn.query_row("SELECT writer,source_engine FROM beliefs WHERE claim='Retain reviewer lifecycle process handles' AND status='active'",[],|row|Ok((row.get(0)?,row.get(1)?))).unwrap();
    assert_eq!(landed, ("derived".into(), "claude".into()));
    for id in pair {
        assert_eq!(
            conn.query_row("SELECT status FROM beliefs WHERE id=?", [id], |row| row
                .get::<_, String>(
                0
            ))
            .unwrap(),
            "active"
        );
    }
    assert_eq!(
        conn.query_row("SELECT count(*) FROM belief_outcomes", [], |row| row
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
    drop(conn);
    let items = fixture.pending();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["derived_by"], "doxa-deriver");
    assert_eq!(items[0]["source_engine"], "claude");
    fixture.assert_not_curated();
}

#[test]
fn a_failed_dream_does_not_make_the_next_review_read_the_same_messages_again() {
    let fixture = Fixture::new("claude", false);
    fixture.seed_pair();
    let provider = fixture.home.join("bin/provider");
    let env = [
        ("LORE_CLAUDE_BIN", provider.to_str().unwrap()),
        ("LORE_DERIVER_MODEL", "owned-model"),
        ("LORE_DREAMER_MODEL", "owned-model"),
        ("LORE_DEFER_DREAM", "0"),
    ];
    let transcript = fixture.source.to_str().unwrap();
    let args = ["review", "--transcript", transcript, "--incremental"];
    let first = run_lore(&fixture, &args, "dream_failure", &env, "");
    assert!(first.status.success(), "{first:?}");
    let told: Value = serde_json::from_slice(&first.stdout).unwrap();
    assert!(told["dream"]["error"].is_string(), "{told}");
    assert!(String::from_utf8_lossy(&first.stderr).contains("dream"), "{first:?}");
    let again = run_lore(&fixture, &args, "dream_success", &env, "");
    let told: Value = serde_json::from_slice(&again.stdout).unwrap();
    assert_eq!(told["reason"], "no_new_messages", "{told}");
    let roles = fixture.calls().iter().map(|call| call["role"].clone()).collect::<Vec<_>>();
    assert_eq!(roles, ["deriver", "dreamer"]);
}

#[test]
fn persisted_worker_provider_and_model_preferences() {
    let fixture = Fixture::new("claude", false);
    let mut worker = fixture.spawn("claude", "persisted_preferences");
    worker.observe_provider(&fixture.home);
    assert!(worker.finish(Duration::from_secs(5)).unwrap().success());
    assert!(worker.stderr().is_empty());
    assert_eq!(fixture.pending().len(), 1);
    fixture.assert_not_curated();
}

#[test]
fn persisted_disabled_worker_refuses_without_provider_invocation() {
    for mode in ["persisted_disabled_review", "persisted_skip"] {
        let fixture = Fixture::new("claude", false);
        let mut worker = fixture.spawn("claude", mode);
        assert!(!worker.finish(Duration::from_secs(5)).unwrap().success());
        assert_eq!(worker.stderr(), "lore-rs: untrusted_write\n");
        assert!(!fixture.home.join("ready").exists());
        assert!(!fixture.home.join("calls").exists());
        assert!(!fixture.home.join("prompt").exists());
        assert!(fixture.pending().is_empty());
        fixture.assert_not_curated();
    }
}

#[test]
fn native_review_attaches_local_diagnostic_trace_without_expanding_provider_digest() {
    let fixture=Fixture::new("claude",false);
    let mut source=fs::read_to_string(&fixture.source).unwrap();
    source.push_str(&format!("{}\n",json!({"type":"assistant","message":{"content":[{"type":"tool_use","id":"owned-call","name":"Bash","input":{"command":"cargo test"}}]}})));
    source.push_str(&format!("{}\n",json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"owned-call","content":"successful observation only in diagnostic trace","is_error":false}]}})));
    files::atomic_write(&fixture.source,source.as_bytes()).unwrap();
    let mut worker=fixture.spawn("claude","diagnostic");
    worker.observe_provider(&fixture.home);
    assert!(worker.finish(Duration::from_secs(5)).unwrap().success(),"{}",worker.stderr());
    let items=fixture.pending(); assert_eq!(items.len(),1);
    let hash=items[0]["diagnostic_trace_sha256"].as_str().unwrap();
    let trace=lore_core::diagnostics::show(&fixture.config(),&json!({"sha256":hash})).unwrap();
    assert!(trace["events"].as_array().unwrap().iter().any(|e|e["content"]=="successful observation only in diagnostic trace"));
    assert!(!fs::read_to_string(fixture.home.join("prompt")).unwrap().contains("successful observation only"));
    let cfg=fixture.config(); let pid=pending::ids(&cfg).unwrap().remove(0);
    let reviewed=pending::review(&cfg,&json!({"cwd":fixture.cwd,"pid":pid})).unwrap();
    assert!(reviewed["raw"].as_str().unwrap().contains(hash));
    fixture.assert_not_curated();
}

#[test]
fn reviews_from_hooks_count_each_skill_use_once_and_capture_traces() {
    let fixture = Fixture::new("claude", false);
    let skill = fixture.home.join("skills/fixture/SKILL.md");
    files::atomic_write(&skill, b"---\nname: fixture\ndescription: owned (lore-learned)\n---\nRun it.\n").unwrap();
    let append = |rows: &[Value]| {
        let mut source = fs::read_to_string(&fixture.source).unwrap();
        rows.iter().for_each(|row| source.push_str(&format!("{row}\n")));
        fs::write(&fixture.source, source).unwrap();
    };
    let used = json!({"type":"assistant","message":{"content":[{"type":"tool_use","id":"owned-call","name":"Skill","input":{"skill":"fixture"}}]}});
    let asked = |text: &str| json!({"type":"user","message":{"content":text}});
    let provider = fixture.home.join("bin/provider");
    let env = [
        ("LORE_CLAUDE_BIN", provider.to_str().unwrap()),
        ("LORE_DERIVER_MODEL", "owned-model"),
        ("LORE_DIAGNOSTIC_TRACES", "1"),
    ];
    let transcript = fixture.source.to_str().unwrap();
    let review = |mode: &str, more: &[&str]| {
        let args = [&["review", "--transcript", transcript], more].concat();
        run_lore(&fixture, &args, mode, &env, "").status.success()
    };
    let uses = || skills::load_usage(&fixture.config()).unwrap()["fixture"]["uses"].as_u64();
    append(&[used.clone()]);
    // A review that failed is repeated, and counts then.
    assert!(!review("error", &["--incremental"]));
    assert_eq!(uses(), None);
    assert!(review("diagnostic", &["--incremental"]));
    assert_eq!(uses(), Some(1));
    let hash = fixture.pending()[0]["diagnostic_trace_sha256"].clone();
    let trace = lore_core::diagnostics::show(&fixture.config(), &json!({"sha256":hash})).unwrap();
    assert!(trace["events"].to_string().contains("owned-call"), "{trace}");
    append(&[asked("more"), used]);
    assert!(review("diagnostic", &["--incremental"]));
    assert_eq!(uses(), Some(2));
    assert!(review("diagnostic", &["--incremental"]) && review("diagnostic", &[]) && review("diagnostic", &["--full"]));
    assert_eq!(uses(), Some(2), "reading a session again is no further use");
    // Half a line, as a session leaves it that is still writing.
    let mut whole = fs::read_to_string(&fixture.source).unwrap();
    whole.push_str(&format!("{}\n{{\"type\":\"assi", asked("and more")));
    fs::write(&fixture.source, whole).unwrap();
    assert!(review("diagnostic", &["--incremental"]));
    // A damaged line has no trace, and the review still takes place.
    let mut damaged = fs::read_to_string(&fixture.source).unwrap();
    damaged.push_str(&format!("\n{}\n", asked("after the damage")));
    fs::write(&fixture.source, damaged).unwrap();
    let args = ["review", "--transcript", transcript, "--incremental"];
    let output = run_lore(&fixture, &args, "diagnostic", &env, "");
    assert!(output.status.success(), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("without a diagnostic trace"), "{output:?}");
}

/// An oh-my-pi session with a failed and a successful call, LORE's own
/// injected snapshot and a message omp wrote itself.
fn omp_session(fixture: &Fixture) -> String {
    let user = |id: &str, text: &str| omp_entry(id, json!({"role":"user","content":[{"type":"text","text":text}]}));
    let call = |id: &str, command: &str| json!({"role":"assistant","content":[
        {"type":"thinking","thinking":"owned thinking"},
        {"type":"toolCall","id":id,"name":"bash","arguments":{"command":command}}],"stopReason":"toolUse"});
    let result = |id: &str, text: &str, failed: bool| json!({"role":"toolResult","toolCallId":id,"toolName":"bash",
        "content":[{"type":"text","text":text}],"isError":failed,"details":{"exitCode":if failed {2} else {0}}});
    let rows = [
        serde_json::from_str(&omp_title("")).unwrap(),
        json!({"type":"session","version":3,"id":OMP_SESSION,"timestamp":"2026-12-14T01:00:00.000Z","cwd":fixture.cwd}),
        json!({"type":"custom_message","customType":"lore","content":"owned injected snapshot","display":false,"id":"c0","parentId":null,"timestamp":"t"}),
        user("u0", "prompt 0"),
        user("u1", "prompt 1"),
        omp_entry("a0", call("toolu_owned|fc_1", "make test")),
        omp_entry("r0", result("toolu_owned|fc_1", "no such table: fixture", true)),
        omp_entry("a1", call("call-2", "make db")),
        omp_entry("r1", result("call-2", "created", false)),
        omp_entry("s0", json!({"role":"user","synthetic":true,"content":"owned synthetic continue"})),
        user("u2", "prompt 2"),
        omp_entry("a2", json!({"role":"assistant","content":[{"type":"text","text":"owned answer"}],"stopReason":"stop"})),
    ];
    let raw = rows.iter().map(|row| format!("{row}\n")).collect::<String>();
    fs::write(&fixture.source, &raw).unwrap();
    raw
}

fn omp_end(fixture: &Fixture, transcript: &Path) -> std::process::Output {
    let input = json!({"cwd":fixture.cwd,"session_id":OMP_SESSION,"transcript_path":transcript});
    run_hook(fixture, "omp", "session-end", &input)
}

fn omp_stamp(fixture: &Fixture) -> PathBuf {
    fixture
        .root
        .join(".derived")
        .join(config::project_slug(&fixture.cwd))
        .join(format!("{OMP_SESSION}.json"))
}

#[test]
fn omp_session_end_indexes_reviews_and_keeps_the_cited_output() {
    let fixture = Fixture::new("omp", false);
    omp_session(&fixture);
    let output = omp_end(&fixture, &fixture.source);
    assert!(output.status.success() && output.stdout.is_empty(), "{output:?}");
    wait_for(&omp_stamp(&fixture), Duration::from_secs(8));
    assert_eq!(reviewers(&fixture), ["omp"]);
    let argv = &fixture.calls()[0]["argv"];
    assert!(argv.to_string().contains(r#""--model","owned-model""#), "{argv}");
    let prompt = fs::read_to_string(fixture.home.join("prompt")).unwrap();
    assert!(
        prompt.contains("U: prompt 0\nU: prompt 1")
            && prompt.contains("T: bash: make test [#")
            && prompt.contains("E: no such table: fixture")
            && prompt.contains("T: bash: make db [#")
            && prompt.contains("A: owned answer"),
        "{prompt}"
    );
    assert!(!prompt.contains("owned injected snapshot") && !prompt.contains("owned synthetic"));
    // The `|` in the provider's id is stored as its hash, in the index and
    // in the evidence alike.
    let cited = cited_call(&fixture);
    assert_eq!(cited[0], OMP_SESSION);
    assert!(
        (cited[1].starts_with("omp-") && cited[3] == "no such table: fixture")
            || (cited[1] == "call-2" && cited[3] == "created"),
        "{cited:?}"
    );
    assert_eq!(cited[2], "copied");
    let conn = store::connect(&fixture.config()).unwrap();
    let outcomes: Vec<(String, String, String)> = conn
        .prepare("SELECT engine, source, outcome FROM tool_observations ORDER BY outcome")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    let want = ["failure", "success"].map(|outcome| ("omp".to_owned(), "transcript".to_owned(), outcome.to_owned()));
    assert_eq!(outcomes, want);
    fixture.assert_not_curated();
}

#[test]
fn omp_alone_reviews_the_latest_session_and_backfills() {
    for args in [
        vec!["review", "--latest"],
        vec!["backfill", "--project", "repo"],
    ] {
        let fixture = Fixture::new("omp", false);
        let output = run_lore(&fixture, &args, "success", &[("LORE_CODEX_BIN", "/codex/is/not/installed")], "");
        assert!(output.status.success(), "{args:?} {output:?}");
        assert_eq!(reviewers(&fixture), ["omp"], "{args:?}");
        assert_eq!(fixture.pending()[0]["source_engine"], "omp");
    }
}

#[test]
fn omp_reviews_a_retitled_session_from_where_the_last_review_ended() {
    let fixture = Fixture::new("omp", false);
    let raw = omp_session(&fixture);
    assert!(omp_end(&fixture, &fixture.source).status.success());
    let stamp = omp_stamp(&fixture);
    wait_for(&stamp, Duration::from_secs(8));
    let first = fs::read(&stamp).unwrap();
    // omp rewrites its title slot in place, then the session goes on.
    let (slot, body) = raw.split_once('\n').unwrap();
    let title = omp_title("Owned retitled session");
    assert_eq!(title.len(), slot.len());
    let next = [
        omp_entry("u3", json!({"role":"user","content":[{"type":"text","text":"prompt 3"}]})),
        omp_entry("a3", json!({"role":"assistant","content":[{"type":"toolCall","id":"call-3","name":"bash","arguments":{"command":"make check"}}]})),
        omp_entry("r3", json!({"role":"toolResult","toolCallId":"call-3","toolName":"bash","content":[{"type":"text","text":"passed"}],"isError":false})),
    ]
    .map(|row| format!("{row}\n"))
    .concat();
    fs::write(&fixture.source, format!("{title}\n{body}{next}")).unwrap();
    assert!(omp_end(&fixture, &fixture.source).status.success());
    let deadline = Instant::now() + Duration::from_secs(8);
    while fs::read(&stamp).unwrap() == first {
        assert!(Instant::now() < deadline, "the second review never finished");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(fixture.calls().len(), 2);
    let prompt = fs::read_to_string(fixture.home.join("prompt")).unwrap();
    assert!(prompt.contains("U: prompt 3") && prompt.contains("T: bash: make check [#"), "{prompt}");
    assert!(!prompt.contains("U: prompt 0") && !prompt.contains("make test"), "{prompt}");
}

#[test]
fn an_omp_answer_after_a_tool_is_discarded() {
    for mode in ["omp_tool", "omp_server_tool"] {
        let fixture = Fixture::new("omp", false);
        let output = run_lore(&fixture, &["review", "--latest"], mode, &[], "");
        assert!(!output.status.success(), "{mode}: {output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("reached a tool"),
            "{mode}: {output:?}"
        );
        assert_eq!(reviewers(&fixture), ["omp"], "{mode}");
        assert!(fixture.pending().is_empty(), "{mode}");
    }
}

#[test]
fn omp_uses_its_own_default_model_and_retries_only_a_refused_one() {
    for (mode, runs) in [("retired_model", 2), ("usage_limit", 1)] {
        let fixture = Fixture::new("omp", false);
        let output = run_lore(&fixture, &["review", "--latest"], mode, &[], "");
        assert_eq!(output.status.success(), mode == "retired_model", "{output:?}");
        assert_eq!(reviewers(&fixture).len(), runs, "{mode}");
    }
    // Without LORE_OMP_MODEL the review runs on the model omp is set up with.
    let fixture = Fixture::new("omp", false);
    let output = run_lore(&fixture, &["review", "--latest"], "success", &[("LORE_OMP_MODEL", "")], "");
    assert!(output.status.success(), "{output:?}");
    assert!(!fixture.calls()[0]["argv"].to_string().contains("--model"));
}

#[test]
fn omp_session_end_refuses_a_transcript_outside_its_sessions() {
    let fixture = Fixture::new("omp", false);
    omp_session(&fixture);
    // A file elsewhere, and a Task subagent's session inside its parent's folder.
    let subagent = fixture.source.with_extension("").join("0-Task.jsonl");
    fs::create_dir_all(subagent.parent().unwrap()).unwrap();
    for outside in [fixture.home.join("session.jsonl"), subagent] {
        fs::copy(&fixture.source, &outside).unwrap();
        let output = omp_end(&fixture, &outside);
        assert_eq!(output.stderr, b"lore-rs: unsafe_path\n", "{outside:?}");
    }
    // A session that names another id is refused by the review itself.
    let input = json!({"cwd":fixture.cwd,"session_id":"another-session","transcript_path":fixture.source});
    assert!(run_hook(&fixture, "omp", "session-end", &input).status.success());
    std::thread::sleep(Duration::from_millis(500));
    assert!(!fixture.home.join("ready").exists());
    assert!(fixture.pending().is_empty());
}

#[test]
fn omp_review_hooks_honour_their_switches_and_skip_lore_s_own_sessions() {
    let fixture = Fixture::new("omp", false);
    let raw = omp_session(&fixture);
    let hook = |event: &str, input: &Value, env: &[(&str, &str)]| {
        let args = ["hook", "--engine", "omp", "--event", event];
        let output = run_lore(&fixture, &args, "success", env, &input.to_string());
        assert!(output.status.success() && output.stderr.is_empty(), "{event} {env:?}: {output:?}");
    };
    let input = json!({"cwd":fixture.cwd,"session_id":OMP_SESSION,"transcript_path":fixture.source});
    for (event, switch) in [
        ("pre-compact", "LORE_SKIP"),
        ("session-end", "LORE_SKIP"),
        ("pre-compact", "LORE_DISABLE_REVIEW"),
        ("session-end", "LORE_DISABLE_REVIEW"),
        ("pre-compact", "LORE_DISABLE_PRECOMPACT"),
    ] {
        hook(event, &input, &[(switch, "1")]);
    }
    // A session that runs inside the store is one of LORE's own.
    let own = fixture.root.join(".reviewer/omp");
    fs::create_dir_all(&own).unwrap();
    let id = "01a27236-0000-7000-8000-000000000000";
    let path = fixture.source.with_file_name(format!("2026-12-14T02-00-00-000Z_{id}.jsonl"));
    let cwd = serde_json::to_string(&fixture.cwd).unwrap();
    let inside = serde_json::to_string(&own).unwrap();
    fs::write(&path, raw.replace(OMP_SESSION, id).replace(&cwd, &inside)).unwrap();
    for event in ["pre-compact", "session-end"] {
        hook(event, &json!({"cwd":own,"session_id":id,"transcript_path":path}), &[]);
    }
    std::thread::sleep(Duration::from_millis(800));
    assert!(reviewers(&fixture).is_empty() && !fixture.home.join("ready").exists());
    assert!(!fixture.root.join(".derived").exists());
    // The same hook without a switch reviews.
    hook("pre-compact", &input, &[]);
    wait_for(&omp_stamp(&fixture), Duration::from_secs(8));
    assert_eq!(reviewers(&fixture), ["omp"]);
}
