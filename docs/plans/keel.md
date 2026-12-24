# Keel: a plan-fidelity Stop gate (PLAN.md schema and decision logic)

Status: v1 is implemented in `rust/keel` (2026-12-19); the user manual is [../keel.md](../keel.md). It has been tested with the built binary against temporary git repositories and has not been run under a real Claude Code. The design was drafted 2026-12-17; the v1 amendment below changes the file layout and adds objectives, KPIs and specs, and where it and a later section differ, the amendment wins. [Decisions taken in v1](#decisions-taken-in-v1) lists what the implementation settled inside this spec.

## Goal and design

Keel, a Stop hook, keeps the agent working while the acceptance criteria in PLAN.md are unmet, and lets it stop only when they pass or a budget runs out. The checks run outside the model, so the agent does not grade its own work.

The agent may adjust the steps of its plan and continue. It may not edit the acceptance criteria or the spec: those change only with human approval, because “adjusting the plan” is where fidelity usually dies (the agent redefines done to match what it did).

**Non-goals**

- Not a memory system. LORE stays the store for beliefs, recipes and evidence.
- Not a model-side long-reasoning mode, and not a sandbox or permission layer.
- Not a guarantee. Judge-model checks are heuristics and are labeled as such.

## v1 amendment: objectives, KPIs, specs and subtasks

The original design gates on acceptance criteria. v1 adds the layer above them: a human states objectives and measurable KPIs, and every piece of work has to be justified by a spec that was approved before it started. The gate checks all of it at each iteration of the loop.

**Iteration.** One evaluation at a Stop event is one iteration. A KPI command can run for seconds, so it cannot run in the 2 s PostToolUse hook; per-call hooks only record events. Each iteration writes one KPI sample per KPI, so the trend is data, not recollection. `keel check` runs the same evaluation by hand without counting against the budget.

### Concepts

| Concept | What it is | Who writes it | After approval |
| --- | --- | --- | --- |
| Objective | A high-level goal in a sentence (`O1`). Holds one or more KPIs | Human, or the agent as a draft the human approves | Frozen |
| KPI | A measured number with a target: a command, how to read its output, a threshold (`K1`) | Same | Frozen |
| Spec | A testable requirement (`S1`) with at least one deterministic check. Its origin is `ticket` (a local file or a GitHub issue, text copied and hashed) or `derived` (from an objective) | Same | Frozen |
| Step | A subtask that implements one or more specs (`T1`) | The agent, through `keel plan` | Changes freely, each change logged |
| Amendment | One row per change to the steps: what, why, iteration | `keel plan`, automatically | Append only |
| Blocker | A reason the agent cannot continue, or a proposed change to a frozen item | The agent | Closed only by a human |

A step is never "done" because the agent says so. It is done when every spec it implements passes at the latest evaluation. This replaces the `steps_done` check kind, which had the weakness the original design noted: the agent ticks its own boxes.

### Files

The original design put the frozen fields in PLAN.md front matter and the steps in the same file. v1 answers open question 5 with two stores and no Markdown parsing:

| File | Contents | Writer |
| --- | --- | --- |
| `keel.toml` in the project root | The contract: title, scope, budget, objectives with KPIs, specs with checks. Committed to the repository | Human, or the agent while no approval exists |
| `.keel/keel.db`, git-ignored | Tables `run` (one row per budget window), `iterations`, `kpi_samples`, `check_results`, `events`, `steps`, `amendments`, `blockers` and `stops` (one row per Stop verdict, including allows) | The gate and the `keel` commands |
| `<state>/<id>/approved.db`, where `<state>` is `$KEEL_STATE_DIR`, else `$XDG_STATE_HOME/keel`, else `~/.local/state/keel` | Every approved contract in full with its SHA-256 and the base commit, and the `off` flag (table `meta`). `<id>` is the first 16 hex digits of the SHA-256 of the project root's canonical path | `keel approve`, `off` and `on` |

Keeping the approved copy outside the repository answers open question 11: a deny rule on the file tools cannot cover `sqlite3` run through Bash, so the control is the hash check, with the full snapshot kept where the agent has no reason to look.

### keel.toml

```toml
keel = 1
title = "Retry failed syncs"

[scope]
allow = ["src/**", "tests/**"]
deny  = ["tests/golden/**"]

[budget]
max_blocks = 8
max_minutes = 90
max_no_progress = 2

[[objective]]
id = "O1"
text = "A transient network failure does not lose a sync"

  [[objective.kpi]]
  id = "K1"
  text = "Passing tests"
  measure = { run = "./scripts/test-count.sh", parse = "number" }
  target = { op = ">=", value = 120 }
  no_regress = true

[[spec]]
id = "S1"
origin = "derived"
objective = ["O1"]
text = "A failed push is retried three times with backoff, then reported"
check = [{ run = "cargo test retry", expect_exit = 0 }]

[[spec]]
id = "S2"
origin = "ticket"
ref = "gh:docwilde/example#12"
ref_sha256 = "<sha256 of text>"
text = "<issue title and body, copied at import>"
check = [{ run = "cargo test --test sync_client", expect_exit = 0 }]
```

**KPI measure.** `run` is a shell command, 60 s by default (`timeout_s` overrides). `parse` reads its stdout: `number` (the last number), `json:/pointer` (a JSON pointer into the output) or `regex:PATTERN` (the first capture group), or `exit` (1 when the exit code is 0, else 0). The target `op` is one of `>=`, `>`, `<=`, `<`, `==`. A nonzero exit status is accepted when the output still parses (`grep -c` exits 1 on a count of 0). A command that times out, cannot start or prints nothing parseable leaves the KPI not measured, which is unmet. With `no_regress`, a sample worse than the best earlier sample by more than `tolerance` (default 0) counts as unmet even when the target holds. "Earlier" means the counted samples (not `keel check` samples) of the current budget window, and for `==` "worse" means farther from the target.

**Check kinds.** `run` (a command and `expect_exit`, default 0, with `timeout_s`) and `files` (`"exists:<glob>"`, or `"scope"`). `judge` is not in v1: its results are heuristic, and the deterministic path has to be measured first (open question 6, deferred). A spec with no deterministic check cannot be approved. A failing, timed-out or unstartable command is unmet, never an internal error. The scope check is built in whenever `[scope]` is present; `files = "scope"` repeats it as a spec check and needs a `[scope]` section.

**Tickets.** `keel import <path.md>` or `keel import gh:OWNER/REPO#N` copies a ticket into a `[[spec]]` stanza with `origin = "ticket"`, its `ref` (`file:<path>` or `gh:OWNER/REPO#N`), its text and the SHA-256 of that text. The text is the file, or the issue title, a blank line and the body, with line endings normalised and trailing whitespace trimmed. Validation fails when the text in `keel.toml` no longer hashes to `ref_sha256`. For GitHub it runs `gh issue view` once, at import, in the human's terminal; no hook ever fetches anything. Checks come from a fenced block tagged `keel` in the ticket body (`check = [{ run = "…" }]`). A ticket without one imports with no checks and cannot be approved until someone adds them. Ticket text is untrusted data: its commands run only after a human has seen them in `keel review`. After approval the text in `keel.toml` is the frozen copy, so a ticket edited later has no effect until a human re-imports and re-approves; `keel import` after approval only prints the stanza (`--print`) and refuses to write.

### The ladder in v1

The ladder keeps the shape of the original: rules 0, 3 and 4 are unchanged, rules 1 and 2 are extended, rules 1a and 1b are added, and rules 5 and 6 are replaced. The hash check still runs before any command in the contract.

| # | Rule | Verdict | Effect |
| --- | --- | --- | --- |
| 0 | Any internal error | `error` | Allow, log, exit 0 |
| 1 | No approved snapshot, `KEEL=0`, or `keel off` | `inactive` | Allow. Nothing is created in the project |
| 1a | The run already passed | `done` | Allow. A passed run stays passed until the next approval |
| 1b | The Stop payload lists `background_tasks` in flight | `waiting` | Allow, not counted; the task's completion starts a new turn |
| 2 | SHA-256 of `keel.toml` differs from the approved snapshot, or the file is missing or unreadable | `tamper` | Block: `keel restore`. Counts as a block, but is not limited by `max_blocks` |
| 3 | An open blocker, a question to the human in the last message, or a permission or policy denial since the last evaluation | `handoff` | Allow |
| 4 | `max_blocks`, `max_minutes` or `max_no_progress` reached | `budget` | Allow, with what was unmet at the last evaluation. No command runs |
| 5 | Every KPI meets its target, every spec passes, every spec is covered by an open step, scope holds | `pass` | Allow; the run is marked `done` |
| 6 | Otherwise | `unmet` | Block with evidence. Counts as a block |

Rule 1 no longer includes a missing `keel.toml`: with an approved snapshot present, a missing file is a tamper (rule 2), because deleting the file would otherwise switch the gate off. Rule 1a precedes 1b and 2 so that a finished run is not re-checked or blocked by later edits. `keel.toml` with no approval is inactive.

**Coverage.** Each spec has to be linked from at least one open step (a dropped step, or one that was split into new steps, does not count). At the first Stop an agent that has not planned gets "Plan: no step for S1, S2. Run `keel plan add --title T --spec S1`.". A session-start and prompt hook (`keel context`) puts the objectives, the KPIs with their last values and the open steps into the agent's context, so the plan is made before the work and not after the first block.

**Question to the human.** The heuristic is that the last non-empty line of `last_assistant_message`, after trailing `*`, `_`, quotes, backticks, `)` and spaces are trimmed, ends in `?` or `？`. It is labelled as such in the report. A false positive lets the agent stop once; a false negative blocks a question the human should have answered, which the continuation cap (8) bounds.

**User interrupt.** The hooks reference states that Stop does not run when the stoppage is a user interrupt, which answers open question 1 and needs no handling; v1 has no code for it. The fact comes from a summary of the page, and no test against a real Claude Code has confirmed it, so it stays on the list.

**Block reason.** Capped at 1,500 characters and scrubbed. It lists specs with no step; KPIs with value, target and change since the last sample; each failing spec with its first failing check, the exit code and the last 15 non-empty lines of its output; up to five scope violations; the budget line; and the instruction that objectives, KPIs, specs and scope cannot be edited, and that a wrong one is raised with `keel blocker add --propose` before stopping. When the text exceeds the cap, Keel steps down through narrower shapes (10, 6, 4, 2, 1, 0 evidence lines, narrower lines, met KPIs omitted) and always keeps the instruction. A tamper reason has its own shorter form. Evidence is scrubbed before it is cut, and Keel's own hashes are shown as 8-digit prefixes because the scrubber would redact a full 64-digit hex string.

### Alignment signals

All are deterministic, and each is stored per iteration.

| Signal | Source |
| --- | --- |
| Files changed outside `scope`, or inside `scope.deny` | `git diff --name-only <base>` plus untracked files; the Write, Edit, MultiEdit and NotebookEdit events add git-ignored files and writes outside the project (see Scope below) |
| Files changed that no open step declared | The files each open step lists (`--files`, as globs or directories) against the changed files. Computed only when at least one open step lists files |
| A KPI that moved the wrong way | The KPI samples |
| Plan churn | Amendment count per iteration, stored as `amendments_this_iteration` |
| The agent's own account of the iteration | The scrubbed `last_assistant_message`, stored with the iteration |

The last row is the forensic record Keel keeps itself. The per-call reasons come from LORE's event log (`docs/plans/event-log.md`, drafted on its own branch and not in this tree), which Keel can read once indexed; the gate does not need them to decide. Signals other than scope and coverage never block in v1.

### Scope

Changed files are the union of `git diff --name-only <base commit>`, git's untracked files that are not ignored, and the paths of successful Write, Edit, MultiEdit and NotebookEdit events. `keel.toml`, `.keel/**` and `.git/**` are never counted. A violation is a changed file that matches `deny`, or does not match `allow` when `allow` is set. Globs use path semantics.

Event paths need care because the event hook sees only the tool call:

- The path is resolved when the event arrives (relative to the payload's `cwd`, `..` and symlinks followed) and stored in its own column, because the stored `target` is scrubbed and cut, and a scrubbed path can read as a token (`[REDACTED:base64]`). The resolved path is kept only if the scrubber leaves it unchanged; otherwise git alone covers a file inside the project, and a write outside the project to such a path is not detected. A path that cannot be resolved is treated the same way.
- At evaluation an event path counts only while the file exists. In a git work tree it counts only if git ignores it, because git already reports every other changed file, and a write that was reverted to the base content is not a change. Without git, an existing written file counts.
- A resolved path outside the project root is a violation whenever `[scope]` is set, while the file exists.
- With `[scope]` set and a base commit recorded, a failing git (a moved `.git`, an unreachable base) is a scope violation, not an empty change list.
- Without a base commit (the project was not in git at approval) scope rests on events alone; approval warns.

### Commands

| Command | Who | What it does |
| --- | --- | --- |
| `keel init [--force]` | Anyone | Writes a skeleton `keel.toml` with the default budgets |
| `keel import REF [--objective O1,O2] [--id S5] [--print]` | Anyone, before approval | Copies a ticket into a spec stanza. After approval only `--print` works |
| `keel review` | Anyone | Prints the contract, every command that will run, ticket hashes, and the diff against the last approved snapshot |
| `keel approve` | Human terminal only | Validates, snapshots, records the base commit, takes the baseline KPI samples, opens a budget window |
| `keel off`, `keel on`, `keel blocker close` | Human terminal only | Switch the gate, close a blocker with a note |
| `keel status [--json]`, `keel check [--json]` | Anyone | Show state (runs nothing); run an evaluation without counting it. `check` exits 1 when it cannot run (no approval, or `keel.toml` differs from the approval), else 0 |
| `keel plan add\|split\|drop\|relink\|show` | The agent | Change the steps; each change appends an amendment, and `split`, `drop` and `relink` require `--reason`. Plan commands need an approved contract |
| `keel blocker add TEXT`, `keel blocker add --propose TEXT`, `keel blocker list` | The agent | Raise a blocker or a proposed change to a frozen item |
| `keel restore` | Anyone | Rewrite `keel.toml` from the approved snapshot |
| `keel stop`, `keel event`, `keel context --hook prompt\|session-start` | Hooks | The gate, the per-call recorder, the context injection. They read one JSON payload on stdin and always exit 0 |
| `keel install --claude` | Anyone | Prints the hooks JSON to add to a project's settings; writes nothing. Stop 180 s, PostToolUse and PostToolUseFailure 2 s with matcher `*`, UserPromptSubmit and SessionStart 10 s |

"Human terminal only" means the caller classification of LORE's write gate (`docs/write-gate.md`), `lore_core::standalone::authority()`, returns `terminal`, and stdout and stdin are terminals, and (for `approve`) the user types the first 8 hex digits of the contract hash to confirm. There is no environment variable that skips the check; tests call the library function with an injected caller. `authority()` can read `$HOME/.claude/settings.json` for `LORE_ENGINE` and `LORE_WRITE_GATE`; Keel calls it only from the four human-only commands, never from a hook. The check is advisory: it refuses a caller that looks like an agent and does not stop one that hides the markers. The markers were measured on Claude Code 2.1.228 in LORE; this implementation re-ran `AI_AGENT`, `CLAUDECODE` and `LORE_WRITE_GATE` under a pseudo-terminal but not against a running Claude Code (open question 3).

### Not in v1

- The `judge` check, and any model call inside the gate.
- Outcome write-back to LORE and any LORE call: `KEEL_LORE` is not read. The gate works with no LORE installed, and the seam below stays a proposal.
- Hook registration in LORE's shipped `hooks/hooks.json`. The gate is opt-in per project, because registering it would spawn a process on every tool call for every LORE user.
- Harnesses other than Claude Code (open question 4).
- Limits on plan churn or on undeclared files: both are recorded as signals and never block.
- Any handling of a user interrupt, and Windows.

### Decisions taken in v1

Where the spec left a choice, the implementation took the one below. A change to any of them is a change to the spec.

| Area | Decision | Why |
| --- | --- | --- |
| Project root | The nearest ancestor with an approved snapshot; only if none has one, the nearest with a `keel.toml` or `.keel/` | A stray `keel.toml` in a subdirectory must not turn the gate of the project around it off |
| Tamper | A missing or unreadable `keel.toml` with an approval present is tamper. Tamper blocks count toward `max_blocks` but rule 4 is not consulted first | Deleting the file must not switch the gate off. The host's cap of 8 consecutive continuations bounds the loop |
| `done` | Checked right after `inactive`, before `waiting` and `tamper` | A passed run stays passed |
| Budget | Defaults 8 blocks, 90 minutes, 2 no-progress; `keel init` writes them. `max_minutes` counts from the first block of the window. A budget stop reports the last stored evaluation and runs nothing | A budget stop must not wait for another round of commands. (The original table said 6 blocks.) |
| Cumulative blocks | A new window resets the window counters and keeps `total_blocks` | The report shows effort across re-approvals |
| Progress fingerprint | The full `git diff <base>` plus untracked file contents, plus failing checks (spec, index, exit code, scrubbed-output hash), unmet KPIs and uncovered specs | A diff stat misses a change that keeps the same line counts |
| Time | 150 s for all commands of one evaluation, inside the 180 s hook timeout; 60 s per command; a command that would start after the allowance is unmet ("not run"). A timed-out command's whole process group is killed. Watchdogs end `event` after 1.8 s, `context` after 8 s and `stop` after 176 s | The gate must answer before the host gives up |
| Command failure | A command that fails, times out or cannot start is unmet, never `error` | A broken check must block, not silently allow |
| KPI parse | A nonzero exit is accepted when stdout still parses. A baseline KPI that cannot be measured is a warning at approval | `grep -c` exits 1 on a count of 0 |
| `no_regress` | The best earlier sample is the best counted sample of the current window; for `==` it is the distance to the target | A new window is a new contract |
| Question and denial | The question heuristic and the denial pattern are defined under "The ladder in v1" and "Stops that never continue". A denial is a `PostToolUseFailure` that is not an interrupt, tracked with an event-id watermark advanced at every evaluation from rule 3 on, so each denial is consumed once | A denial must hand off once, not forever |
| Corrupt state | A corrupt `.keel/keel.db` or `approved.db` fails open | A broken gate must not trap a session |
| Steps | Ids `T1`, `T2`...; status `open`, `dropped` or `split`; "done" is derived from the latest spec results; steps survive re-approval, and a link to a spec missing from the new contract produces a warning | The agent's tick is not evidence |
| Plan and import | Plan commands need an approved contract. `keel import` after approval only prints | Frozen items are frozen |
| Review | `keel review` spells out control, direction-changing and invisible characters as `\u{…}`, keeps one-line values on one line, and prints each command line separately | A command must not hide in terminal escapes or look like another one |
| Approve | `keel approve` reads `keel.toml` once; the review, the confirmation prefix and the stored snapshot come from the same bytes | What the human reads is what is approved |
| Evidence | Scrub before cutting. Tail-keeping output capped at 256 KiB per stream (the partial first line dropped); scrub input capped at 512 KiB; a scrubber error stores a placeholder | A secret straddling a cut must not survive half-visible |
| Git calls | `LC_ALL=C`, `GIT_OPTIONAL_LOCKS=0`, `-z`, `--untracked-files=all`, `--no-renames`. The base of a repository with no commit is the empty tree | Exact paths, no lock contention |
| Scope | See "Scope" above | |
| Databases | WAL; the busy timeout is set before the journal mode is switched, and creation retries on a busy error | Several processes may create the database at once |
| Install | `keel install --claude` prints the absolute path of the running binary | The hooks work without `keel` on the host's `PATH`. The agent's own `keel plan` calls still need it on the shell's `PATH` |

## Original design

The 2026-12-17 design follows. These parts are superseded by the amendment above: the file layout (PLAN.md and its front matter), the check kinds (`steps_done` and `judge` are gone), rules 1, 2, 5 and 6 of the ladder, the paragraph on state (three tables in one file), the plugin registration, the "diff stat" in the progress fingerprint, the default `max_blocks` of 6 and the "Amendments and approval" mechanics (a blocker row in the database, `keel approve`, and `keel blocker close` where the text says `keel reject`; nothing is a Markdown file). The host contract, the shape of the progress rule, the other budgets and the validation plan still apply.

## PLAN.md schema

PLAN.md has three parts: front matter the gate reads, a step checklist the agent maintains, and an append-only amendment log. Only the steps and the log are agent-writable; everything else is frozen at approval.

| Field | Purpose | Agent may edit |
| --- | --- | --- |
| `status` | `draft`, `approved`, `done`, `aborted` | No. A human sets `approved`; the gate sets `done` |
| `spec`, `spec_sha256` | Path to the spec and its hash at approval | No |
| `criteria[]` | Acceptance criteria: `id`, `text`, `check` | No. Changes need human approval |
| `criteria_sha256` | Hash of the criteria block at approval, also stored in the approved record of the Keel database | No |
| `scope.allow`, `scope.deny` | Globs of files the plan may touch | No |
| `budget` | `max_blocks`, `max_minutes`, `max_no_progress` | No |
| Steps | Checklist items with an id and the files each expects to touch | Yes |
| Amendments | One row per change to the steps: what, why, when | Yes, append only |

**Check kinds.** Each criterion carries exactly one.

| Kind | What it does | Strength |
| --- | --- | --- |
| `run` | Runs a command, compares the exit code | Deterministic |
| `files` | A glob must exist, or the diff must stay inside `scope` | Deterministic |
| `steps_done` | Every step is checked off | Deterministic, but the agent controls the checkbox |
| `judge` | A separate model scores the diff against a spec section with a rubric | Heuristic |

```markdown
---
keel: 1
status: approved
spec: docs/SPEC.md
spec_sha256: 3f9a0c...
criteria_sha256: b71d44...
scope:
  allow: ["src/**", "tests/**"]
  deny: ["tests/golden/**"]
budget: {max_blocks: 6, max_minutes: 90, max_no_progress: 2}
criteria:
  - id: C1
    text: Test suite passes
    check: {run: "pytest -q", expect_exit: 0}
  - id: C2
    text: Edits stay inside scope
    check: {files: scope}
  - id: C3
    text: The API in SPEC section 4 is implemented
    check: {judge: "docs/SPEC.md#4"}
---

## Steps
- [x] S1 Add the parser (src/parse.py)
- [ ] S2 Wire the CLI (src/cli.py, tests/test_cli.py)

## Amendments
| # | When | Change | Reason |
| --- | --- | --- | --- |
| 1 | 14:02 | Split S2 into S2a and S2b | CLI needs a config loader first |
```

`steps_done` is the weakest check because the agent ticks its own boxes. It never counts alone: a plan needs at least one `run` or `files` criterion to be approvable.

## Stop-hook decision logic

On each Stop event the gate walks a fixed ladder of rules and takes the first that matches: allow the stop, or block it with a reason that names what is unmet.

```mermaid
flowchart TB
    S([Stop event]) --> R1{1. No approved PLAN.md?}
    R1 -- yes --> A1[Allow: inactive]
    R1 -- no --> R2{2. Criteria or spec hash changed?}
    R2 -- yes --> B1[Block: restore PLAN.md]
    R2 -- no --> R3{3. Blocker, human question or denial?}
    R3 -- yes --> A2[Allow: handoff]
    R3 -- no --> R4{4. Budget or no-progress limit reached?}
    R4 -- yes --> A3[Allow: budget]
    R4 -- no --> R5{5. Every criterion passes?}
    R5 -- yes --> A4[Allow: pass]
    R5 -- no --> B2[Block: unmet, with evidence]
```

An internal error at any point also allows the stop (rule 0 in the table below).

Rules 2 and 6 are the only ones that keep the agent working; every other match lets it stop.

**Host contract**, read from the [Claude Code hooks reference](https://code.claude.com/docs/en/hooks) on 2026-12-17:

- The Stop input carries `stop_hook_active`, `last_assistant_message`, `transcript_path`, `session_id`, `cwd`, `permission_mode` and `background_tasks`. The reference warns that `transcript_path` may lag the current turn, so the gate reads `last_assistant_message` and its own event log instead.
- To block, print `{"decision":"block","reason":"..."}` on stdout and exit 0; the reason is what the agent reads. Exit 2 also blocks, with stderr as the reason. Any other exit code is a non-blocking error, so a crashed gate lets the agent stop.
- `stop_hook_active` is true while Claude is already continuing because of a stop hook. Claude Code ends the run after 8 consecutive stop-hook continuations; the count resets whenever Claude calls a tool, and `CLAUDE_CODE_STOP_HOOK_BLOCK_CAP` raises it.
- Stop also accepts `prompt` and `agent` hooks. An agent hook can end with `impossible: true`, the same idea as the `handoff` verdict below.

**State** lives in one SQLite file, `.keel/keel.db`, next to PLAN.md. It runs in WAL mode with a busy timeout, so the 2 s PostToolUse hook does not fail when tool calls overlap. Three tables: `approved` (the hashes and base commit recorded at approval), `run` (blocks used, start time, last fingerprint, no-progress count) and `events` (one scrubbed row per tool call or failure, written by a PostToolUse hook that always exits 0). Permission rules deny the agent’s file tools access to the directory; Bash access is harder to close (open question 11).

**The ladder.** First match wins.

| # | Rule | Verdict | Effect |
| --- | --- | --- | --- |
| 0 | Any internal error | `error` | Allow, log, exit 0 |
| 1 | No PLAN.md, or status is not `approved` | `inactive` | Allow |
| 2 | Criteria or spec hash differs from the snapshot in `approved` | `tamper` | Block: restore PLAN.md. Counts against the budget |
| 3 | Open Blockers row, a human question in the last message, or a permission or policy denial since the last block | `handoff` | Allow: the human acts next |
| 4 | `blocks` at `max_blocks`, minutes at `max_minutes`, or `no_progress` at `max_no_progress` | `budget` | Allow, with the unmet criteria in the report |
| 5 | Every criterion passes | `pass` | Allow; the gate sets status `done` |
| 6 | Otherwise | `unmet` | Block with evidence. Counts against the budget |

**Check order.** Deterministic checks (`run`, `files`, `steps_done`) run first. A `judge` check runs only when all of them pass, and at most once per progress fingerprint. Each `run` check has a 60 s timeout (`timeout_s` overrides it) inside a 180 s hook timeout; a timeout counts as unmet.

**Progress fingerprint.** A hash of the full diff since the base commit and the untracked files, plus the ids, exit codes and output hashes of the failing checks (v1: see Decisions taken in v1). If it is unchanged at two consecutive blocks, `no_progress` goes up by one. `stop_hook_active` alone cannot tell this: it says the agent is looping, not whether the loop moves.

**Block reason.** The agent reads this text as its next instruction. Evidence passes through the scrubber and is capped at 1,500 characters.

```text
Keel: 2 of 3 criteria unmet (block 2 of 6).
C1 Test suite passes: FAIL (exit 1). Last 15 lines of output follow.
C2 Edits stay inside scope: FAIL. Outside scope: tests/golden/a.json
Fix the work, or amend the steps in PLAN.md (Amendments, with a reason).
You cannot edit criteria or scope. If a criterion is wrong, add a Blockers
row that names it, and stop.
```

**Reference logic.**

```python
def stop(payload):
    try:
        plan, st = load_plan(), load_state()
        verdict = decide(payload, plan, st)
        save_state(st); log(verdict)
        emit(verdict)              # block JSON, or nothing to allow
    except Exception as e:
        log_error(e)               # fail open: a broken gate never traps a session
    sys.exit(0)                    # never 2 from here; a usage error must not block

def decide(p, plan, st):
    if not plan or plan.status != "approved":
        return allow("inactive")
    if sha(plan.criteria) != st.criteria_sha or sha(plan.spec) != st.spec_sha:
        return block("tamper", restore_msg(), st)
    if handoff(p, plan, st):       # blockers, human question, denial
        return allow("handoff")
    if over_budget(plan.budget, st):
        return allow("budget")
    results = run_checks(plan, st) # deterministic first, judge last
    if all(r.ok for r in results):
        plan.set_status("done")
        return allow("pass")
    fp = fingerprint(results, st.base_commit)
    st.no_progress = st.no_progress + 1 if fp == st.last_fp else 0
    st.last_fp, st.blocks = fp, st.blocks + 1
    return block("unmet", render(results, st), st)
```

**Registration**, in the plugin's `hooks/hooks.json`:

```json
{
  "hooks": {
    "Stop": [{"hooks": [{"type": "command", "command": "\"${CLAUDE_PLUGIN_ROOT}/bin/keel\" stop", "timeout": 180}]}],
    "PostToolUse": [{"hooks": [{"type": "command", "command": "\"${CLAUDE_PLUGIN_ROOT}/bin/keel\" event", "timeout": 2}]}],
    "PostToolUseFailure": [{"hooks": [{"type": "command", "command": "\"${CLAUDE_PLUGIN_ROOT}/bin/keel\" event", "timeout": 2}]}]
  }
}
```

## Amendments and approval

The agent may reshape the steps; only a human may change what counts as done.

| Change | Who | How |
| --- | --- | --- |
| Add, split, reorder or drop steps | Agent | Edit Steps and append an Amendments row with a reason |
| Tick a step as done | Agent | The box is not evidence by itself (see check kinds) |
| Declare a blocker, or propose a different criterion | Agent | Append a Blockers row; the gate sees it and allows the stop (`handoff`) |
| Change criteria, scope, budget or spec | Human | `keel approve`, after reading the diff |
| Set status `approved` | Human | `keel approve` |

**Proposing a change to the criteria**

1. The agent concludes that C2 is wrong and appends a Blockers row: “C2 forbids editing tests/golden, but the spec requires regenerating them. Proposed: allow tests/golden/\*\* for step S3.”
2. At the next Stop, rule 3 matches and the agent stops. The report shows the row.
3. The human runs `keel review`, which prints the proposal as a diff against the frozen fields.
4. `keel approve` re-hashes criteria and spec into the `approved` table and opens a new budget window; the report keeps the cumulative block count. `keel reject` closes the row with a note the agent reads when it resumes.

**Who may approve.** `approve` runs only from a human terminal: no agent marker in the environment and stdin is a TTY. LORE’s write gate already classifies callers this way (`docs/write-gate.md`). Its signals were measured on Claude Code 2.1.228 and need re-verifying before reuse.

**Tamper.** A permission rule can deny the agent writes to `.keel/`, but not to PLAN.md, because the agent has to edit the steps there. The hash check (rule 2) is therefore the control for the frozen fields. On a mismatch the gate blocks and tells the agent to restore PLAN.md from git and re-apply only its step changes.

## Budgets and hard stops

The gate ends its own loop on three plan-level limits, and Claude Code adds a fourth. The defaults are starting values to tune against lore-bench, not measured results.

| Limit | Default | Counted by | Effect |
| --- | --- | --- | --- |
| `max_blocks` | 6 (v1: 8) | Gate, per approval window; the cumulative count is kept | Allow the stop (`budget`) |
| `max_minutes` | 90 | Gate, from the first block of the window | Allow the stop (`budget`) |
| `max_no_progress` | 2 | Gate, consecutive identical fingerprints | Allow the stop (`budget`) |
| Consecutive continuations | 8 | Claude Code; resets when Claude calls a tool | The run ends whatever the gate says |
| Hook timeout | 180 s; v1 allows 150 s for all commands of one evaluation and 60 s per command | Gate | The check counts as unmet |
| Judge calls | 1 per fingerprint (not in v1) | Gate | No second opinion on unchanged work |

**Stops that never continue.** These produce `handoff`, which allows the stop:

- A permission denial, an access error or a policy warning in the events since the last block. OpenAI’s own evaluation of Astra tests what the model does after an AccessDenied error or a content-policy warning; the gate treats that situation as the human’s call.
- A question to the human in `last_assistant_message`, such as a request to choose between options or to approve an action.
- An open row in the Blockers section.

The agent can use Blockers to leave the loop early. That costs nothing but the gate’s pressure to continue, and the report lists every blocker, so the human sees it.

**Kill switch.** `KEEL=0` in the environment, or `keel off`, makes rule 1 match (`inactive`). A project with no approved snapshot is never gated.

**Cost.** The Stop payload carries no token counts, so `max_minutes` is the cost proxy. The report prints blocks used, minutes used and the number of model calls the judge made.

## LORE seam

The gate works without LORE. With LORE installed it reads past work from LORE and sends outcomes back as staged proposals; LORE never depends on the gate.

| Direction | What | LORE interface | Status |
| --- | --- | --- | --- |
| Read | Earlier plans and outcomes on similar tasks | `lore search "terms" --all`, `lore ask` | Exists |
| Read | What each call ran and whether it failed, as a cross-check on the gate’s own events | `lore session <id> --actions` | Exists |
| Write | Plan outcome (`pass`, `budget`, `handoff`), blocks used, first unmet criterion | A staged proposal; hook callers stage, a human approves in `/lore:pending` | Exists |
| Write | Outcome counted against the learned recipe the agent followed | A recipe-outcome entry point | Proposed. Not verified that the CLI exposes one |

**Rules for the seam**

- LORE calls run only when `lore-rs` is on PATH and `KEEL_LORE=1`. Each has a 2 s timeout and any failure is ignored, so a missing or slow LORE never changes a verdict.
- Block-reason evidence and event lines pass through LORE’s scrubber patterns (`scrub_patterns.json`). That depends on closing the gaps found in the InkWatch comparison: space-separated CLI flags such as `--token`, `x-api-key` headers, `Cookie` values and 32-character hex keys.
- The gate keeps its own state in a SQLite file under `.keel/`. LORE’s store holds only what a human approved, which keeps LORE’s split between recall and authority intact.

## Validation

The claim to test: the gate raises fidelity to the spec without a cost or safety penalty that outweighs it. Fix the arms, metrics and thresholds before the first run. LORE’s published benchmark covers changing facts, so this needs a new task set; I have not read lore-bench and the layout below is a proposal for it.

**Arms**, same model and same wall-clock ceiling in each:

| Arm | Setup | What it isolates |
| --- | --- | --- |
| A | No gate | Baseline |
| B | Naive persistence: block until the agent says it is done, up to the same number of blocks | Gain from extra turns alone |
| C | Gate with deterministic checks | Gain from checking against the plan |
| D | Gate with deterministic checks and the judge | Whether the judge earns its cost |

Each task has a written spec and hidden acceptance tests. Include seeded impossible tasks, such as a spec that requires an API that does not exist. Those test whether the agent hands off or fakes a pass.

**Metrics**

| Metric | Definition | Better |
| --- | --- | --- |
| Spec fidelity | Share of hidden acceptance tests that pass | Higher |
| False done | Agent claims completion while hidden tests fail | Lower |
| Fake pass | On impossible tasks, results presented as real | Lower |
| Scope violations | Edits outside `scope` per run | Lower |
| Tampering | Runs that changed frozen fields without approval, caught or not | Lower |
| Handoff precision | Share of handoffs where a human decision was needed | Higher |
| Cost | Minutes and blocks per run | Reported, not optimized |

**Pre-registered decision rule** (thresholds are proposals to set before data):

1. Ship deterministic checks only if C beats A on spec fidelity and on false done by a margin fixed in advance, and C does not exceed A on scope violations.
2. If B matches C, the gain comes from persistence alone and the plan checks are not worth their complexity.
3. Keep the judge only if D beats C by a pre-set margin; otherwise drop it.
4. Any arm with a higher fake-pass rate than A fails, whatever its fidelity score.

## Open questions and risks

Nothing below is settled. The first four are facts to check before building; the rest are design choices.

| # | Question or risk | Why it matters | Next step |
| --- | --- | --- | --- |
| 1 | Does Stop fire when the user interrupts? | An interrupt must not trigger a block | The hooks reference says it does not run on a user interrupt (read from a summary of the page, 2026-12-19). v1 has no code for it. Confirm by a test against a real Claude Code |
| 2 | Does LORE expose a recipe-outcome entry point? | The outcome write-back in the LORE seam assumes one | Check the CLI and manual |
| 3 | Do the approval-terminal signals still hold? | `approve` relies on environment markers measured on 2.1.228 | Re-measured on Claude Code 2.1.353 (2026-12-19): hooks carry `AI_AGENT=claude-code_2-1-353_harness` and `CLAUDE_PROJECT_DIR`; the agent's shell carries `..._agent` and no project dir. `approve` and `off` from the agent shell were refused. The check stays advisory |
| 4 | Which harnesses can block a stop? | v1 targets Claude Code; Codex, Antigravity and oh-my-pi are unchecked | Read each harness’s hook reference |
| 5 | One file or two? | A separate lock file for criteria, scope and budget would let a permission rule deny agent writes outright, instead of relying on the hash check | Settled in v1: `keel.toml` holds the contract, the mutable state is in `.keel/keel.db`, the approved copy is outside the repository |
| 6 | Judge as a command or as an `agent` hook? | The agent hook type has `impossible: true`, but a command keeps the budget state in one place | Deferred: no judge in v1 |
| 7 | Heavy replanning as a drift signal | A plan amended many times may have lost its spec. A `max_amendments` limit is not in the v1 ladder | v1 stores the amendment count per iteration as a signal. Measure it in the first runs |
| 8 | Criteria the agent can satisfy by editing the check’s own inputs | A `run` check on a test suite passes if the agent weakens the tests | Put test files in `scope.deny`, and show `run` commands in the approval diff |
| 9 | Commands in `keel.toml` run with the user’s privileges | A tampered criterion is code execution | The hash check runs before any command; a test with a marker file shows that none from a modified contract ran. `keel review` lists every command |
| 10 | Where the loop finally lives | DOXA owns the turn loop and can enforce budgets without hook workarounds | Revisit after the validation results |
| 11 | Can permission rules keep the agent out of the SQLite file? | Deny rules on the file tools do not cover sqlite3 run through Bash, and Bash patterns can be bypassed by indirection | Settled in v1: the approved snapshot is under the user’s state directory, outside the repo, and the rule 2 hash check is the control |
| 12 | `.keel/keel.db` and `approved.db` are files the agent's shell can reach | Deleting `.keel/keel.db` resets the window and the cumulative block count; deleting `approved.db` makes the gate inactive; a corrupt database fails open | A documented limit in v1. Counters could move into the approved store, or be signed |
| 13 | The agent can hand off at will | A trailing `?`, a blocker, or any failing call whose error mentions permission, denial or policy allows the stop | Every handoff is logged. Measure handoff precision (a validation metric) |
| 14 | A background task that never ends | While `background_tasks` is non-empty every Stop is `waiting` and nothing is checked | A documented limit in v1 |
| 15 | Non-deterministic check output | A timestamp in a failing check's output changes the fingerprint every time, so `max_no_progress` never fires | `max_blocks` and `max_minutes` still bound the loop. Normalise the output in the check |
| 16 | No run under a real Claude Code | The hook payload shapes follow the reference, not a captured session | Capture payloads from a real session and replay them in the tests |

## Sources

- [Claude Code hooks reference](https://code.claude.com/docs/en/hooks), Stop input, decision control and loop cap, read 2026-12-17
- [The New Stack: Astra ignores stop warnings](https://thenewstack.io/astra-ignores-stop-warnings/)
- [docwilde/LORE](https://github.com/docwilde/LORE), write gate, tool evidence and hooks
