# Manual

Every command, config variable, and hook, plus how the stores and gates
mechanically fit together. This is *what* LORE does; for *why* specific
decisions were made, see [`user-model-channel-separation.md`](user-model-channel-separation.md),
[`memory-proposal-quality.md`](memory-proposal-quality.md), and
[`write-gate.md`](write-gate.md).

## Platform support

- **Linux:** The native CLI, launcher and full test suite run in CI.
- **macOS:** The full Rust suite and the native launcher test run in CI. The
  Python suite and live agent plugin sessions are not exercised there.
- **Native Windows:** Not supported. `bin/lore`, `./task` and the Codex skill
  launcher use POSIX shell, while the Rust carrier relies on Unix ownership,
  descriptor, locking and process APIs. There is no Windows build or CI job.
- **Windows with WSL 2:** A Linux environment is the route to try. Install
  Rust, the agent CLI and LORE in one WSL 2 distribution, keep the checkout
  and store in its Linux filesystem (such as `~/repo` and `~/.claude/lore`),
  and use the Linux install instructions. This combination is not covered
  by LORE CI, so it is not a verified platform yet. A native Windows agent
  process and a WSL 2 LORE process should not be assumed to share hooks,
  paths or store identity automatically.

## Commands

| Command | What it does |
|---|---|
| `/lore:ask <question>` | Dialectic: a subagent gathers beliefs, curated memory and session hits, deepens into evidence trails and transcripts, returns a cited answer with a confidence grade. Follow-ups continue the same agent. |
| `/lore:remember <fact>` | Stores a fact now — picks the scope, condenses to one line, writes through the cap. |
| `/lore:context` | The exact entries in context right now, verbatim, as one table per scope. |
| `/lore:filemap [path "purpose"]` | No args prints the file map; args add or update a row. |
| `/lore:pending` | Lists staged proposals by kind with proposed keep/reject/merge judgments. Large queues use bounded continuation pages; unavailable entries remain explicit. Full-queue clustering retains its scan bound. Decides nothing. See [pending pages](pending-pages.md). |
| `/lore:approve <id>` | Review one complete proposal and approve its exact current snapshot in DOXA or a human terminal. Changed proposals require a fresh review; native CLI refuses blind `all`, `--text`, `--match` and `--force` approval shortcuts. |
| `/lore:reject <id>` | Review one complete proposal and archive that exact snapshot unapplied. The verdict remains in `pending/archive/`. |
| `/lore:review` | Reviews the current session now instead of waiting for session end. Runs as a TUI-visible background task. `--latest` takes the newest session started in this folder or the nearest one above it. `--dry-run` prints the prompt and spends nothing. |
| `/lore:backfill [full\|project\|<path>]` | Pages a *whole* transcript through the deriver window by window, not just the newest window. Empty or `full` takes the current session, `project` every transcript of this project, or name a path. Reports the window count before spending. `lore backfill --project <name>` reviews what was never reviewed: `--list` shows the names. Sessions started in a subfolder or linked worktree count for their project; the name of a folder under `~/.claude/projects` means the sessions in it only. |
| `/lore:status` | Memory fill per scope, index and belief-store sizes, pending count, per-role models, learned skills with their records. |
| `/lore:motd` | Delta view: beliefs added in the last 24h/7d, newest claims verbatim, pending count. |
| `/lore:doctor` | Read-only diagnosis: environment, effective config, allowlist and auto-memory conflicts, unported entries, unreviewed backlog. Fixes nothing. |
| `/lore:setup` | Applies what doctor found, each change behind its own confirmation. |
| `/lore:config` | Prints the stage table and toggles stages by multi-select; writes `settings.json` → `"env"`. |
| `/lore:help` | One-screen reference card: commands plus the memory model. |

Everything runs through the native CLI too — `<plugin>/bin/lore --help`
or the installed `lore` command:

`inject` · `snapshot` · `memory` · `filemap` · `search` · `session` · `events` · `index` · `review` · `backfill` · `pending` · `approve` · `reject` · `belief` · `ask` · `outcome` · `audit` · `consult` · `stats` · `dream` · `crosscheck` · `status` · `motd` · `statusline` · `provenance` · `config` · `doctor` · `sync` · `teardown` · `reset`

`lore status` reports the pending count across the whole store. `lore pending
list` and the DOXA browser show global proposals plus those bound to the
current project; they do not include proposals for unrelated projects. A
file-map, skill, or belief proposal with a project identity is reviewed only
from that project.

## AST codegraph

`lore codegraph` queries the current Git worktree through the same bounded
Rust and Python AST engine used by DOXA. The engine is built into `lore-rs`.

```sh
lore codegraph file src/lib.rs
lore codegraph symbol parse_config
lore codegraph imports tools/importer.py
lore codegraph calls src/lib.rs
lore codegraph modules src/lib.rs --cwd /path/to/worktree
```

The result includes source hashes, line locations, scan coverage, and omitted
counts. Imports are declarations. Call and module candidates describe syntax
or worktree layout. Compiler bindings and runtime import resolution stay
unknown. Queries read source without executing it and the index stays in
memory for the query. [DOXA AST engine notes](https://github.com/docwilde/doxa/blob/v2.0.0-beta.90/docs/plans/code-graph.md)

## Six stores

| Store | Location | Cap | Gate |
|---|---|---|---|
| User memory | `USER.md` | 9000 chars | write-time |
| Project memory | `MEMORY.md`, one per repo | 8800 chars | write-time |
| Machine memory | `machines/<host>.md`, one per host | 4400 chars | write-time |
| File map | `filemap/<slug>.md`, one per repo | 4400 chars | write-time |
| Belief store | `state.db` | none | read-time |
| Session index | `state.db` | none | local search only |

A project means the **git repo root**, so a session started in `repo/viz` shares the repo's memory instead of forking an invisible second scope. The session index files it there too, although Claude Code keeps its transcript in a folder of its own; sessions that an earlier version filed under that folder's name are corrected once, at the next `lore index`, `search` or `ask`.

Edit an existing entry by naming it with `--match`, a case-insensitive substring that must hit exactly one entry:

```sh
lore memory replace --scope project --match "<substring>" "<new fact>"
lore memory remove --scope project --match "<substring>"
lore filemap replace --match "<substring>" <path> "<purpose>"
lore filemap remove --match "<substring>"
```

You can edit these files yourself. Each item of a list is one entry, whether it starts with `-`, `*`, `+` or a number, and a wrapped line belongs to its item. LORE writes an entry as one `- ` line and sorts them. Headings and other text are no entries: they are not shown to a session, and the next write leaves them out, after it has kept the file as it was as `<file>.bak-<id>`.

The match is only ever the flag; positional words are the new text (memory) or path and purpose (file map). A missing or empty `--match`, or a positional the command does not take, is `invalid_request`. A match that hits no entry is `match_not_found`; one that hits several is `match_ambiguous` and changes nothing — use a longer substring, or the whole text of the entry, which always names it. Replacing an entry with one that is there already leaves one of them. A file that is over its cap takes writes that make it smaller. What looks like a secret is stored as `[REDACTED:…]`. A path with such a part no longer names one file, so its row in the file map never replaces another one. `review_changed` is reserved for a reviewed snapshot that changed underneath you.

A change to memory, the file map, a proposal or a skill is on disk before it is in the sync log. If another process keeps the store locked meanwhile, the change still counts as applied: LORE keeps it in `.sync/unlogged/` below `LORE_ROOT` and logs it with the next such change, or before the next pull, push, export or seed.

`lore index` and `lore search` read Claude transcripts from `~/.claude/projects` and native Codex transcripts from `${CODEX_HOME:-~/.codex}/sessions`. Both use the same project-scoped FTS5 index. Search hits and `lore session` display the source engine; it is provenance, not a separate memory scope. Codex sessions use ids prefixed with `codex:` in LORE. LORE records what each native Codex transcript held (a session, nothing, or too much to index) with its size, time and inode, and reads it again only when one of them changes or with `--force`. DOXA's Codex transcripts are already indexed in Claude-shaped form, so their matching native Codex rollouts are skipped when DOXA's thread sidecar is present. Override the native directory with `LORE_CODEX_SESSIONS_DIR`.

A damaged or odd transcript costs only itself. A line that is not valid UTF-8 is skipped like a line that is not JSON, and the rest of the file is indexed; a last line that ends inside a character is read again once it is complete. A file that cannot be used is left out, the run goes on, and what was indexed from it before stays. `lore index` counts these files under `refused` and names the first 20 under `refused_files`; `lore doctor` shows the list of the last run under `index_refused`:

| Reason | What it means |
| --- | --- |
| `bad_name` | The name is not a session id, for example the copy `<id>.bak.jsonl` or `notes 1.jsonl`. Move the copy out of the project folder. |
| `unsafe_path` | A second hard link, another owner, or a source folder that is a symlink. LORE does not read such a file. |
| `unreadable` | No permission, or a read error. |
| `too_large` | More than 256 MB, a line over 8 MB, or more than 20,000 messages. |
| `changed` | It was cut while LORE read it. The next run reads it again. |
| `bad_content` | It has lines that are not text and no single record. |

While `lore index` writes, it lets go of the store after about 0.2 seconds each time, so that sessions and hooks can write in between. When the index cannot be refreshed at all, because another process holds the store or a write fails, `lore search` and `lore ask` answer from what is indexed already. Both say so on stderr (`session index not refreshed (timeout)`), and `lore ask` also has `index_stale` with the reason in its JSON; `lore search` still prints a bare array. The same note appears when a whole source, such as the Codex folder, cannot be listed. An invalid query is still an error.

oh-my-pi sessions come from `~/.omp/agent/sessions`, or from the folder oh-my-pi itself uses under `OMP_PROFILE`, `PI_CODING_AGENT_DIR`, `PI_CONFIG_DIR` or `$XDG_DATA_HOME/omp`; `LORE_OMP_SESSIONS_DIR` overrides it. They keep their own ids. LORE indexes the user's prompts and the agent's answers, and leaves out its own snapshot and the messages oh-my-pi adds itself. Task subagent sessions are left out. A rewind, edit or retry starts a session with entries copied from its parent, and LORE indexes only what follows them; a `/fork` copy carries no such boundary, so its copied history is indexed again with the new session.

The same pass indexes each tool call: its tool name and scrubbed arguments (the command, path, pattern, URL, plan or to-do items, never a file body) go into a separate, local action index, with its scrubbed output when that has at most 2,000 characters. Every result also stays in the transcript behind the byte range and SHA-256 of the line that holds it. `lore search` and `lore ask` list matching calls after the matching messages, up to half as many, each with its `call_id`. `lore ask` takes up to 24 messages and 12 calls, and a snippet repeated across sessions only once, so repeated chatter cannot fill the list. It looks for messages with the words of the question that are not filler ("what", "did", "the"; numbers, words in capitals, identifiers, paths and anything in quotes always count), shows up to 1,200 characters around the match for the best 8 and a passage of 64 tokens for the others, without the `[ ]` marks of `lore search`, whose short snippets are unchanged. Words are whole words in any script, and `Prüfung`, `PRÜFUNG` and `Prufung` find each other; a text without spaces between its words, such as Chinese, is one word up to the next punctuation mark. Each hit keeps its `session_id`: `lore session <id> --grep <term>` shows the rest. Three kinds of output are not indexed: reads of files and web pages (`Read`, `WebFetch`, `cat`, `head`, `sed -n` and similar), because a stale copy would compete with the source; commands that can print secrets; and LORE's own queries. `lore session <id> --actions` lists a session's calls in order with their outcome; `lore session <id> --call <call_id>` reads one result back, scrubbed and cropped to 16,000 characters, and reports `changed` or `missing` instead when the transcript no longer holds the indexed bytes; `lore events` lists a session's decisions, actions and results in order, links a decision to the actions that share its stated reason (`explains` on the decision, `decision_id` on the action), and, with `--verify`, re-reads their transcript lines the same way; `lore search --actions <terms>` searches the calls only, current project first. Antigravity's `Stop` hook indexes the calls in its transcript the same way, named `step-N` after the step that holds each result. Action rows are never written to `msg` and never sync. For Claude Code sessions the index also keeps the scrubbed text the assistant wrote before each call, in the same action row and under the same rules. A gate can add facts no transcript holds, such as a KPI sample or an amendment to the plan, with `lore events append --session ID --kind check|amendment --writer NAME` and one JSON object on stdin: at most 4,096 bytes, nested at most 4 levels deep, at most 2,000 events a session, every string and key scrubbed (a 40-character or 64-character hex id comes back as `[REDACTED:hex]`; a 7-character short id does not). `lore events` lists them as `check` and `amendment` events with their writer and caller class; they are local only (not searched, synced or injected), and nothing in them is ever an input to a gate verdict, because any process that can run the command, the watched agent included, can append one. A gate reads events with `lore events --json` and never from the SQLite file. [Tool evidence](tool-evidence.md) explains when an excerpt of a result is copied into the store, and [what `lore events` shows and how events are appended](tool-evidence.md#events). [Retention](retention.md#event-log) says when events are removed.

- A project-scoped fact defaults to the repo it was learned in. When a session is clearly about a different repo (reviewing another repo's PR, discussing a plugin from its consumer), the reviewer can name that project explicitly; a resolvable name retargets the write and shows as a cross-project note in `/lore:pending`. An unresolvable name stays filed under the session's own project rather than guessing, flagged the same way.
- `lore memory move --scope project --match "<substring>" --to <slug>` relocates an already-mis-scoped entry, cap-enforced on the destination like any other write.

**Machine memory** holds what is true of one *box* rather than of the person or the repo: a driver workaround, a kernel or sandbox capability, a tmpfs size, where a tool happens to be installed. Those used to default into user memory, which is asserted on every machine you work on — so a laptop's Wi-Fi quirk was stated as fact on the workstation, and since 0.55.0 it travelled there too.

- The scope is keyed by **host name**, not by sync's `machine_id`: the subject of a machine fact is a box a human names, including boxes lore has never run on (`--host gpu-box` files a note about one you only ever ssh into).
- **Only the current host's file is injected.** Other hosts cost one pointer line in the snapshot and are read on demand with `lore memory show --scope machine --host <name>` — the same pull-on-demand discipline as the file map. A fleet must not cost context every session.
- **Machine memory does not sync.** The wire encodes a memory op's scope entirely in `project_key` (`null` means user), so a machine op has no correct shape: `null` files a single box's quirk into every machine's `USER.md`, and a resolved key invents a project named after a host. It stays on the store that learned it until the receiver can name the scope. A machine-scoped *proposal* does cross, carrying the host it names, so approving it elsewhere files it under that host and never injects it there.
- **Migration:** `lore memory move --scope user --match "<substring>" --to-machine <host>`. The host is spelled as you like (`MyLaptop.local` and `mylaptop-local` are one). `lore doctor` lists files that an earlier version named after another spelling under `misnamed_machine_files`. Nothing is reclassified automatically — a sweep guessing which user entries are "about this box" would be a model deleting from your memory unsupervised. The *removal* propagates as a sync op, so the fact stops being asserted on the machines it already reached; the arrival does not, so it lands only where it is true.
- `lore project move <old> <new> [--dry-run]` re-files a whole project identity: beliefs (a verbatim duplicate the destination already holds is superseded by it), evidence, the session index, staged proposals, `MEMORY.md` and the file map. Use it when a checkout moves on disk — its slug is its path, so the old one is dead the moment the directory is. `<old>` may also be a bare belief subject (`finch-releases`), folded into the project it is about. Reading the transcripts again with `lore index --force` leaves these sessions where they were moved to, as long as the old directory is gone.
- A linked git worktree shares the memory of its main checkout. LORE takes a folder for one only if the main repository lists it (`.git/worktrees/<name>/gitdir`), as `git worktree add` records it. After moving a worktree by hand, `git worktree repair` updates that record; until then the folder counts as a project of its own.
- Between machines a project is named by its `origin` remote, or by its path where there is none. The first session start in a checkout records that name. What arrives for a project before it has a checkout here waits in a `sync-…` folder that no session reads: `lore doctor` lists it under `synced_without_checkout`, and `lore project move sync-… <path of the checkout>` files it there, with everything that arrives under that name later. An entry that does not fit stays in the `sync-…` folder and in that list, with a `project_key` of `null`; make room and run the same command again.

The snapshot injects at `SessionStart`, after `/clear` and compaction, and again whenever its content changes — `UserPromptSubmit` hashes it each prompt and re-sends only on a difference (`LORE_REFRESH_ON_CHANGE=0` opts out). It carries the user and project scopes, this host's machine memory when it has any, a one-line file-map pointer, and the top user-model beliefs as a labeled interaction-model section.

## Session end → proposal → approval

```mermaid
flowchart TD
    S["Session ends<br/>(or PreCompact, or LORE_REVIEW_SECS mid-session)"] --> W["Detached worker: scrubbed digest"]
    W --> D["Deriver (small model)<br/>the session's own CLI, no hooks, no tools"]
    D -->|"≤10 conclusions, ungated"| B[("Belief store<br/>SQLite + evidence trails + FTS5")]
    D -->|"≤5 memories · ≤5 file-map rows · ≤1 skill"| P[/"pending/"/]
    B --> DR["Dreamer (sonnet):<br/>merge · supersede · promote"]
    DR -->|"reconciled"| B
    DR -->|"well-evidenced belief"| P
    P -->|"/lore:approve"| M["USER.md · MEMORY.md · filemap<br/>~/.claude/skills/&lt;name&gt;"]
    P -->|"/lore:reject"| A["pending/archive/"]
```

The worker runs detached and interrupts nothing. `lore doctor` shows under `background_review` when the last one finished and why the last failed one did. A Claude Code session is reviewed in the project it was started in, also when it has changed its folder since. A desktop notification follows, and the next session opens with the pending count. `/lore:pending` shows each proposal with a keep/reject/merge opinion the agent may state but never act on. Both verdicts leave a trail in `pending/archive/`.

## Skills earn their keep, then lose it

Memory records what happened. Skillification records *how it was done* — and keeps score.

```mermaid
flowchart TD
    F["THE FUMBLE SIGNAL<br/>same command retried with new flags,<br/>E: errors, then one that works"] --> R["Review proposes ≤1 skill/session<br/>body = the exact working T: commands<br/>+ the pitfalls the E: lines exposed"]
    R --> P[/"pending/"/]
    P -->|"/lore:approve"| I["~/.claude/skills/&lt;name&gt;<br/>tagged lore-learned"]
    I --> U["A later session invokes it"]
    U --> J["Next review judges that run<br/>success · failure · unclear<br/>explicit evidence only"]
    J --> T[("skill_usage.json<br/>uses · ok/fail · reason<br/>+ repo HEAD per outcome")]
    T -.->|"still working"| U
    T -->|"hard failure at a HEAD that<br/>used to succeed (1 outcome)<br/>· ambiguous (2)"| UP["update proposal<br/>full corrected body"]
    T -->|"beyond repair (3)"| RT["retire proposal"]
    UP --> P
    RT --> P
    RT -.->|"approved"| X["skills-retired/"]
```

Four rules keep the loop honest:

- **Only verified recipes.** The digest tags every tool call (`T:`) and tool error (`E:`), so review proposes a body built from commands that actually ran green. A plan nobody executed is not a recipe.
- **Runbooks, not one-liners.** Three steps or more, environment-specific flags, ordering constraints. A single-command fix becomes a memory line instead.
- **Silence is not an outcome.** A run counts as success or failure only when the digest shows the result — the user confirmed it, tests passed, an error traced. Abandonment records nothing, so the track record never fills with noise.
- **Drift ≠ rot.** Every outcome carries the repo HEAD it happened at. When a skill starts failing, a HEAD that moved between the successes and the failures says *the codebase changed*, not *the recipe is wrong* — and the gate reads that trail before it proposes anything.

`/lore:status` prints each learned skill with its record. Every install is diffed before it is written — an `update` against the installed file, a first install against nothing, because that is the case where the whole file is about to become instructions a future session runs. Approve a `retire` and it moves to `skills-retired/` rather than vanishing.

## The belief gate sits on read, not on write

The deriver writes beliefs straight to SQLite, ungated. The gate sits on the read side instead:

- **World beliefs** — projects, systems, environment — reach the agent only on demand: `/lore:ask`, or `lore consult` at act time (opt in with `LORE_CONSULT=1`). Consult splits results into **STEER** (at least three calibration-eligible outcomes, may shape the decision) and **CITE ONLY** (deriver-claimed — mention, never follow).
- **User-model beliefs** (`subject: user-model`) ride into the snapshot openly, labeled uncalibrated. They shape tone and approach, never authorize an action, and stamp `last_referenced` so the influence stays auditable.

**`user` and `user-model` are separate channels.** A preference the user stated goes to `user`, where a later session may act on it; a pattern the reviewer inferred from behaviour goes to `user-model`, which authorizes nothing. A conclusion already covered by the other channel is dropped before it is written. Rationale, the channel rule, and the containment check behind the drop logic: [`user-model-channel-separation.md`](user-model-channel-separation.md). `lore crosscheck` lists cross-channel near-duplicate pairs, read-only, for a human to resolve.

LORE measures confidence instead of asserting it: `lore stats` prints per-bucket empirical precision from the outcomes ledger, and shouts UNCALIBRATED below 100 outcomes.

`lore audit` samples active beliefs for review. `MATCH` and `NO_MATCH` describe a path or literal token in the current environment. Record verified claim outcomes with `lore outcome`. The audit reports historical heuristic outcomes. LORE keeps those entries in the ledger and excludes them from calibration and the STEER threshold.

**The cost, plainly.** A belief goes live the moment the deriver writes it; no human sees it first. Beliefs unreferenced for 45 days go dormant (`LORE_BELIEF_DORMANT_DAYS`; confidence ≥0.95 exempt) and two recorded contradictions retire one — but nothing re-verifies a claim that keeps getting cited. Read the store yourself now and then:

```sh
lore belief list                  # everything active, newest first
lore belief search "rebase"       # FTS over claims and evidence
lore belief show 42               # one belief, its evidence trail, its history
lore belief retract 42            # remove one that has gone stale
lore consult "deploy process"     # STEER if calibrated, else CITE ONLY
lore dream --dry-run              # what the reconciler would merge, spending nothing
lore crosscheck                   # user vs user-model near-duplicates, read-only
```

## The write gate: who is allowed to write directly

Curated memory and beliefs are injected straight into the model's context —
LORE's highest-trust surface. Every CLI write (`memory add|replace|remove|move`,
`belief add|retract`, `filemap add|replace|remove`) is classified by who is
calling. Rationale, the measured classification signals, and the gate's
limits: [`write-gate.md`](write-gate.md).

| Caller | How it is recognised | What happens |
|---|---|---|
| **interactive** — the agent's own Bash tool call | `AI_AGENT=claude-code_<v>_agent` | applies immediately (the intended path) |
| **terminal** — a human in a shell | no Claude Code in the env, stdin is a tty | applies immediately |
| **hook** — a command Claude Code ran as a hook | `AI_AGENT=..._harness`, or `CLAUDE_PROJECT_DIR` set without the agent marker | **stages in `pending/`** |
| **detached** — cron, a daemon, a script | no Claude Code, no tty | **stages in `pending/`** |

A staged write lands in the same `pending/` pile as every reviewer proposal —
applies with `/lore:approve`, archives unapplied with `/lore:reject`.
`/lore:pending` marks these rows with the context that wrote them.

One more caller may answer a review: a Claude Code plugin's child that was
handed the terminal, as LORE's [side panel](panel.md) does.
`lore approve <id>`, `lore reject <id>` and `lore belief decide <id>` accept it
at their own `a`/`r`/`c` prompt when `AI_AGENT=claude-code_<v>_harness`, stdin
and stderr are its controlling terminal, and no agent-shell, hook, Codex or omp
marker is set. Every other command treats it as the hook row above. Keys typed
before the question are dropped, and a failure waits for Enter. Like the rest of
this gate the check is advisory: a process that clears its markers and opens a
terminal of its own passes it.

Native review UIs can use `lore_core.pending.record_full_review(pid, sha256,
inode)` after showing the complete raw proposal and receiving an explicit
human confirmation, then call `resolve_reviewed(pid, sha256, inode,
"approve" | "reject")` for one proposal. The latter atomically moves the
pending name into a private claim, verifies the claimed bytes and inode, and
applies only that parsed item. A new proposal under the original ID is left
untouched. Sync proposals require the full-review marker before approval.
`PendingResolutionError.code` is a stable refusal code; `applied=True` means
the curated approval landed but the archive failed, so a UI must report a
partial completion and must not retry automatically. An archive failure or
interrupted process may leave a claimed file in `pending/.claimed/` for manual
recovery. The API never accepts a caller-supplied proposal body.

**The gate is advisory** — forgeable via `AI_AGENT=..._agent` or
`LORE_WRITE_GATE=off` — and does not distinguish a skill or a subagent from
the interactive agent, since those carry the same marker. It stops writers
not actively trying to evade it: a plugin's hook, a third-party script, a
cron job.

**Provenance holds regardless.** Every entry records how it got in —
`approved`, `interactive`, `terminal`, `derived`, `dream`, or `unknown` for
anything that predates 0.36.0 — and the snapshot carries the counts per scope:

```
## Project memory (3120/8800 chars (35%)) — my-repo — provenance: 12 approved, 6 interactive, 9 unknown
```

`lore provenance` lists it per entry; beliefs show `via derived` /
`via approved` in `lore belief list|show`.

User memory remains one shared `USER.md`, and each repository has one project
`MEMORY.md`, regardless of which agent wrote a fact. The snapshot adds
`[source: codex]` or `[source: claude]` after a fact when its originating
engine is known; the file and its scope are unchanged. Set `LORE_ENGINE` for
direct integrations, or include `source_engine` in a staged memory item.
The label travels with signed memory sync operations, including manual bundles.
Older facts and operations retain unknown engine provenance.

## Where the agent looks

```mermaid
flowchart LR
    A["1 · Snapshot<br/>already in context"] -->|miss| B["2 · File map<br/>lore filemap show"]
    B -->|miss| C["3 · Belief store<br/>lore ask · belief search"]
    C -->|miss| D["4 · Session index<br/>lore search · session --grep"]
    D -->|miss| E["5 · Re-derive<br/>or measure fresh"]
```

The snapshot states this order as a rule: never re-measure what steps 2–4 already hold.

## Configuration

Every value below is optional and lives in `~/.claude/settings.json` → `"env"`, where hooks and commands both see it. `lore config set <VAR> <value>` and `lore config unset <VAR>` write that block for you (`LORE_*` only). Some settings only a person can set or unset, in a terminal of their own: the programs LORE starts (`LORE_*_BIN`, `LORE_RS`, `LORE_NATIVE_CACHE`), the write gate (`LORE_WRITE_GATE`), and who gets your memory and whose changes are applied (`LORE_SYNC_URL`, `LORE_SYNC_AUTH`, `LORE_SYNC_TOKEN`, `LORE_SYNC_HMAC_KEY`, `LORE_SYNC_PEER`, `LORE_SYNC_PEER_SECRET`, `LORE_SYNC_PEER_AUTH`, `LORE_SYNC_PEER_ALLOW`, `LORE_TEAM_*`). For an agent or a hook these answer `untrusted_write` and change nothing. To change one, open a terminal outside the agent and run for example `lore-rs config set LORE_SYNC_URL https://hub.example`. Hook-read switches apply from a session's next hook fire; a restart refreshes everything.

| Variable | Default | Meaning |
|---|---|---|
| `LORE_ROOT` | `~/.claude/lore` | all state: memory files, `state.db`, pending, logs |
| `LORE_PROJECTS_DIR` | `~/.claude/projects` | where the indexer looks for transcripts |
| `LORE_USER_CAP` / `LORE_MEMORY_CAP` | 9000 / 8800 | curated memory caps, in chars |
| `LORE_CLUSTER_BLOCK` | 0.30 | `pending --cluster` blocking threshold; lower keeps more candidate pairs |
| `LORE_CLUSTER_MODEL` | `haiku` | model that splits blocked clusters into same-fact groups; `off` keeps the lexical grouping |
| `LORE_FILEMAP_CAP` | 4400 | file-map cap, in chars (~55 rows) |
| `LORE_MACHINE_CAP` | 4400 | machine-memory cap, in chars, per host |
| `LORE_MACHINE_HOST` | `hostname` | this host's machine-memory key; override when the hostname is not the name you use |
| `LORE_REVIEWER` | `auto` | who runs reviews: `auto` (the harness that wrote the session), `claude`, `codex`, `antigravity` or `omp` |
| `LORE_CODEX_MODEL` | `gpt-6-luna` / `gpt-6.2-astra` | model for reviews that run through `codex`: extraction / reconciliation |
| `LORE_ANTIGRAVITY_MODEL` | `gemini-4-hydrogen-low` / `-medium` | model for reviews that run through `agy`: extraction / reconciliation |
| `LORE_OMP_MODEL` | oh-my-pi's default model | model for reviews that run through `omp`, both roles |
| `LORE_REVIEW_MODEL` | unset | umbrella override for both headless roles, for `claude` only |
| `LORE_DERIVER_MODEL` | `haiku` | extraction — the easy role, for `claude` only |
| `LORE_DIAGNOSTIC_TRACES` | unset | `1`: capture local action/observation traces for admitted native reviews; [evaluation workflow](skill-evaluation.md) |
| `LORE_DREAMER_MODEL` | `sonnet` | belief reconciliation and promotions — the judgment-heavy role, for `claude` only |
| `LORE_DIALECTIC_MODEL` | session default | model for the `/lore:ask` subagent in Claude Code; the Codex skill asks for `gpt-6.2-astra` |
| `LORE_REVIEW_MIN_MESSAGES` | 3 | skip review below this many user messages |
| `LORE_DIGEST_LAST_N` | 500 | newest messages considered for the digest |
| `LORE_DIGEST_TOTAL_CAP` | 250000 | chars kept for the whole digest |
| `LORE_MEMORY_PROPOSAL_CAP` | 3 | memory proposals one review may stage — the ceiling the prompt states *and* staging enforces |
| `LORE_DUP_CONTAINMENT` | 0.60 | share of a claim's words another belief must hold for the dreamer to compare the two, and for an inferred `user-model` claim to be dropped in favor of a stated `user` one |
| `LORE_CLAUDE_BIN` | `which claude` | `claude` binary for the worker |
| `LORE_CODEX_BIN` | `which codex` | `codex` binary for the worker |
| `LORE_ANTIGRAVITY_BIN` | `which agy` | `agy` binary for the worker |
| `LORE_OMP_BIN` | `which omp` | `omp` binary for the worker |
| `LORE_SKILLS_DIR` | `~/.claude/skills`, or `$LORE_ROOT/skills` under a non-default `LORE_ROOT` | where approved skills install — a link to a folder of your own, such as a dotfiles checkout, is followed. Claude Code always reads `~/.claude/skills`, so the default `LORE_ROOT` keeps installing there; a scratch/test root installs under itself instead, never into the real one, unless this is set explicitly |
| `LORE_CODEX_SESSIONS_DIR` | `${CODEX_HOME:-~/.codex}/sessions` | native Codex rollout directory for session search indexing |
| `LORE_OMP_SESSIONS_DIR` | `~/.omp/agent/sessions`, or the folder of an oh-my-pi profile | oh-my-pi session directory for session search indexing and reviews |
| `LORE_DIAGNOSTIC_RETENTION` | unset | opt-in automatic cleanup of unreferenced diagnostic traces after capture; see [retention](retention.md) |
| `LORE_DIAGNOSTIC_RETENTION_MAX_AGE_SECONDS` | `2592000` | maximum diagnostic age; a mandatory 24-hour protection floor and evidence references take precedence |
| `LORE_DIAGNOSTIC_RETENTION_MAX_COUNT` | `1000` | soft trace-count target; recent and protected traces remain |
| `LORE_REFRESH_ON_CHANGE` | `1` | re-inject the snapshot the prompt after its content changes; `0` opts out |
| `LORE_REFRESH_SECS` | unset | optional periodic floor for that refresh (change-detection needs no setting) |
| `LORE_REVIEW_SECS` | unset | mid-session deriver: spawn a detached incremental review at most this often; unset = SessionEnd/PreCompact only |
| `LORE_BELIEF_DORMANT_DAYS` | 45 | beliefs unreferenced this long go dormant (confidence ≥0.95 exempt) |
| `LORE_INCLUDE_DORMANT` | unset | `1` puts dormant beliefs back in every evidence pack |
| `LORE_DEFER_DREAM` | unset | hold back per-review reconciliation; run `lore dream` once instead (set this for batches) |
| `LORE_MOTD` | `banner` | `banner` = wordmark, stats box and crab; `line` = one compact line; `0` = pending notice only (never suppressed) |
| `LORE_MOTD_COLOR` | auto | `1`/`0` forces color on or off; a captured hook stays plain automatically |
| `LORE_NOTIFY` | auto | desktop notification when proposals stage (`notify-send`); `0` disables |
| `LORE_NOTIFY_ICON` | `assets/logo.svg` | icon-theme name, or a path that exists |
| `LORE_AGENT_ID` | `main` | names the deriving agent; lands on proposals as `derived_by` and on every skill outcome |
| `LORE_SCOPE` | `all` | default tier for `snapshot`/`inject`: `user`, `project` or `all` |
| `LORE_SHORT_ANSWERS` | unset | `1` asks the model for short replies, `caveman` for fragments instead of sentences. The request is part of the memory snapshot, so `LORE_DISABLE_INJECT` turns it off too. Code, commits, documents and warnings keep their normal form |
| `LORE_STREAM_INDEX` | unset | `1` streams the growing transcript into the index every prompt |
| `LORE_CONSULT` | unset | `1` enables act-time `lore consult` |
| `LORE_DISABLE_INJECT` | unset | snapshot off; manual `lore snapshot`/`inject` keep working |
| `LORE_DISABLE_INDEX` | unset | indexing off; the existing index still serves search |
| `LORE_DISABLE_REVIEW` | unset | SessionEnd + PreCompact review off; explicit `lore review` still runs |
| `LORE_DISABLE_PRECOMPACT` | unset | PreCompact review off on its own; SessionEnd keeps running |
| `LORE_DISABLE_BELIEFS` | unset | belief store off; the deriver prompt drops the conclusions channel, `ask` serves memory + search |
| `LORE_DISABLE_SKILLS` | unset | skillification off; skill proposals drop unstaged with a log line |
| `LORE_WRITE_GATE` | `on` | `off` lets non-interactive callers write directly again (pre-0.36 behaviour). An escape hatch for your own automation — advisory, not a control: anything able to set it can equally forge the signals the gate reads |
| `LORE_SYNC_URL` | unset | hub base URL; unset means sync is off entirely |
| `LORE_SYNC_TOKEN` | unset | this machine's bearer token — written by `lore sync login` |
| `LORE_SYNC_AUTH` | `token` | `token` (bearer) or `tailscale` (identity header injected by `tailscale serve`) |
| `LORE_SYNC_HMAC_KEY` | unset | shared integrity key, set on every machine of one account, never sent. Stored in `settings.json`, which lore keeps at `0600` |
| `LORE_MACHINE_ID` | persisted uuid4 | this machine's identity in the op log; honoured only at first creation. The hostname is a label, not the id. |
| `LORE_SYNC_CLASSES` | `memory,filemap,beliefs,pending,skills,sessions` | which classes are **sent and applied** — a class left out is neither appended here nor applied from a peer; `transcripts`, `tabsets`, `worktrees`, `skill_usage` are opt-in |
| `LORE_SYNC_TIMEOUT` | 15 | seconds per hub call |
| `LORE_SYNC_PULL_AT_START` | `1` | detached pull at SessionStart; `0` turns it off |
| `LORE_SYNC_PULL_SECS` | 120 | floor between those pulls, so a resume/clear/compact storm does not fan out |
| `LORE_SYNC_PUSH_AFTER_REVIEW` | `1` | detached push to the hub when a background review ends; `0` turns it off |
| `LORE_SYNC_PEER` | unset | Transport B: a comma list of tailnet nodes to pull from directly. A bare name (`workstation`) means `http://workstation:<port>`; a full URL is used as written, which is the `tailscale serve` form |
| `LORE_SYNC_PEER_PORT` | 8765 | port `lore sync serve` binds and a bare peer name dials |
| `LORE_SYNC_PEER_AUTH` | `tailscale` | authenticated native serving requires a configured shared secret plus an identity header; `none` explicitly enables unauthenticated serving and is required before binding outside loopback |
| `LORE_SYNC_PEER_ALLOW` | unset | comma list of tailnet logins `lore sync serve` will answer; unset means any asserted identity with the configured shared secret. Not enforced at all under `LORE_SYNC_PEER_AUTH=none`, and the banner says so |
| `LORE_SYNC_PEER_SECRET` | unset | shared string required as `Authorization: Bearer <secret>` on every authenticated request, in addition to the identity header. Set it on the listener and on every machine that pulls from it. Never printed or logged |
| `LORE_SYNC_PEER_LOG` | unset | `1` logs one line per served request to stderr |
| `LORE_DISABLE_SYNC` | unset | stage kill switch: no op is appended and nothing syncs |
| `LORE_SKIP` | unset | any value no-ops every hook — the master off-switch above all stage switches |

A disabled stage exits silently rather than failing, and drops its channel from the deriver prompt entirely — a model told about a channel will fill it.

## Sync — one memory on every machine

Off until `LORE_SYNC_URL` is set. With it set, every write to a synced class appends an op to a local log, and `lore sync` moves those ops through a hub so the laptop, the workstation and a cloud sandbox end up with one memory instead of three. The merge rules live here, in `lore_core`; the hub stores ops and never interprets one.

| Command | What it does |
|---|---|
| `lore sync` | pull, then push |
| `lore sync status` | machine id and label, unpushed count, classes on/off, waiting, unverified, quarantined and refused operations, conflicts, peer cursors. No network call. |
| `lore sync push` | send this machine's own ops from the peer cursor, page by page. `--from <seq>` re-sends from there instead (`--from 0` re-seeds a hub that lost its data). |
| `lore sync pull` | drain everything past the cursor — from the hub and from every configured peer — sort into canonical order, apply, then advance each cursor. A large history is received, applied and saved in parts of at most 128 MiB, so an interrupted pull continues after the last part. `--peer <name>` pulls from that one peer alone. |
| `lore sync bootstrap` | fill a fresh `LORE_ROOT` from the hub, or from `--peer <name>`. Refuses a populated one and says what is in it; `--merge` proceeds as an ordinary pull. |
| `lore sync serve` | Transport B: serve this machine's op log to a peer. Pull side only, loopback unless told otherwise, and started by nothing but this command. |
| `lore sync login <token>` | store this machine's bearer token in `settings.json` → `"env"`. The token is never echoed. Only from your own terminal, not through an agent. |
| `lore sync classes [+class\|-class]` | show or edit `LORE_SYNC_CLASSES` |
| `lore sync export <new-file>` | write a private, signed bundle of portable content ops for manual offline transfer; never overwrite a file |
| `lore sync import <file>` | validate and merge an offline bundle through the normal sync apply engine |
| `lore sync resign [--apply] [--replace-foreign-key]` | sign this machine's own unsigned ops with the current `LORE_SYNC_HMAC_KEY` — for a log that grew before the key existed. Dry run by default; reports how many ops are unsigned, signed with the current key, signed with a different key, or malformed, and how many would be resigned. `--apply` writes, after backing up `state.db` next to itself with a timestamp. Never signs another machine's ops. An op signed under a different key is reported and left alone unless `--replace-foreign-key` is also given. |
| `lore sync seed [--apply]` | back-fill the op log for portable state (memory, file maps, beliefs, skills) this store held before the log ever ran — the op log records CHANGES since it started, not a snapshot of what already existed. Dry run by default; reports, per class, how many ops would be appended. `--apply` writes one op per piece of state the log cannot already reproduce, after backing up `state.db`. Idempotent: a second `--apply` appends nothing. Never seeds `pending` (a human-review queue, not curated truth) and never touches machine memory. Respects `LORE_SYNC_CLASSES`. |

Manual transfer needs the same `LORE_SYNC_HMAC_KEY` on both machines but no hub, peer, or token. Export copies signed ops from the local log for the enabled portable classes: memory, file maps, beliefs, pending proposals, and skills. Machine memory never enters the op log. Session indexes, transcripts, tabsets, worktree records, credentials, local machine configuration, and peer cursors are excluded; each op retains its author machine id for deduplication. Move the bundle file yourself, then import it on the destination. The complete bundle count and digest are checked before any op is applied; each op's MAC is then checked by the normal receiver. A bad MAC is staged as unverified, and conflicting writes follow the usual pending/conflict rules. Re-import is idempotent. The bundle contains personal content, so handle it as a private file.

If export refuses an op as unsigned — a log that grew before `LORE_SYNC_HMAC_KEY` was ever set — run `lore sync resign --apply` first. It only signs ops this machine authored, so an unsigned op that belongs to another machine is reported and left standing; export will still refuse that one.

If a store curated memory, beliefs, skills, or a file map for a while before the sync log (or the key) existed at all, `sync resign` alone is not enough: it can only sign ops that are already in the log, and pre-log state has no op to sign. Run `lore sync seed --apply` after resigning — it appends exactly the ops the log is missing, one per piece of state, so export (and a fresh peer's bootstrap) ship the store as it stands today rather than only the fragment written after sync was switched on.

A pull runs detached at SessionStart and never on the prompt loop. A push runs detached when a background review ends, whatever became of the review: one at a time, page by page, for at most about ten minutes. It saves how far it came after every page, so an interrupted push goes on from there next time. Both are silent when the hub is unreachable — ops accumulate and the next push drains them. `lore sync status` shows why the last push failed and when, as `push_error`, until one succeeds; an explicit `lore sync` prints the error. A `409` from the hub means that the client's log has a gap, or that its machine id is in use elsewhere: it is reported with what to do, never retried around, because a lost op means a store that is no longer a function of its log.

#### A machine id that is already in use

`machine_seq_conflict` means that the hub holds other operations under this machine's id and numbers. Either two stores use one `LORE_MACHINE_ID`, or a store was rebuilt with its old id and could not take over the old numbering: `lore sync bootstrap` continues it only from operations whose signature verifies, because anybody can write an unsigned one. Nothing is lost locally, but nothing more is sent. The store needs an id of its own:

1. `lore sync export beliefs.json` saves the signed operations of this store.
2. Remove `LORE_MACHINE_ID` from the environment and from `settings.json`.
3. Move `state.db`, `state.db-wal` and `state.db-shm` out of `LORE_ROOT` while no session runs, and keep them. Memory, file maps and skills are files and stay.
4. `lore sync pull`, then `lore sync seed --apply`: memory, file maps and skills are logged again under a new id.
5. `lore sync import beliefs.json` brings the beliefs back to this machine, and `lore index` the sessions. `lore sync push` sends what step 4 logged. Beliefs written between the rebuild and now stay on this machine.

A machine that pulls from such a store directly, or imports its bundle, counts what it had to leave out as `conflicting` and names the machine. Nothing is applied twice and nothing is overwritten; what is missing arrives once that store has its own id.

With `skill_usage` enabled, `sync seed` also baselines local legacy counters and
records subsequent per-author observations. The class travels through network
sync and offline bundles only when selected. Shared totals cannot authorize
reviewed skill actions. See [skill usage sync](skill-usage-sync.md).

Ops are signed with `LORE_SYNC_HMAC_KEY`, which every machine of one account holds and the hub never sees. An op whose MAC is missing or wrong is staged as a pending proposal tagged `unverified` and applied by nothing but a human — a memory entry reaches the model's context verbatim, so an op that could be forged is a prompt injection with a persistence layer.

If a pull ran before the key was set, or with a wrong one, set the right key and
run `lore sync pull` again. LORE checks what it holds as unverified, applies what
verifies now, and withdraws those proposals. What you rejected by hand stays
rejected.

An authenticated belief operation with a missing required UID reference is
quarantined after verification. It remains in the signed log and portable
exports, but is never applied or retried; `lore sync status` counts it. An
unknown nonempty UID remains deferred because its insertion may arrive later.
Quarantine does not invent an identity or change the signed payload. If the
author's historical operation is irreparable, write a new reviewed operation
with the correct UID rather than changing the old one. An old immutable hub
copy cannot be replaced in place; a fresh direct-peer pull can replay the
author's retained signed log through the same verification gate.

A verified operation that this machine can never apply, for example because a
field is malformed, is counted under `refused` by the pull and by
`lore sync status`. It stays in the log and does not hold back the ones after
it. If the reason was here and is gone, write the fact again on the machine it
came from. An operation that failed for a passing reason, such as a busy store,
is only under `failed` in the report; the next pull fetches it again.

### Transport B — two machines, no hub

The laptop and the workstation on one tailnet do not need a hub between them. Each runs `lore sync serve`, and each pulls from the other:

```
# on the workstation
lore sync serve                     # loopback, port 8765
tailscale serve --bg 8765           # tailscaled terminates TLS and injects the identity

# on the laptop
lore config set LORE_SYNC_PEER https://workstation.<tailnet>.ts.net
lore sync pull
```

There is no push to a peer — both directions happen as each side pulls, so run the pull on whichever machine is behind (or let the detached pull at SessionStart do it). A peer serves its *whole* log, not only the ops it wrote, so a third machine learns from whichever peer happens to be up. `lore sync status` lists each peer's own cursor.

The wire is the same wire: an op pulled from a peer and an op pulled from the hub are indistinguishable, they sort into the same `(lamport, machine_id, machine_seq)` order, and the same MAC rule applies to both. **A peer is not trusted because it is on the tailnet** — an op whose MAC does not verify is staged, whichever machine handed it over.

Serving is opt-in and never on by default: nothing but `lore sync serve` binds a socket, it binds `127.0.0.1` unless `--bind` says otherwise, and a Tailscale identity header is trusted only on the loopback listener `tailscale serve` forwards to. A non-loopback bind therefore has nothing it could authenticate, and refuses to start until you say `LORE_SYNC_PEER_AUTH=none` in so many words.

What that trust is worth, plainly: the identity header is trusted on loopback because `tailscale serve` is *supposed* to be the only thing that can reach it, and nothing enforces that. Anything running as you can connect to `127.0.0.1` and write the header itself, and can read `LORE_SYNC_PEER_ALLOW` out of the environment to pick a login that is on it — **loopback trust is same-user trust**. The startup banner and `GET /v1/whoami` say so rather than letting "auth: tailscale" imply more. For a credential a co-resident process does not already have, set `LORE_SYNC_PEER_SECRET` to a random string on the listener and on every machine that pulls from it; it is required on every request alongside the identity header, and it is never printed. It does not replace the MAC: the secret says who may *read* this machine's log, the MAC says whose ops may be *applied*.

What Transport B does not do: a cloud sandbox is not a tailnet node and cannot pull from anything; a machine that is off holds its ops until it is on again; and a fresh machine has to be told which peer to start from (`lore sync bootstrap --peer <name>`). Those are the reasons the hub exists, not reasons not to use a peer.

### What an agent may run without asking

`lore setup` adds permission rules to `permissions.allow` in `~/.claude/settings.json`, so that Claude Code runs these commands without a prompt:

| Group | Commands |
|---|---|
| `memory` | `show`, `entries`, `list`, `usage`, `review`, `add`, `replace`, `remove`, `move` |
| `filemap` | `show`, `add`, `replace`, `remove` |
| `belief` | `list`, `search`, `show`, `review`, `edges`, `add`, `retract` |
| `pending` | `list`, `page`, `show` |
| others | `search`, `session`, `ask`, `status`, `doctor` |

Everything else asks first: `approve`, `reject`, `belief decide`, `config`, `sync`, `reset`, `teardown`, `setup`, `project move` and the rest. A slash command of the plugin does not ask for the commands it needs. Each rule names the bare command, for example `Bash(lore memory add *)`: Claude Code puts the plugin's `bin` folder on the PATH of its Bash tool, so the rules survive an update of the plugin.

Earlier versions added `Bash(*/plugins/*/bin/lore *)` instead, which covered every LORE command. `lore setup` replaces it and names it under `replaced_permissions`; `lore teardown` removes both. `lore doctor` shows `broad_permission: true` while the old rule is there, and a `warning` under `lore_on_path` when a bare `lore` is another program or another version than the plugin.

## Hooks

| Event | Runs | Switch |
|---|---|---|
| `SessionStart` (startup, resume, clear, compact) | `lore inject` — the curated snapshot into context | `LORE_DISABLE_INJECT` |
| `UserPromptSubmit` | `lore refresh` — re-inject on content change, plus the mid-session deriver on `LORE_REVIEW_SECS`; `lore index --live` when `LORE_STREAM_INDEX=1` | `LORE_DISABLE_INJECT` / `LORE_DISABLE_INDEX` |
| `PreCompact` (Claude Code, Codex, oh-my-pi) | `lore review` — the same detached worker; compaction does not wait for it, because the transcript keeps the messages it summarizes | `LORE_DISABLE_PRECOMPACT` (or `LORE_DISABLE_REVIEW`) |
| `SessionEnd` (Claude Code, Codex, oh-my-pi) | `lore review` — the detached worker: index the session, digest, deriver, staged proposals, dreamer | `LORE_DISABLE_REVIEW` |

Antigravity has no `SessionEnd`. Its `SessionStart` hook reviews the workspace's finished conversations instead. [When sessions are reviewed](tool-evidence.md#when-sessions-are-reviewed)

oh-my-pi runs these events through the LORE extension rather than hook commands. Its `session_before_compact` event runs `PreCompact`, and `session_shutdown`, `session_switch` and `session_branch` run `SessionEnd` for the session that ended or was left. [oh-my-pi setup](../README.md#oh-my-pi)

## Who reviews

A session is reviewed by the harness that wrote it, so one subscription is enough and the digest goes to the provider that already has the session. oh-my-pi is the exception: its review goes to oh-my-pi's default model, which can belong to another provider, unless `LORE_OMP_MODEL` names the session's.

| Work | Reviewer |
|---|---|
| A Claude Code, Codex, Antigravity or oh-my-pi session | `claude`, `codex`, `agy` or `omp` |
| `dream`, `graph derive` inside Claude Code, Codex or oh-my-pi | that harness |
| The same commands in a plain terminal, and DeepSeek or GLM sessions | the first one installed: `claude`, `codex`, `agy`, `omp` |
| A review DOXA starts | `claude`, unless `LORE_REVIEWER` is set |

`LORE_REVIEWER` names one CLI for everything. LORE never switches to another provider on its own: when the CLI is missing or refuses, the review fails, and `lore backfill` can repeat it. If the configured model is refused, LORE asks once more with the CLI's default model.

A digest quotes transcripts, so every reviewer runs without tools:

- **`claude`** runs with an empty tool list, no MCP servers and no advisor, in a private folder of LORE's own, and saves no session.
- **`codex`** runs `codex exec` with its tools, web search, hooks, plugins and subagents turned off, in a read-only sandbox. It ignores `config.toml`, so a custom model provider set there is not used. It saves no session. LORE reads its `--json` event stream and discards the answer if any item in it is not text, so a tool a later Codex adds under a new name cannot feed a review either.
- **`agy`** runs as an agent with an empty tool list, behind a hook that refuses every tool call. `agy` saves each run, so LORE deletes that conversation afterwards.
- **`omp`** runs `omp -p --mode json` with tools, extensions, skills, rules, context files, LSP, titles and the advisor turned off, with a short system prompt of LORE's own, in a private folder of LORE's own. It saves no session. `--offline` keeps any side call on the review's provider and turns off provider fallback chains; the review itself still calls the model. Without `LORE_OMP_MODEL` it uses oh-my-pi's default model, and `lore config show` lists that as `default`. LORE reads the event stream and discards the answer if a tool event appears in it or a message holds anything but text and reasoning.

`lore doctor` lists the CLIs it found under `reviewers`.

## `lore_core` as a library

The importable half of this repo installs like anything else, for a consumer that wants the memory model in its own process rather than in Claude Code:

```
uv add "lore-core @ git+https://github.com/docwilde/LORE@v0.35.1"
```

Only `lore_core/` is packaged — `bin/`, `hooks/`, `commands/` and `skills/` are plugin assets Claude Code loads by path, not library code. No runtime dependencies: stdlib-only is the promise this page makes, and the empty dependency list is now asserted by a test. No `lore` console script either, because the CLI belongs to the plugin and one machine should not have two of it.

`.claude-plugin/plugin.json` stays the one place the version is written. The build reads it, `lore_core.__version__` reads it, and an installed wheel — which carries no manifest — falls back to its own metadata, built from that same file.

The plugin runs native `bin/lore`; Python packaging is retained for compatibility
library consumers and interoperability tests. Plugin operation does not use
`pyproject.toml` or a Python interpreter.
