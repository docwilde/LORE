<p align="center"><img src="assets/banner.png" width="720" alt="LORE — Lots Of Reconciled Engrams: the coral crab beside the block wordmark, a belief trail rising from its claw"></p>

<p align="center">
  <img src="https://img.shields.io/badge/status-beta-f59f00" alt="beta: the store migrates itself; command surfaces can still change">
  <a href="https://github.com/docwilde/LORE/releases"><img src="https://img.shields.io/github/v/release/docwilde/LORE?label=release&color=ff7f50" alt="latest release"></a>
  <img src="https://img.shields.io/badge/Claude%20Code%20%7C%20Codex%20%7C%20Antigravity%20%7C%20oh--my--pi-shared%20memory-d97757" alt="shared memory for Claude Code, Codex, Google Antigravity, and oh-my-pi">
  <img src="https://img.shields.io/badge/curated%20proposals-reviewed-2f9e44" alt="curated memory proposals require review">
  <img src="https://img.shields.io/badge/search-SQLite%20FTS5-044a64" alt="SQLite FTS5 search">
  <img src="https://img.shields.io/badge/search-no%20embeddings%20or%20API%20calls-555" alt="search uses no embeddings or API calls">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-AGPL--3.0-8a8073" alt="license"></a>
</p>

# LORE — Lots Of Reconciled Engrams

**Shared local memory for Claude Code, Codex, oh-my-pi, and Gemini via Google Antigravity.**
LORE carries curated facts across sessions, keeps citations on derived beliefs,
and makes earlier conversations searchable. Each agent loads memory through
native hooks when configured.

[Claude Code setup](#claude-code) · [Codex setup](#codex) · [Google Antigravity setup](#google-antigravity) · [oh-my-pi setup](#oh-my-pi)

> [!WARNING]
> **Beta.** Commands, caps, and configuration may change between releases.
> LORE indexes local transcripts; session review sends a scrubbed digest through
> the configured reviewer. `/lore:setup` edits Claude settings.
> Hooks and model tools stage curated changes for review; the deriver writes
> beliefs directly. Sync is off until configured. Read [Data & safety](#data--safety).

LORE keeps recall separate from authority: a belief carries citations,
and relations between beliefs do not turn them into approved facts.

<p align="center"><img src="assets/session-start.png" width="620" alt="LORE session-start banner: wordmark, stats box, the crab and its belief trail"></p>

## What you get

- **Shared memory.** Claude Code, Codex, Google Antigravity, and oh-my-pi read
  capped user and project facts from the same local store. Host facts stay local.
- **Beliefs with evidence.** Query conclusions, citations, and their graph on
  demand, or enable experimental, bounded graph context. Hooks record each
  tool call's reported outcome by default; link it to a belief or a learned
  recipe as evidence. [Tool evidence](docs/tool-evidence.md)
- **Session search.** SQLite FTS5 searches indexed Claude Code, Codex,
  Antigravity, oh-my-pi, and DOXA transcripts locally: messages, commands and
  short tool outputs.
- **Team sharing.** Publish selected session summaries, project beliefs, and
  exact skill revisions to a team account. [Team sharing guide](docs/team-sharing.md)
- **File maps.** A short `path — purpose` guide to important project files.
- **AST codegraph.** Inspect Rust and Python definitions, imports, call sites,
  and module layout in the current Git worktree. [Codegraph commands](docs/manual.md#ast-codegraph)
- **Bounded pending review.** [Page through large queues](docs/pending-pages.md)
  while preserving human review of each complete, exact proposal.
- **Reviewed cleanup.** [Preview diagnostic retention and select orphaned
  codegraph snapshots](docs/retention.md) before applying a reviewed plan.
- **Learned skills.** Recipes carry outcome history and staged updates or retirement.
- **Local skill experiments.** [Compare exact pending coding skills](docs/skill-evaluation.md)
  against frozen tests before human approval. The experimental subscription
  coding adapter is disabled by default and requires an explicit budget for
  attempted calls and independent verification.
- **Cross-machine sync.** Signed hub, peer, or offline transfer, with optional
  [skill usage counters](docs/skill-usage-sync.md); off by default.
- **Native startup hooks.** Claude Code, Codex, Google Antigravity, and
  oh-my-pi load workspace memory when a session starts.

Engine-origin labels add context, not authority. The [manual](docs/manual.md)
explains the write gates, hooks, and belief model.
Use `/lore:filemap` to inspect file maps; `LORE_FILEMAP_CAP` and
`LORE_MACHINE_CAP` bound file maps and machine memory.

## Integration overview

| Feature | Claude Code | Codex | Antigravity | oh-my-pi |
|---|---|---|---|---|
| Shared memory | Startup and prompt refresh | Startup snapshot | Startup snapshot | First prompt and session changes |
| Session indexing and search | Yes | Yes | Yes | Yes |
| Automatic session review | End and compaction | End and compaction | Finished conversations at startup | End and compaction |
| Tool outcome evidence | Yes, including failures | Yes | Yes | Yes |
| Graph context on prompts | Optional | Optional | On demand | Optional |

Graph context is experimental and off by default. Automatic reviews use the
configured reviewer; see [who reviews](docs/manual.md#who-reviews).
[Setup](#install) · [Tool evidence](docs/tool-evidence.md)

## Benchmark

On LongMemEval_S, a public benchmark of recall from chats with an assistant,
LORE 0.62.53 scored 71.6–88.0% across six models with one `lore ask` per
question and 67.4–98.8% when the model ran `lore` itself (LORE 0.62.50:
45.8–56.2%). For four of the six models, the model running `lore` showed no
significant difference from the same model with the full history, at 9–21%
of its tokens (o200k); plain keyword search of the same size scored
70.8–82.6%, below one-shot LORE for four models, and Mem0 64.0–77.2% at 30
memories. LORE's learned beliefs made no measurable difference on this chat
benchmark ([LongMemEval](docs/benchmark-longmemeval.md)).

On LoCoMo, 1,540 questions about 10 long conversations between two people
(without the adversarial category), LORE 0.62.53 scored 81.2–96.0% across the
same six models when the model ran `lore` itself, at 36–79% of the full
history's tokens, and 64.4–76.6% with one `lore ask`, at 6%. The full history
scored 70.4–95.3%, significantly different from the model running `lore` only
for Haiku 5.5, where LORE is ahead; Mem0 scored 54.9–72.1% at 30 memories per
speaker ([LoCoMo](docs/benchmark-locomo.md)).

On LEDGER, a synthetic benchmark of 300 questions about facts that changed
over coding sessions, LORE 0.62.53 scored 86.0–93.7% across six models
(Sonnet 5.6, Opus 5.6, Haiku 5.5, GPT-6.2-Sol, GPT-6-Luna and DeepSeek V4.1
Flash 1214), with 71% fewer memory tokens than the full history on short
histories and 95% fewer on long ones (o200k). The full history scored
85.7–99.0%; only for Opus 5.6 was the difference significant. On 96 questions
with histories padded to 200,000 tokens, LORE 0.62.53 scored 84.4–93.8% with
1/166 of the full history's tokens: no significant difference for four
models, ahead for Haiku 5.5 and, borderline, for GPT-6-Luna. These questions
shaped LORE 0.62.45, and no model scored higher on them with 0.62.53. Mem0,
with up to 30 memories per question, scored 65.3–66.7% on the 300 and
58.3–61.5% on the 96.

See the [results and comparisons](docs/benchmark-results.md) and the
[method and limitations](docs/benchmark.md).

## Install

### Claude Code

Install Rust if you need to build the native carrier. [Rust installation](https://rustup.rs)

In a Claude Code session, run these commands in order.

```text
/plugin marketplace add docwilde/LORE
/plugin install lore@lore
/lore:setup
```

The first `/lore:setup` builds the native carrier in a private disk cache
when a compatible `lore-rs` is unavailable. Hooks use the installed carrier and never build during
startup. From a checkout, use `./task build` or `./task install`.
The carrier must meet the plugin’s minimum compatible version; preview versions
require an exact match. See the [native core guide](docs/native-core.md).
`./task install` places `lore-rs` and `lore` in `~/.local/bin` by default;
keep that directory on `PATH`. Run setup after a plugin update so hooks have
a compatible carrier before the next session starts.

Native CLI, hooks, MCP and DOXA share saved caps, stage switches, review
model preferences, context refresh and sync transport settings from
`${CLAUDE_CONFIG_DIR:-$HOME/.claude}/settings.json`. Process environment
overrides saved values, including explicit empty values. A custom store
uses only process overrides unless it belongs to the chosen settings
directory. Store paths and identity remain process configuration. Saved credentials require a private, owned settings file.

`/lore:setup` walks each `/lore:doctor` finding behind its own confirmation: disabling Claude Code's built-in auto-memory, adding permission rules for everyday commands, porting existing entries, priming the session index.

**First run:** review only looks forward, so run `/lore:backfill project` once to derive existing sessions into the belief store.

### Side panel in Claude Code

`/lore-panel` opens your beliefs, pending proposals, curated memory and tool
evidence beside the chat. It is part of the plugin.

<p align="center"><img src="assets/panel/beliefs.png" width="820" alt="LORE's side panel in Claude Code: a list of beliefs with confidence and evidence count beside the chat"></p>

Press `d` on a proposal or a belief and `lore-rs` asks you in place. The panel
needs a Claude Code build that loads plugin hooks modules; older ones run LORE
without it. See [the panel guide](docs/panel.md) for every view and key.

### Codex

With Rust and the Codex CLI installed, build the native carrier and install
the LORE plugin from your terminal.

```sh
git clone https://github.com/docwilde/LORE.git
cd LORE
./task install
codex plugin marketplace add docwilde/LORE
codex plugin add lore@lore
```

Open Codex in your project and use `/hooks` to review and trust the LORE
hooks, then start a fresh session. Review them again after a plugin update
changes them. [Codex hook trust](https://learn.chatgpt.com/docs/hooks#review-and-trust-hooks)

| Hook | What it does |
|---|---|
| `SessionStart` | loads the shared user and project memory on startup, resume, clear, compact and fork |
| `UserPromptSubmit` | adds graph context to a prompt when `LORE_GRAPH_CONTEXT=1` |
| `PreCompact`, `SessionEnd` | review the session for lasting facts and beliefs through `codex` itself; `LORE_DISABLE_REVIEW=1` turns this off |
| `PostToolUse` | records tool outcomes; `LORE_TOOL_EVIDENCE=0` turns this off |

The hooks use the installed `lore-rs` and never build it, so keep
`~/.local/bin` on `PATH`. Set `LORE_ROOT` if your shared store lives outside
`~/.claude/lore`.

#### Recall past sessions

Run `lore index` to index local Codex, Claude Code, oh-my-pi, and DOXA transcripts. Use
`lore search "terms" --all` to find a match and `lore session <id>` to read it.
Indexing and search stay local and use SQLite FTS5.

Interactive CLI writes can apply directly. Hook and model writers stage
proposals for review with `lore pending`.

#### Install the local skill

From the checkout, link the [Codex skill](codex/skills/lore/SKILL.md) to give
Codex instructions for explicit recall and memory writes.

```sh
mkdir -p "${CODEX_HOME:-$HOME/.codex}/skills"
ln -s "$(pwd)/codex/skills/lore" "${CODEX_HOME:-$HOME/.codex}/skills/lore"
```

#### Optional: MCP tools

The skill reaches LORE through its CLI, and the plugin needs no MCP server. To
give Codex LORE's memory, belief, evidence and session search as MCP tools as
well, register the server:

```sh
codex mcp add lore --env LORE_ENGINE=codex -- \
  "$HOME/.local/bin/lore-rs" mcp --engine codex
```

Run `codex mcp list` to check the registration. The MCP tool `lore_remember`
always stages a proposal.

### Google Antigravity

With Rust and the Antigravity CLI (`agy`) installed, build LORE and install the
standalone plugin. Keep `agy` and the native `lore-rs` carrier on `PATH`. The
carrier installs to `~/.local/bin` by default.

```sh
git clone https://github.com/docwilde/LORE.git
cd LORE
./task install
agy plugin install "$PWD/antigravity"
```

Start a new Gemini conversation with one workspace open. Use the same LORE store
as your other agents. Set `LORE_ROOT` if you keep the store outside `~/.claude/lore`.

| Native hook | What it does |
| --- | --- |
| `SessionStart` | Loads the shared user and workspace memory into a new conversation, and reviews finished conversations in the background. |
| `Stop` | Indexes scrubbed user and assistant messages locally when the agent is idle. |
| `PostToolUse` | Records reported tool outcomes for later review. |

Use `lore search "terms"` from the workspace to find indexed messages and tool
calls. Start a fresh conversation to load an updated snapshot. Antigravity may retain the
startup context in its own history. Set `LORE_DISABLE_INJECT=1` to turn off
startup memory, `LORE_DISABLE_INDEX=1` to turn off transcript indexing, or
`LORE_TOOL_EVIDENCE=0` to turn off tool evidence recording. [Tool evidence guide](docs/tool-evidence.md)

### oh-my-pi

With Rust and oh-my-pi (`omp`) installed, build LORE and link the plugin in
[`omp/`](omp). Keep the native `lore-rs` carrier on `PATH`, or set `LORE_RS`
to its path. The carrier installs to `~/.local/bin` by default.

```sh
git clone https://github.com/docwilde/LORE.git
cd LORE
./task install
omp plugin install "$PWD/omp"
```

`omp plugin install` links the folder, so the plugin follows the checkout. New
sessions load the extension [`omp/lore.ts`](omp/lore.ts) and the `lore` skill.
Run `omp plugin list` to check the link. LORE is tested against oh-my-pi 19.6.0.

The extension handles these oh-my-pi events. Reviews, the session index and
tool evidence cover the main agent's session and leave Task subagents out.

| Event | What it does |
| --- | --- |
| `before_agent_start` | loads the shared user and project memory with the first prompt, and again after a clear, a compaction or a move to another session; adds graph context to each prompt when `LORE_GRAPH_CONTEXT=1` |
| `session_before_compact` | reviews the session before compaction |
| `session_shutdown`, `session_switch`, `session_branch` | reviews the session that ended or was left behind |
| `tool_result` | records the call's reported outcome; `LORE_TOOL_EVIDENCE=0` turns this off |

A review runs in the background through `omp` itself, with oh-my-pi's
default model and without tools. The default model can belong to another
provider than the session's. `LORE_OMP_MODEL` names another model,
`LORE_OMP_BIN` another `omp` executable, and `LORE_DISABLE_REVIEW=1` turns
reviews off. [Who reviews](docs/manual.md#who-reviews)

#### Recall past sessions

`lore index` reads oh-my-pi sessions from `~/.omp/agent/sessions`, and
follows `OMP_PROFILE`, `PI_CODING_AGENT_DIR` and `XDG_DATA_HOME` as oh-my-pi
does. Set `LORE_OMP_SESSIONS_DIR` to read another folder. Use
`lore search "terms" --all` to find a match and `lore session <id>` to read
it; oh-my-pi sessions keep their own ids.

Commands the agent runs in oh-my-pi carry `PI_SESSION_ID`, so LORE treats
their writes as interactive: `lore memory add` applies directly. A review
stages its proposals for `lore pending`.

#### The `lore` skill

The plugin's [skill](omp/skills/lore/SKILL.md) tells the agent how to read
the snapshot, add memory, check staged proposals, search past sessions, and
ask LORE a question from its beliefs. It runs the carrier through
`LORE_RS`, the checkout's `bin/lore`, or `lore-rs` on `PATH`, in that order.

### Windows

Native Windows is not supported yet. The `bin/lore` launcher and `./task`
require a POSIX shell, and the Rust carrier uses Unix file and process APIs.
CI checks Linux and macOS, but not Windows.

[WSL 2](https://learn.microsoft.com/windows/wsl/install) is the practical
route to try on a Windows machine: install Rust and run LORE and its Claude
Code or Codex integration inside the same Linux
distribution. Keep the checkout and LORE store in the distribution's Linux
filesystem (for example, under `~/`), then follow the install steps above.
This WSL 2 setup has not been verified in LORE CI; see the
[platform notes](docs/manual.md#platform-support) before relying on it.

## Using LORE

```sh
lore memory show                  # read the current snapshot
lore index                        # index local sessions
lore search "terms" --all         # search indexed sessions
lore session <id>                 # read a session
lore events                       # decisions, actions and results of a session
lore events append ...            # a gate adds a check or amendment (JSON on stdin)
lore pending                      # inspect staged proposals
```

Interactive CLI writes can apply directly; hook and model writers stage
curated proposals for human review. Derived beliefs are written directly and
carry evidence. See the [manual](docs/manual.md) for memory, graph context,
short answers and configuration, and the [pending guide](docs/pending-pages.md)
for reviewing large queues.

Sync is off until configured. Signed hub, peer and offline transfers can share
selected data between machines; machine memory stays local. See the
[sync guide](docs/manual.md#sync--one-memory-on-every-machine) and
[reviewed cleanup](docs/retention.md).

## Data & safety

- **Search stays local.** Indexing needs no embeddings or API calls.
- **Reviews send a scrubbed digest to a model provider.** By default the session's harness reviews it; oh-my-pi uses its default model, which may be from another provider. See [who reviews](docs/manual.md#who-reviews).
- **Derived beliefs are written without approval.** The [read gate](docs/manual.md#the-belief-gate-sits-on-read-not-on-write) limits when they can influence an agent.
- **The write gate is advisory.** Interactive CLI calls can write curated memory directly; hook/model callers stage proposals. `LORE_WRITE_GATE=off` bypasses CLI staging and is not a security boundary.
- **Sync is opt-in.** Configured transports can carry memory, beliefs, proposals, skills, and selected scrubbed session text; treat the destination as private storage.
- **Setup changes Claude settings with confirmation.** `lore teardown` reverses those changes.

## DOXA — the native terminal

LORE provides a canonical **Rust module** for
[DOXA](https://github.com/docwilde/doxa): memory, beliefs, review, context and
session search share the existing files, SQLite store and signed sync log.
See the [native core guide](docs/native-core.md) for build commands and contracts.
The standalone CLI, provider hooks, MCP, review, and sync transports use
this native core. The Python `lore_core`
[library](docs/manual.md#lore_core-as-a-library) remains a compatibility reference
and interoperability test oracle.

## Reference

- **Manual** — commands, configuration, hooks, and store mechanics: [`docs/manual.md`](docs/manual.md)
- **Maintenance** — [large pending queues](docs/pending-pages.md), [retention and reviewed snapshot cleanup](docs/retention.md), and [optional skill usage sync](docs/skill-usage-sync.md)
- **Design rationale** — [`docs/user-model-channel-separation.md`](docs/user-model-channel-separation.md), [`docs/memory-proposal-quality.md`](docs/memory-proposal-quality.md), [`docs/write-gate.md`](docs/write-gate.md)
- **Sync** — the wire contract in [`docs/sync-protocol.md`](docs/sync-protocol.md), the design and merge rules in [`docs/plans/sync.md`](docs/plans/sync.md)
- **Plans** — [maintenance work](docs/plans/maintenance.md), [Harness² adaptations](docs/plans/harness2-adaptations.md)
- **[CHANGELOG.md](CHANGELOG.md)** — release notes, newest first

## Lineage

Curated memory follows the [Hermes Agent](https://hermes-agent.nousresearch.com/docs/user-guide/features/memory)
pattern: hard caps, a reviewer that proposes but never applies, and stable
context with change-detected refresh in Claude Code and startup snapshots in
Codex, Antigravity and oh-my-pi. The belief layer uses [Honcho](https://github.com/plastic-labs/honcho)'s
deriver/dreamer/dialectic split, stored locally in SQLite.

The name means the accumulated knowledge of a craft — and, coincidentally, Data's brother in TNG. The logo's amber is a positronic wink at that.

## License

[AGPL-3.0](LICENSE) for everyone, including commercial use. A [commercial license](LICENSE-COMMERCIAL.md) is available where those terms don't fit. "LORE" and its mark are [reserved](TRADEMARK.md).
