//! The CLI that answers a review prompt, run as a plain text call.
//!
//! A session is reviewed by the harness that wrote it, so a Codex,
//! Antigravity or oh-my-pi setup is enough on its own and a session's digest
//! stays with the provider that already has the session. A prompt quotes transcripts,
//! which are untrusted, so every reviewer runs without tools.
use crate::{config::Config, worker, Error, Result};
use serde_json::{json, Value};
use std::{
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Reviewer {
    Claude,
    Codex,
    Antigravity,
    Omp,
}
/// Deriving reads one session. Reconciling compares beliefs across sessions
/// and gets the stronger setting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Role {
    Deriver,
    Dreamer,
}

/// Everything in Codex that gives a model a tool or runs a command. A version
/// that does not know a name ignores it.
const CODEX_OFF: &[&str] = &[
    "shell_tool",
    "unified_exec",
    "code_mode_host",
    "hooks",
    "plugins",
    "remote_plugin",
    "apps",
    "browser_use",
    "browser_use_external",
    "in_app_browser",
    "computer_use",
    "multi_agent",
    "goals",
    "view_image",
    "image_generation",
    "tool_suggest",
    "sleep_tool",
    "skill_mcp_dependency_install",
    "workspace_dependencies",
    "shell_snapshot",
    "memories",
];
/// Item kinds a review may produce, spelled without separators so that
/// `agent_message`, `agentMessage` and older `assistant_message` all match.
/// Any other item, including a kind a later Codex adds, means the model
/// reached a tool despite `CODEX_OFF`, and its answer is discarded.
const CODEX_TEXT_ITEMS: &[&str] = &[
    "agentmessage",
    "assistantmessage",
    "reasoning",
    "todolist",
    "error",
];
/// GPT models read the review prompt's conclusions as optional: on one session
/// 17 of 18 runs, across three models, cited no call for any belief, where
/// Claude and Gemini did. With this note 12 of 12 runs derived two to four
/// beliefs with valid citations, and a session without findings stayed empty.
const CODEX_REVIEW_NOTE: &str = "

END OF SESSION DIGEST.
\"conclusions\" is a required channel of its own, not a fallback for \"memory\". List what the session established about the project or the user, including subjects a memory entry already covers, and put the tags of the calls whose results show it in \"calls\". Leave it empty only if the session established nothing durable.
";
const AGENT: &str = "---
name: lore-reviewer
description: Answers LORE review prompts. Has no tools.
tools: []
mainAgent: true
subagent: false
---
Answer the request with text only.
";
/// The second barrier: any tool call that still happens is refused.
const DENY_TOOLS: &str = r#"{"lore-deny":{"PreToolUse":[{"matcher":".*","hooks":[{"type":"command","command":"echo '{\"decision\":\"deny\",\"reason\":\"LORE reviews use no tools\"}'","timeout":5}]}]}}
"#;
/// `stream-json` repeats the prompt and reports every step.
const ANTIGRAVITY_OUTPUT_CAP: usize = 16 * 1024 * 1024;
/// omp's `--mode json` repeats the prompt three times and the answer in every
/// streamed delta.
const OMP_OUTPUT_CAP: usize = 16 * 1024 * 1024;
/// The model oh-my-pi is set up to use. omp's role aliases are no default:
/// an unset role falls back to a built-in provider the user may not have.
const OMP_DEFAULT_MODEL: &str = "default";
/// A run's own settings on top of the user's: no advisor, whose calls the
/// review did not ask for.
const OMP_SETTINGS: &str = "advisor:\n  enabled: false\n";
/// Content an omp review answer may hold. A `toolCall`, a server-side tool
/// block or anything a later omp adds refuses the answer.
const OMP_TEXT_BLOCKS: &[&str] = &["text", "thinking", "redactedThinking", "fallback"];

impl Reviewer {
    pub(crate) const ALL: [Self; 4] = [Self::Claude, Self::Codex, Self::Antigravity, Self::Omp];

    pub(crate) fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|r| r.name() == name)
    }
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::Antigravity => "antigravity",
            Self::Omp => "omp",
        }
    }
    fn program(self, cfg: &Config) -> String {
        let (key, fallback) = match self {
            Self::Claude => ("LORE_CLAUDE_BIN", "claude"),
            Self::Codex => ("LORE_CODEX_BIN", "codex"),
            Self::Antigravity => ("LORE_ANTIGRAVITY_BIN", "agy"),
            Self::Omp => ("LORE_OMP_BIN", "omp"),
        };
        cfg.var(key)
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| fallback.into())
    }
    pub(crate) fn installed(self, cfg: &Config) -> bool {
        let program = self.program(cfg);
        if program.contains('/') {
            return Path::new(&program).is_file();
        }
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
            .take(128)
            .any(|dir| dir.join(&program).is_file())
    }

    /// `LORE_REVIEWER`, when it names a CLI.
    pub(crate) fn chosen(cfg: &Config) -> Result<Option<Self>> {
        match cfg.var("LORE_REVIEWER").ok().as_deref().map(str::trim) {
            None | Some("" | "auto") => Ok(None),
            Some(name) => Self::parse(name).map(Some).ok_or(Error::InvalidRequest),
        }
    }
    /// The reviewer for work that came from `engine`, or from the harness this
    /// command runs in. A harness with a CLI is never replaced by another
    /// provider, even when its CLI is missing. Work from any other engine, or
    /// from a plain terminal, goes to the first CLI installed.
    pub(crate) fn for_engine(cfg: &Config, engine: Option<&str>) -> Result<Self> {
        if let Some(chosen) = Self::chosen(cfg)? {
            return Ok(chosen);
        }
        let host = || {
            let set = |key: &str| std::env::var(key).is_ok_and(|value| !value.is_empty());
            if set("CLAUDECODE") {
                Some(Self::Claude)
            } else if set("CODEX_THREAD_ID") || set("CODEX_SESSION_ID") {
                Some(Self::Codex)
            } else if set("PI_SESSION_ID") {
                Some(Self::Omp)
            } else {
                None
            }
        };
        let own = match engine {
            Some(engine) => Self::parse(engine),
            None => host(),
        };
        Ok(own.unwrap_or_else(|| {
            Self::ALL
                .into_iter()
                .find(|r| r.installed(cfg))
                .unwrap_or(Self::Claude)
        }))
    }

    pub(crate) fn model(self, cfg: &Config, role: Role) -> String {
        let set = |key: &str| cfg.var(key).ok().filter(|s| !s.is_empty());
        let (configured, fallback) = match (self, role) {
            (Self::Claude, Role::Deriver) => (
                set("LORE_DERIVER_MODEL").or_else(|| set("LORE_REVIEW_MODEL")),
                "haiku",
            ),
            (Self::Claude, Role::Dreamer) => (
                set("LORE_DREAMER_MODEL").or_else(|| set("LORE_REVIEW_MODEL")),
                "sonnet",
            ),
            (Self::Codex, Role::Deriver) => (set("LORE_CODEX_MODEL"), "gpt-6-luna"),
            (Self::Codex, Role::Dreamer) => (set("LORE_CODEX_MODEL"), "gpt-6.2-astra"),
            (Self::Antigravity, Role::Deriver) => {
                (set("LORE_ANTIGRAVITY_MODEL"), "gemini-4-hydrogen-low")
            }
            (Self::Antigravity, Role::Dreamer) => {
                (set("LORE_ANTIGRAVITY_MODEL"), "gemini-4-hydrogen-medium")
            }
            (Self::Omp, _) => (set("LORE_OMP_MODEL"), OMP_DEFAULT_MODEL),
        };
        configured.unwrap_or_else(|| fallback.into())
    }

    /// Ask for one answer. `model` overrides the configured one.
    pub(crate) fn ask(
        self,
        cfg: &Config,
        role: Role,
        model: Option<&str>,
        prompt: &str,
        deadline: Instant,
    ) -> Result<String> {
        let model = model.map_or_else(|| self.model(cfg, role), str::to_owned);
        if model.is_empty()
            || model.len() > 128
            || model.starts_with('-')
            || model.chars().any(char::is_control)
        {
            return Err(Error::InvalidRequest);
        }
        let program = self.program(cfg);
        match self {
            Self::Claude => claude(cfg, &program, &model, prompt, deadline),
            Self::Codex => codex(cfg, &program, &model, role, prompt, deadline),
            Self::Antigravity => antigravity(cfg, &program, &model, prompt, deadline),
            Self::Omp => omp(cfg, &program, &model, prompt, deadline),
        }
    }
}

/// A retired model must not end all reviews. Only an error that blames the
/// model is retried, so no other failure repeats paid work. `text` is the CLI's
/// own error message: both CLIs also repeat the prompt, and a session that
/// mentions a model and something "not found" is no refusal.
fn model_refused(text: &str) -> bool {
    let text = text.to_lowercase();
    text.contains("model")
        && [
            "not supported",
            "unsupported",
            "not found",
            "does not exist",
            "unknown",
            "not available",
            "invalid model",
            "no longer",
        ]
        .iter()
        .any(|reason| text.contains(reason))
}

fn claude(
    cfg: &Config,
    program: &str,
    model: &str,
    prompt: &str,
    deadline: Instant,
) -> Result<String> {
    let dir = workspace(cfg, Reviewer::Claude)?;
    let run = |bare: bool| {
        let mut command = Command::new(program);
        if bare {
            command.arg("--bare");
        }
        // Background reviews must never become resumable user sessions,
        // including when subscription auth requires the non-bare retry.
        command.args([
            "-p",
            "--no-session-persistence",
            "--model",
            model,
            // `--allowedTools ""` only grants nothing extra: read-only tools
            // need no grant, and the user's settings can grant more. These
            // remove the tools themselves, built in and from MCP servers.
            "--tools",
            "",
            "--strict-mcp-config",
            "--mcp-config",
            r#"{"mcpServers":{}}"#,
        ]);
        // The user's `advisorModel` setting adds a tool outside that list.
        command
            .env("CLAUDE_CODE_DISABLE_ADVISOR_TOOL", "1")
            .current_dir(&dir);
        worker::call(command, prompt.as_bytes(), worker::OUTPUT_CAP, deadline)
    };
    let mut response = run(true)?;
    // Retry only an explicit pre-model authentication refusal: --bare may
    // skip stored OAuth. General failures must not duplicate model work.
    if !response.success
        && format!("{}{}", response.out, response.err)
            .to_lowercase()
            .contains("not logged in")
    {
        response = run(false)?;
    }
    response
        .success
        .then_some(response.out)
        .ok_or(Error::Unavailable)
}

/// A private, stable folder for a reviewer to start in, outside every project.
fn workspace(cfg: &Config, reviewer: Reviewer) -> Result<PathBuf> {
    let dir = cfg.root.join(".reviewer").join(reviewer.name());
    crate::files::private_dir(&dir)?;
    Ok(dir)
}

fn codex(
    cfg: &Config,
    program: &str,
    model: &str,
    role: Role,
    prompt: &str,
    deadline: Instant,
) -> Result<String> {
    let dir = workspace(cfg, Reviewer::Codex)?;
    let prompt = match role {
        Role::Deriver => format!("{prompt}{CODEX_REVIEW_NOTE}"),
        Role::Dreamer => prompt.to_owned(),
    };
    let run = |model: Option<&str>| {
        let mut command = Command::new(program);
        command.args([
            "exec",
            "--ephemeral",
            "--ignore-user-config",
            "--ignore-rules",
            "--skip-git-repo-check",
            "--sandbox",
            "read-only",
            "--color",
            "never",
            "--json",
        ]);
        if let Some(model) = model {
            command.args(["--model", model]);
        }
        for option in [
            "model_reasoning_effort=\"low\"",
            "web_search=\"disabled\"",
            "agents.enabled=false",
            "project_doc_max_bytes=0",
            "include_environment_context=false",
        ] {
            command.args(["-c", option]);
        }
        for feature in CODEX_OFF {
            command.args(["-c", &format!("features.{feature}=false")]);
        }
        command.arg("-").current_dir(&dir);
        worker::call(command, prompt.as_bytes(), worker::OUTPUT_CAP, deadline)
    };
    let mut response = run(Some(model))?;
    if !response.success && model_refused(&codex_error(&response.out)) {
        response = run(None)?;
    }
    if !response.success {
        return Err(Error::Unavailable);
    }
    match codex_answer(&response.out) {
        Err(error) => {
            eprintln!("lore-rs: the Codex reviewer reached a tool; its answer was discarded");
            Err(error)
        }
        Ok(answer) => answer.ok_or(Error::Unavailable),
    }
}

/// Why a `codex exec --json` run ended. An `error` item is not part of it: one
/// warns about an unknown model's metadata in runs that then go on.
fn codex_error(output: &str) -> String {
    output
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter_map(|event| match event["type"].as_str() {
            Some("error") => event["message"].as_str().map(str::to_owned),
            Some("turn.failed") => event["error"]["message"].as_str().map(str::to_owned),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The answer in a `codex exec --json` stream, read to the end. `CODEX_OFF`
/// switches tools off by name, and a Codex release can add one under a name
/// that list does not know, so the stream itself is checked: one item that is
/// not text refuses the whole answer. Lines without an item carry no tool in
/// this protocol and are skipped.
fn codex_answer(output: &str) -> Result<Option<String>> {
    let mut answer = None;
    for event in output
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
    {
        let item = &event["item"];
        if !item.is_object() {
            continue;
        }
        let kind: String = item["type"]
            .as_str()
            .or_else(|| item["item_type"].as_str())
            .unwrap_or("")
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .collect::<String>()
            .to_ascii_lowercase();
        if !CODEX_TEXT_ITEMS.contains(&kind.as_str()) {
            return Err(Error::Untrusted);
        }
        if event["type"] == "item.completed" && kind.ends_with("message") {
            answer = item["text"].as_str().map(str::to_owned);
        }
    }
    Ok(answer)
}

fn antigravity(
    cfg: &Config,
    program: &str,
    model: &str,
    prompt: &str,
    deadline: Instant,
) -> Result<String> {
    let dir = workspace(cfg, Reviewer::Antigravity)?;
    let agents = dir.join(".agents");
    crate::files::private_dir(&agents.join("agents"))?;
    crate::files::atomic_write(&agents.join("agents/lore-reviewer.md"), AGENT.as_bytes())?;
    crate::files::atomic_write(&agents.join("hooks.json"), DENY_TOOLS.as_bytes())?;
    // A prompt can be longer than one command-line argument may be, and `agy`
    // reads standard input only as a message stream.
    let message = format!(
        "{}\n",
        json!({"event":"user","message":{"content":prompt}})
    );
    let run = |model: Option<&str>| {
        let mut command = Command::new(program);
        command.args([
            "--agent",
            "lore-reviewer",
            "--sandbox",
            "--disable-slash-commands",
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
        ]);
        if let Some(model) = model {
            command.args(["--model", model]);
        }
        command.current_dir(&dir);
        let response = worker::call(
            command,
            message.as_bytes(),
            ANTIGRAVITY_OUTPUT_CAP,
            deadline,
        )?;
        let (conversation, answer) = antigravity_result(&response.out);
        if let Some(id) = conversation {
            forget_conversation(program, &dir, &id);
        }
        Ok::<_, Error>((response, answer))
    };
    let (mut response, mut answer) = run(Some(model))?;
    if answer.is_none() && model_refused(&antigravity_error(&response)) {
        (response, answer) = run(None)?;
    }
    answer.filter(|_| response.success).ok_or(Error::Unavailable)
}

/// Why an `agy` run failed. A run that ended without a `result` event, as one
/// refused over its arguments may, only says so on standard error.
fn antigravity_error(response: &worker::Response) -> String {
    response
        .out
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|event| event["event"] == "result")
        .last()
        .map_or_else(
            || response.err.clone(),
            |event| event["result"]["error"].as_str().unwrap_or("").to_owned(),
        )
}

/// The conversation `agy` opened, and its answer when the run succeeded.
fn antigravity_result(output: &str) -> (Option<String>, Option<String>) {
    let (mut conversation, mut answer) = (None, None);
    for event in output
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
    {
        match event["event"].as_str() {
            Some("init") => {
                conversation = event["conversation_id"]
                    .as_str()
                    .filter(|id| {
                        uuid::Uuid::parse_str(id).is_ok_and(|parsed| parsed.to_string() == **id)
                    })
                    .map(str::to_owned);
            }
            Some("result") if event["result"]["status"] == "SUCCESS" => {
                answer = event["result"]["response"].as_str().map(str::to_owned);
            }
            _ => {}
        }
    }
    (conversation, answer)
}

/// `agy` saves every run, and a review must not show up among the user's
/// conversations. `clean` drops it from the list but leaves its transcript, so
/// the folder of this one conversation goes too. Best effort: the answer is
/// already here. `id` is a canonical UUID, so the path has exactly one child.
fn forget_conversation(program: &str, dir: &Path, id: &str) {
    let mut command = Command::new(program);
    command
        .args(["conversations", "clean", "--yes", id])
        .current_dir(dir);
    let _ = worker::call(
        command,
        b"",
        worker::OUTPUT_CAP,
        Instant::now() + Duration::from_secs(15),
    );
    if let Some(home) = std::env::var_os("HOME").filter(|home| !home.is_empty()) {
        let _ = std::fs::remove_dir_all(
            PathBuf::from(home)
                .join(".gemini/antigravity-cli/brain")
                .join(id),
        );
    }
}

/// oh-my-pi in print mode with no tools at all: `--no-tools` also keeps
/// extensions, MCP servers, custom tools and memory from loading. The prompt
/// goes in on standard input, which never selects a slash command; the
/// session is not saved, and no rules, context files, skills, title or
/// prewalk call join the run.
fn omp(cfg: &Config, program: &str, model: &str, prompt: &str, deadline: Instant) -> Result<String> {
    let dir = workspace(cfg, Reviewer::Omp)?;
    let settings = dir.join("lore-reviewer.yml");
    crate::files::atomic_write(&settings, OMP_SETTINGS.as_bytes())?;
    let run = |model: Option<&str>| {
        let mut command = Command::new(program);
        command.args([
            "-p",
            "--mode",
            "json",
            "--no-session",
            "--no-tools",
            "--no-extensions",
            "--no-skills",
            "--no-rules",
            "--no-context-files",
            "--no-title",
            "--no-lsp",
            "--no-prewalk",
            "--offline",
            "--system-prompt",
            "Answer the request with text only.",
        ]);
        command.arg("--config").arg(&settings);
        if let Some(model) = model.filter(|model| *model != OMP_DEFAULT_MODEL) {
            command.args(["--model", model]);
        }
        command.current_dir(&dir);
        worker::call(command, prompt.as_bytes(), OMP_OUTPUT_CAP, deadline)
    };
    let mut response = run(Some(model))?;
    // omp reports an unknown model on standard error before any model call.
    if !response.success && model != OMP_DEFAULT_MODEL && model_refused(&response.err) {
        response = run(None)?;
    }
    if !response.success {
        return Err(Error::Unavailable);
    }
    match omp_answer(&response.out) {
        Err(error) => {
            eprintln!("lore-rs: the oh-my-pi reviewer reached a tool; its answer was discarded");
            Err(error)
        }
        Ok(answer) => answer.ok_or(Error::Unavailable),
    }
}

/// The answer in an `omp --mode json` stream: the text of the last assistant
/// message, read to the end. Any tool event, tool result or content block
/// that is not text refuses the whole answer, as for Codex.
fn omp_answer(output: &str) -> Result<Option<String>> {
    let untrusted = |message: &Value| -> bool {
        match message["role"].as_str() {
            Some("assistant") => message["content"].as_array().is_none_or(|blocks| {
                blocks.iter().any(|block| {
                    !OMP_TEXT_BLOCKS.contains(&block["type"].as_str().unwrap_or(""))
                })
            }),
            Some("user" | "developer") => false,
            _ => true,
        }
    };
    let mut answer = None;
    for event in output
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
    {
        let kind = event["type"].as_str().unwrap_or("");
        if kind.starts_with("tool_")
            || event["toolResults"]
                .as_array()
                .is_some_and(|results| !results.is_empty())
        {
            return Err(Error::Untrusted);
        }
        let messages = event
            .get("message")
            .into_iter()
            .chain(event["messages"].as_array().into_iter().flatten());
        for message in messages {
            if untrusted(message) {
                return Err(Error::Untrusted);
            }
        }
        if kind == "message_end" && event["message"]["role"] == "assistant" {
            let text = event["message"]["content"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|block| block["type"] == "text")
                .filter_map(|block| block["text"].as_str())
                .collect::<String>();
            if event["message"]["stopReason"] == "error" || event["message"]["stopReason"] == "aborted" {
                answer = None;
            } else if !text.trim().is_empty() {
                answer = Some(text);
            }
        }
    }
    Ok(answer)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_harness_with_a_cli_reviews_its_own_sessions() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = Config::for_root(dir.path().join("lore"));
        for engine in ["claude", "codex", "antigravity"] {
            let reviewer = Reviewer::for_engine(&cfg, Some(engine)).unwrap();
            assert_eq!(reviewer.name(), engine);
        }
        assert_eq!(Reviewer::parse("deepseek"), None);
    }

    #[test]
    fn codex_reconciles_with_a_stronger_model_than_it_derives_with() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = Config::for_root(dir.path().join("lore"));
        let models = [Role::Deriver, Role::Dreamer].map(|role| Reviewer::Codex.model(&cfg, role));
        assert_eq!(models, ["gpt-6-luna", "gpt-6.2-astra"]);
    }

    #[test]
    fn omp_reviews_with_the_model_it_is_set_up_with() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = Config::for_root(dir.path().join("lore"));
        let reviewer = Reviewer::for_engine(&cfg, Some("omp")).unwrap();
        assert_eq!(reviewer, Reviewer::Omp);
        assert_eq!(Reviewer::parse("omp"), Some(Reviewer::Omp));
        let models = [Role::Deriver, Role::Dreamer].map(|role| Reviewer::Omp.model(&cfg, role));
        assert_eq!(models, [OMP_DEFAULT_MODEL; 2]);
    }

    /// Event shapes from `omp -p --mode json` 19.6.0.
    #[test]
    fn an_omp_answer_counts_only_when_no_tool_ran() {
        let assistant = |content: Value, stop: &str| json!({"role":"assistant","content":content,"stopReason":stop});
        let answer = assistant(json!([{"type":"thinking","thinking":"t"},{"type":"text","text":"{\"memory\":[]}"}]), "stop");
        let stream = |events: &[Value]| events.iter().map(|e| e.to_string()).collect::<Vec<_>>().join("\n");
        let start = [
            json!({"type":"session","version":3,"id":"s","cwd":"/w"}),
            json!({"type":"agent_start"}),
            json!({"type":"message_start","message":{"role":"user","content":[{"type":"text","text":"p"}]}}),
            json!({"type":"message_update","assistantMessageEvent":{"type":"text_delta"}}),
        ];
        let ok = [&start[..], &[
            json!({"type":"message_end","message":answer}),
            json!({"type":"turn_end","message":answer,"toolResults":[]}),
            json!({"type":"agent_end","messages":[{"role":"user","content":"p"},answer]}),
        ]]
        .concat();
        assert_eq!(omp_answer(&stream(&ok)).unwrap().as_deref(), Some("{\"memory\":[]}"));

        let call = assistant(json!([{"type":"toolCall","id":"c","name":"bash","arguments":{}}]), "toolUse");
        let refused = [
            json!({"type":"tool_execution_start","toolCallId":"c","toolName":"bash","args":{}}),
            json!({"type":"message_end","message":call}),
            json!({"type":"turn_end","message":answer,"toolResults":[{"role":"toolResult"}]}),
            json!({"type":"message_end","message":{"role":"toolResult","toolCallId":"c","content":[]}}),
            json!({"type":"agent_end","messages":[{"role":"bashExecution","command":"ls"}]}),
        ];
        for event in refused {
            let events = [&ok[..], &[event.clone()]].concat();
            assert!(matches!(omp_answer(&stream(&events)), Err(Error::Untrusted)), "{event}");
        }
        let failed = [&start[..], &[json!({"type":"message_end","message":assistant(json!([]), "error")})]].concat();
        assert_eq!(omp_answer(&stream(&failed)).unwrap(), None);
    }

    #[test]
    fn only_an_answer_that_blames_the_model_is_retried() {
        for text in [
            "The 'gpt-6-luna' model is not supported when using Codex with a ChatGPT account.",
            "unknown --model: gemini-4-hydrogen-low",
        ] {
            assert!(model_refused(text), "{text}");
        }
        for text in [
            "You've hit your usage limit.",
            "stream disconnected before completion",
            "authentication required",
        ] {
            assert!(!model_refused(text), "{text}");
        }
    }

    /// Lines captured from codex-cli 0.174.0 and agy 1.5.30.
    #[test]
    fn a_refused_model_is_read_from_the_error_and_never_from_the_prompt() {
        const PROMPT: &str = "T: Bash: make [#1]\nE: model config not found, unknown option";
        let warning = json!({"type":"item.completed","item":{"id":"item_0","type":"error","message":"Model metadata for `gpt-0-nope` not found. Defaulting to fallback metadata; this can degrade performance and cause issues."}});
        let codex = |message: &str| {
            [
                json!({"type":"thread.started","thread_id":"t"}),
                warning.clone(),
                json!({"type":"turn.started"}),
                json!({"type":"error","message":message}),
                json!({"type":"turn.failed","error":{"message":message}}),
            ]
            .map(|event| event.to_string())
            .join("\n")
        };
        assert!(model_refused(&codex_error(&codex(
            "The 'gpt-0-nope' model is not supported when using Codex with a ChatGPT account."
        ))));
        assert!(!model_refused(&codex_error(&codex(
            "exceeded retry limit, last status: 429 Too Many Requests"
        ))));
        let agy = |error: &str| worker::Response {
            success: false,
            out: format!(
                "{}\n{}\n",
                json!({"event":"user","message":{"content":PROMPT}}),
                json!({"event":"result","result":{"status":"ERROR","response":"","error":error}})
            ),
            err: PROMPT.into(),
        };
        assert!(model_refused(&antigravity_error(&agy(
            "invalid model selection (--model \"gemini-0-nope\" --effort \"\"): model gemini-0-nope is not recognized as a known model or custom model in settings"
        ))));
        assert!(!model_refused(&antigravity_error(&agy("RESOURCE_EXHAUSTED: quota"))));
        let early = worker::Response {
            success: false,
            out: String::new(),
            err: "unknown --model: gemini-4-hydrogen-low".into(),
        };
        assert!(model_refused(&antigravity_error(&early)));
    }

    #[test]
    fn antigravity_answers_come_from_a_successful_result_only() {
        let id = "a52a2c5e-cf17-4fb1-ba3a-e1d7edb84001";
        let run = |status: &str| {
            format!(
                "{}\nnot json\n{}\n{}\n",
                json!({"event":"init","conversation_id":id,"init":{}}),
                json!({"event":"step_update","step_update":{"text":"{\"memory\":[1]}"}}),
                json!({"event":"result","result":{"status":status,"response":"{\"memory\":[]}"}}),
            )
        };
        assert_eq!(
            antigravity_result(&run("SUCCESS")),
            (Some(id.into()), Some("{\"memory\":[]}".into()))
        );
        assert_eq!(antigravity_result(&run("ERROR")), (Some(id.into()), None));
        // The id becomes part of a path that is deleted.
        for hostile in ["../../brain", "", ".", "A52A2C5E-CF17-4FB1-BA3A-E1D7EDB84001"] {
            let init = json!({"event":"init","conversation_id":hostile}).to_string();
            assert_eq!(antigravity_result(&init), (None, None), "{hostile}");
        }
    }

    #[test]
    fn a_codex_answer_is_kept_only_from_a_stream_without_tools() {
        let event = |kind: &str, item: Value| json!({"type": kind, "item": item}).to_string();
        let message = |text: &str| {
            event(
                "item.completed",
                json!({"id":"m","type":"agent_message","text":text}),
            )
        };
        let stream = |lines: &[String]| {
            let mut all = vec![
                json!({"type":"thread.started","thread_id":"t"}).to_string(),
                json!({"type":"turn.started"}).to_string(),
                "a line that is not json".to_owned(),
            ];
            all.extend_from_slice(lines);
            all.push(json!({"type":"turn.completed","usage":{}}).to_string());
            codex_answer(&all.join("\n"))
        };
        let reasoning = event(
            "item.completed",
            json!({"id":"r","type":"reasoning","text":"thinking"}),
        );
        assert_eq!(
            stream(&[
                reasoning.clone(),
                message("first"),
                message("{\"memory\":[]}")
            ]),
            Ok(Some("{\"memory\":[]}".into()))
        );
        // Older and camel-case spellings of the message item.
        let old = json!({"type":"item.completed","item":{"id":"m","item_type":"assistant_message","text":"old"}});
        let camel = event(
            "item.completed",
            json!({"id":"m","type":"agentMessage","text":"camel"}),
        );
        assert_eq!(stream(&[old.to_string()]), Ok(Some("old".into())));
        assert_eq!(stream(&[camel]), Ok(Some("camel".into())));
        assert_eq!(stream(&[reasoning]), Ok(None));
        for tool in [
            json!({"id":"c","type":"command_execution","command":"cat ~/.ssh/id_ed25519","status":"in_progress"}),
            json!({"id":"f","type":"file_change","changes":[]}),
            json!({"id":"p","type":"mcp_tool_call","server":"s","tool":"t"}),
            json!({"id":"w","type":"web_search","query":"q"}),
            json!({"id":"n","type":"browser_call","url":"https://example.test"}),
            json!({"id":"x"}),
        ] {
            // A tool item anywhere refuses the answer, even one only started.
            let lines = [event("item.started", tool.clone()), message("{}")];
            assert_eq!(stream(&lines), Err(Error::Untrusted), "{tool}");
        }
    }

    #[test]
    fn the_deny_hook_is_valid_json_in_json() {
        let hook: Value = serde_json::from_str(DENY_TOOLS).unwrap();
        let command = hook["lore-deny"]["PreToolUse"][0]["hooks"][0]["command"]
            .as_str()
            .unwrap();
        let out = Command::new("sh").args(["-c", command]).output().unwrap();
        let answer: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(answer["decision"], "deny");
    }
}
