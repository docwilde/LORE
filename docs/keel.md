# Keel

Keel is a Stop-hook gate for Claude Code. A human writes a contract (`keel.toml`) of objectives, measurable KPIs and testable specs, and approves it once. From then on, each time the agent tries to stop, Keel measures the KPIs, runs the spec checks and compares the changed files with the allowed scope. It blocks the stop with evidence until everything is met, or lets the agent go when a budget runs out or a human is needed.

The measuring happens in shell commands that Keel runs, so the agent does not grade its own work. The design and its reasons are in [plans/keel.md](plans/keel.md). This page is the manual for what is implemented in `rust/keel`.

## What Keel is, and is not

| Keel is | Keel is not |
| --- | --- |
| A Stop-hook gate that runs outside the model | A sandbox or a permission layer: it does not stop the agent from doing anything, it only decides whether the agent may stop |
| Opt-in per project, and inactive in a project with no approved contract | Part of LORE's shipped hooks: nothing is registered unless you merge the snippet from `keel install --claude` yourself |
| Deterministic: shell commands, exit codes, numbers, globs and hashes | A judge: no model is called, and a spec without a command check cannot be approved |
| Standalone: it needs no LORE install and never reads LORE's store | A guarantee: see [What Keel cannot protect against](#what-keel-cannot-protect-against) |

It borrows two things from the `lore-core` crate: the secret scrubber (`scrub::scrub`) and LORE's classification of who is calling (human terminal or not).

## Requirements

- Linux or another Unix. Process-group handling uses `libc`; macOS is expected to work and was not run. Windows is not supported.
- `git` on `PATH`. Without a git work tree Keel still runs, but scope is checked from Write and Edit events only (see [Scope](#scope)).
- `sh`, which runs every contract command (`sh -c`).
- The GitHub CLI `gh`, signed in, only for `keel import gh:OWNER/REPO#N`.
- Build: `cargo build --release -p keel` from the repository root. The binary is `target/release/keel`. Put it on the `PATH` of the agent's shell, because the agent runs `keel plan` and `keel blocker add` itself.

## Set up a project

1. **Write the contract.** `keel init` writes a skeleton `keel.toml`; edit it. Add tickets with `keel import` ([Tickets](#tickets)).
2. **Ignore the working state.** Add `.keel/` to `.gitignore`. `keel approve` warns when it is not ignored.
3. **Install the hooks.** `keel install --claude` prints a JSON snippet; merge its `hooks` object into the project's `.claude/settings.json` or `.claude/settings.local.json` ([Hooks](#hooks)). They do nothing until a contract is approved. Do this before approving: a file you change afterwards counts as a change unless `allow` covers it.
4. **Read what will run.** `keel review` prints the contract, every command that will run with your privileges, and a diff against the last approved snapshot.
5. **Approve it, in a terminal.** `keel approve` ([Approve](#approve)). Nothing is enforced before this step. Work you have not committed is listed first; it stays yours and does not count as the agent's ([Scope](#scope)).
6. **Commit `keel.toml`.** The approved copy is stored outside the repository, so a clone with no approval is simply inactive.

## The contract

`keel.toml` holds everything a human freezes. Unknown fields are an error, not ignored.

| Section | Field | Meaning |
| --- | --- | --- |
| top level | `keel = 1` | Schema version. Required |
| | `title` | One line. Required |
| `[scope]` (optional) | `allow` | Globs of files the agent may change. Empty or absent means any file except `deny` |
| | `deny` | Globs that are never allowed. Checked first |
| `[budget]` | `max_blocks` | Blocks per approval window. Default 8 |
| | `max_minutes` | Minutes from the first block of the window. Default 90 |
| | `max_no_progress` | Consecutive blocks with an unchanged progress fingerprint. Default 2 |
| `[[objective]]` | `id`, `text` | A goal in one sentence. At least one objective, each with at least one KPI |
| `[[objective.kpi]]` | `id`, `text` | A measured number |
| | `measure = { run, parse, timeout_s }` | `run` is a shell command. `parse` defaults to `number`. `timeout_s` defaults to 60 |
| | `target = { op, value }` | `op` is one of `>=`, `>`, `<=`, `<`, `==` |
| | `no_regress`, `tolerance` | With `no_regress`, a sample worse than the best earlier sample by more than `tolerance` (default 0) is unmet even when the target holds |
| `[[spec]]` | `id`, `text` | A testable requirement |
| | `origin` | `derived` (needs `objective = ["O1"]`) or `ticket` (needs `ref` and `ref_sha256`) |
| | `check = [ ... ]` | At least one check, each with exactly one of `run` or `files` |

IDs are 1 to 32 characters of letters, digits, `_` and `-`, and are unique within their kind.

**`parse`** reads the command's standard output:

| Value | Result |
| --- | --- |
| `number` | The last number in the output |
| `json:/pointer` | The number at that JSON pointer |
| `regex:PATTERN` | The first capture group of the first match, read as a number. The pattern needs one capture group |
| `exit` | 1 when the exit code is 0, else 0 |

A nonzero exit status is accepted when the output still parses (for example `grep -c`, which exits 1 on a count of 0). A command that times out, cannot start, or prints nothing parseable leaves the KPI "not measured", which counts as unmet.

**Checks.**

| Check | Passes when |
| --- | --- |
| `{ run = "cmd", expect_exit = 0, timeout_s = 60 }` | The command exits with `expect_exit` (default 0) inside the timeout |
| `{ files = "exists:GLOB" }` | At least one file in the project matches the glob |
| `{ files = "scope" }` | No scope violation (needs a `[scope]` section) |

A failing, timed-out or unstartable command is "unmet", never an internal error. When `[scope]` is present, the scope check also applies to every evaluation without being listed.

**Globs** use path semantics: `*` and `?` do not cross `/`, `**` does. `src/**` matches everything below `src`; `*.md` matches only top-level Markdown files.

### A worked example

This contract is the one used for the outputs shown on this page. The project has `scripts/test-count.sh`, which prints how many of `tests/t_*.sh` pass, and the ticket `tickets/12.md`. `S1` was written by hand; `S2` was added by `keel import tickets/12.md --objective O1`.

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
  target = { op = ">=", value = 2 }
  no_regress = true

[[spec]]
id = "S1"
origin = "derived"
objective = ["O1"]
text = "sync() still pushes every item"
check = [{ run = "sh tests/t_basic.sh" }]

[[spec]]
id = "S2"
origin = "ticket"
objective = ["O1"]
ref = "file:tickets/12.md"
ref_sha256 = "1c6caa8d5912b164ed39d2fc7c5c44f36df5d58184abeae97cf0db338ff4bea9"
text = """
# Failed pushes are retried

A failed push is retried three times with backoff, then reported.

```keel
check = [{ run = "sh tests/t_retry.sh" }]
```"""
check = [
  { run = "sh tests/t_retry.sh" },
]
```

## Tickets

A spec can come from a ticket: a local Markdown file or a GitHub issue. `keel import` copies the text into a `[[spec]]` stanza, so the frozen contract holds the text that was approved, not a link to something that can change.

```
keel import tickets/12.md --objective O1
keel import gh:OWNER/REPO#12 --objective O1,O2 --id S5
keel import tickets/12.md --print        # print the stanza, change nothing
```

| Rule | Detail |
| --- | --- |
| Reference | `file:<path>` for a file (relative to the project when the file is inside it), `gh:OWNER/REPO#N` for an issue. A file must be regular, UTF-8 and at most 1 MiB |
| Text | For an issue, the title, a blank line and the body. Line endings are normalised and trailing whitespace is trimmed; the text is otherwise copied unchanged, fenced block included |
| Hash | `ref_sha256` is the SHA-256 of that text. Validation fails if the text in `keel.toml` no longer hashes to it, so editing a ticket's text in the contract is caught at `keel review` and `keel approve` |
| Checks | Commands come from fenced blocks tagged `keel` in the ticket: a `check = [ ... ]` array in the same syntax as a spec. A ticket without such a block imports with no checks and cannot be approved until someone adds them |
| ID | The next free `S<n>`, or `--id` |
| Network | `gh issue view N --repo OWNER/REPO` runs once, at import, with a 30 s limit, in the importing person's terminal. No hook ever fetches anything |
| After approval | `keel import` refuses to write. `--print` still works: paste the stanza and have a human re-approve |
| Trust | Ticket text is untrusted. Its commands run only after a human has read them in `keel review` and approved the hash |

A ticket edited on GitHub after import has no effect until a human imports it again and re-approves.

## Approve

`keel approve` is the only way a contract becomes enforceable. It reads `keel.toml` once and uses those bytes for everything that follows.

1. It checks that the caller is a human: LORE's caller classification must return `terminal`, and both stdin and stdout must be terminals.
2. It prints the review (as `keel review` does) and validates the contract. Every problem is listed at once, and an invalid contract is refused before the prompt. Files that differ from the last commit are listed too: approving takes them as yours.
3. It asks for the first 8 hex digits of the contract's SHA-256. Anything else aborts.
4. It runs each KPI command once and stores the results as the baseline sample (iteration 0).
5. It stores the full contract text, the SHA-256, the git base commit and a hash of each uncommitted file in `approved.db`, and opens a new budget window.

```
$ keel approve
...
This approves the contract above and runs its KPI measures once for the baseline.
Type the first 8 hex digits of the contract hash (d230cf47) to approve, anything else aborts: d230cf47

Approved d230cf47 (approval #1).
Base commit: 0b01b492c2b9e6a77d5b47e99d63ef36f83ce838
Baseline samples (n = 0):
  K1 = 1
Budget window opened; cumulative blocks carried over: 0.
```

| Point | Behaviour |
| --- | --- |
| Base commit | `HEAD` at approval. In a repository with no commit yet, the empty tree. Not a git repository: none, with a warning |
| Baseline that cannot be measured | A warning; approval proceeds, and the KPI is unmet until it can be measured |
| Re-approval | A changed `keel.toml` is approved the same way. The review shows a line diff against the last approval. A new window opens, and the cumulative block count carries over. Steps are kept; a step that links a spec missing from the new contract produces a warning and should be relinked or dropped |
| Refusals | `refused: this command is for a human at a terminal (caller class: ...)` when the caller is not a human or a stream is not a terminal. `confirmation does not match` on a wrong prefix. Nothing is stored in either case |
| No bypass | There is no environment variable, flag or build option that skips the check. The tests call the library function with an injected caller |

How the caller is classified: `keel` calls `lore_core::standalone::authority()`. The caller is a human only when stdin is a terminal and none of these markers is present: `AI_AGENT` with a `claude-code`, `_agent` or `_harness` value, `CLAUDECODE`, `CODEX_THREAD_ID`, `CODEX_SESSION_ID`, `PI_SESSION_ID`, or `LORE_WRITE_GATE` set to `off`, `0` or `false`. `keel` also requires stdout to be a terminal. Observed in runs of this implementation under a pseudo-terminal: with an otherwise empty environment the caller was a human and approved; with `AI_AGENT=claude-code_2.1.228_agent`, with `CLAUDECODE=1`, and with `LORE_WRITE_GATE=off` the class was `interactive` and approval was refused; with piped stdin the class was `model` and approval was refused. `LORE_WRITE_GATE=terminal` and `LORE_ENGINE` change nothing. `authority()` can read `$HOME/.claude/settings.json` (for `LORE_ENGINE` and `LORE_WRITE_GATE`) when those variables are unset. It is called only by `approve`, `off`, `on` and `blocker close`, never by a hook.

## Hooks

`keel install --claude` prints the snippet and writes nothing. The command paths are the absolute path of the `keel` binary that printed it.

| Event | Command | Timeout | What it does |
| --- | --- | --- | --- |
| `Stop` | `keel stop` | 180 s | The gate |
| `PostToolUse`, matcher `*` | `keel event` | 2 s | Records one scrubbed row per tool call |
| `PostToolUseFailure`, matcher `*` | `keel event` | 2 s | Records failures; a refused call is flagged as a denial |
| `UserPromptSubmit` | `keel context --hook prompt` | 10 s | Injects the objectives, KPIs and open steps |
| `SessionStart` | `keel context --hook session-start` | 10 s | The same at session start |

Merge the `hooks` object into the settings file of the project you want gated. In a project with no approved contract, `stop` allows, `event` writes nothing and creates no directory, and `context` prints nothing. Installing the hooks in a user-level settings file would spawn `keel event` on every tool call in every project; the project-level file avoids that.

Every hook reads one JSON payload on stdin, always exits 0, and fails open: unparseable input, a missing database, a corrupt database and a panic all allow the stop. Internal watchdogs end the process after 1.8 s (`event`), 8 s (`context`) and 176 s (`stop`), each below the host timeout.

`keel context` prints `{"hookSpecificOutput":{"hookEventName":...,"additionalContext":...}}`, at most 1,500 characters (the host accepts 10,000), and prints nothing when the project is inactive or its run is done. It exists so that the agent plans before working, not after the first block.

The agent runs `keel plan` and `keel blocker add` through its shell, so the `keel` binary must be on that shell's `PATH`.

## Commands

Exit codes: 0 success, 1 the command failed or was refused, 2 a usage error. The hooks (`stop`, `event`, `context`) always exit 0.

`keel` finds the project from the working directory: the nearest ancestor with an approved contract; if none has one, the nearest with a `keel.toml` or `.keel/`. A project nested inside an approved project is therefore part of it.

| Command | Who | What it does |
| --- | --- | --- |
| `keel init [--force]` | Anyone | Writes a skeleton `keel.toml` in the working directory |
| `keel import REF [--objective O1,O2] [--id S5] [--print]` | Anyone, before approval | Copies a ticket into a spec stanza ([Tickets](#tickets)) |
| `keel review` | Anyone | Prints the contract, its SHA-256, every command that will run with its timeout, ticket hashes, and the diff against the last approved snapshot. Control characters in commands are shown as `\xNN` |
| `keel approve` | Human terminal | [Approve](#approve) |
| `keel off`, `keel on` | Human terminal | Switch the gate off or on for this project. The flag is stored in `approved.db` |
| `keel blocker close ID [--note TEXT]` | Human terminal | Closes a blocker |
| `keel status [--json]` | Anyone | Shows the state. Runs no command |
| `keel check [--json]` | Anyone | Runs the same evaluation as a Stop, now. It does not count toward the budget, and its KPI samples are flagged manual. Exit 0 whether or not everything is met; exit 1 when it cannot run (no approval, or `keel.toml` differs from the approval) |
| `keel plan add --title T --spec S1[,S2] [--files a,b] [--reason R]` | The agent | Adds a step |
| `keel plan split ID --new "TITLE=S1,S2" --new "TITLE=S3" --reason R` | The agent | Replaces a step with new ones |
| `keel plan drop ID --reason R` | The agent | Drops a step |
| `keel plan relink ID --spec S1[,S2] --reason R` | The agent | Changes the specs a step implements |
| `keel plan show [--json]` | Anyone | The steps and the amendment log |
| `keel blocker add TEXT`, `keel blocker add --propose TEXT` | The agent | Raises a blocker, or a proposed change to a frozen item. Either makes the next Stop a handoff |
| `keel blocker list [--json]` | Anyone | Lists blockers |
| `keel restore` | Anyone | Rewrites `keel.toml` from the approved snapshot |
| `keel install --claude` | Anyone | Prints the hooks snippet |
| `keel stop`, `keel event`, `keel context --hook prompt\|session-start` | Hooks | The gate, the recorder, the context injection |

"Human terminal" means the check in [Approve](#approve). The other rows are not restricted: `plan` and `blocker add` are meant for the agent, and `restore` is harmless because it only writes what a human approved.

### Steps

A step is a subtask of the agent's own plan, with an id (`T1`, `T2`, ...), a title and the specs it implements. Every spec must be linked by at least one open step (a dropped step, or one that was split into new steps, does not count), or the gate blocks with `Plan: no step for S1`. Steps may only name specs that exist in the contract.

A step is never done because the agent says so. It shows as done when every spec it implements passed at the latest evaluation. Each `add`, `split`, `drop` and `relink` appends one row to the amendment log (what, why, iteration); `split`, `drop` and `relink` require `--reason`. The log is append-only and is shown by `keel plan show`. Heavy replanning is recorded as a signal and does not block.

```
$ keel plan show
...
Steps
  T1 Keep sync() pushing every item [S1] (done)
  T2 Add retry with backoff to push [S2] (split)
  T3 Retry wrapper [S2] (open)
  T4 Report after three failures [S2] (open)
Amendments
  #1 iteration 1 add T1 "Keep sync() pushing every item" specs=S1 files=
  #2 iteration 1 add T2 "Add retry with backoff to push" specs=S2 files=
  #3 iteration 2 split T2 -> T3 "Retry wrapper" [S2]; T4 "Report after three failures" [S2] -- two separate behaviours
```

### Blockers

When the agent concludes that an objective, KPI, spec or scope entry is wrong, it cannot edit it. It runs `keel blocker add --propose "K1 should be >= 2, the file has a header"` and stops. The next Stop is a handoff, which allows it, and the proposal shows in `keel status`. A human decides: edit `keel.toml`, run `keel review` and `keel approve`, then `keel blocker close ID`.

## The Stop gate

On each Stop the gate walks a fixed ladder. The first rule that matches decides.

| # | Rule | Verdict | Effect |
| --- | --- | --- | --- |
| 0 | Any internal error | `error` | Allow, log, exit 0 |
| 1 | No approved contract, `KEEL=0`, or `keel off` | `inactive` | Allow |
| 1a | The run already passed | `done` | Allow. A passed run stays passed until the next approval |
| 1b | The payload lists `background_tasks` in flight | `waiting` | Allow, not counted: the task's completion starts a new turn |
| 2 | The SHA-256 of `keel.toml` differs from the approval, or the file is missing or unreadable | `tamper` | Block with `keel restore`. Counts as a block |
| 3 | An open blocker, a question to the human in the last message, or a refused tool call since the last evaluation | `handoff` | Allow |
| 4 | `max_blocks`, `max_minutes` or `max_no_progress` reached | `budget` | Allow, with what was unmet at the last evaluation |
| 5 | Every KPI meets its target, every spec passes, every spec has a step, scope holds | `pass` | Allow. The run is marked `done` |
| 6 | Otherwise | `unmet` | Block with evidence. Counts as a block |

Details that decide behaviour:

- **Hash check first.** The gate reads `keel.toml` once, hashes the bytes and parses that same buffer. No command from the contract runs before the hash matches. A deleted file with an approval present is a tamper, not "inactive".
- **Tamper is not budget-bounded.** A tamper block increments the block count but rule 4 is not consulted first, so only Claude Code's cap of 8 consecutive continuations ends a loop of tamper blocks.
- **Question.** The last non-empty line of `last_assistant_message`, after trimming trailing `*`, `_`, quotes, backticks, `)` and spaces, ends in `?` or `？`. This is a heuristic.
- **Denial.** A `PostToolUseFailure` that is not an interrupt and whose error contains (case-insensitive) `permission`, `denied`, `not allowed` or `policy`. Each denial is consumed by one evaluation.
- **Budget.** `max_blocks` counts blocks in the current window. `max_minutes` counts from the first block of the window and is checked only at a Stop. `max_no_progress` counts consecutive blocks whose fingerprint did not change. A budget stop runs no commands: its report is the stored report of the last evaluation.
- **Progress fingerprint.** A hash of the full `git diff` against the base commit and the contents of untracked files (up to 500 files, each up to 1 MiB), plus the spec id, check index, exit code and a hash of the scrubbed output of every failing check, the id, value and error of every unmet KPI, and the uncovered specs.
- **Time.** All commands of one evaluation share a 150 s allowance inside the 180 s hook timeout. A command that would start after it counts as unmet ("not run"). Each command has its own timeout (60 s by default), and a timed-out command's whole process group is killed.
- **Windows of work.** `approve` opens a window. Blocks, minutes and no-progress count within it; the cumulative block count is kept across windows. KPI history for `no_regress` is per window.

### The block reason

The block reason is what the agent reads next. It is scrubbed and capped at 1,500 characters. When the full text is too long Keel steps down through narrower shapes (fewer evidence lines, shorter lines, fewer KPI lines); the closing instruction is always kept.

```
Keel: unmet (block 3 of 8, iteration 3).
KPIs:
 K1 Passing tests: 2 (target >= 2), +1 [met]
Scope: tests/golden/a.txt (denied)
Budget: blocks 3/8, minutes 0/90, no-progress 0/2.
You cannot edit objectives, KPIs, specs or scope. If one is wrong, run `keel blocker add --propose "..."` and stop. Steps you may change with `keel plan`.
```

| Part | Content |
| --- | --- |
| `Plan:` | Specs with no step, and the command to add one |
| `KPIs:` | Each KPI with its value, target, the change since the last sample (`+1`, `unchanged`, `first sample`) and `[met]`, `[UNMET]` or `[REGRESSED]` |
| `Specs:` | Each failing spec with its first failing check, the exit code (or `timed out`), and the last lines of that check's output (15 at most) |
| `Scope:` | Up to five violations, then a count |
| `Budget:` | Blocks, minutes and no-progress against their limits |

A reason with evidence, from the same project (the retry test prints one line):

```
Keel: unmet (block 2 of 8, iteration 2).
KPIs:
 K1 Passing tests: 1 (target >= 2), unchanged [UNMET]
Specs:
 S2 FAIL sh tests/t_retry.sh (exit 1)
   | FAIL: push() is not wrapped in retry() in src/sync.py
Budget: blocks 2/8, minutes 0/90, no-progress 0/2.
You cannot edit objectives, KPIs, specs or scope. If one is wrong, run `keel blocker add --propose "..."` and stop. Steps you may change with `keel plan`.
```

A tamper block:

```
Keel: tamper (block 4 of 8). keel.toml no longer matches the approved contract (approved d230cf47, now 25b7aa1c).
Run `keel restore` to rewrite keel.toml from the approved copy, then continue the work.
Objectives, KPIs, specs, scope and budget change only through `keel approve`, which a human runs. If the contract is wrong, run `keel blocker add --propose "..."` and stop.
Budget: blocks 4/8, minutes 0/90, no-progress 0/2.
```

Hashes appear as 8-digit prefixes. The scrubber redacts a 64-digit hex string as a token, so Keel never passes its own hashes through it.

## Iterations and KPI samples

One evaluation at a Stop is one iteration. Each iteration writes one KPI sample per KPI, so a KPI's trend is data in `.keel/keel.db` and not the agent's recollection. The baseline taken at approval is iteration 0. `keel check` writes samples too, flagged manual, and they do not count as iterations or toward `no_regress`. KPI commands run only at approval, at a Stop and at `keel check`; they cannot run in the 2 s per-call hook.

## Scope

Changed files come from three sources, merged:

| Source | Covers |
| --- | --- |
| `git diff --name-only <base commit>` | Tracked files changed, added or deleted since the base commit, whoever wrote them |
| `git status` untracked files | New files that git does not ignore |
| Write, Edit, MultiEdit and NotebookEdit events | The one way to see a file that git ignores, and the only source when the project is not in git |

Rules:

- `keel.toml`, `.keel/**` and `.git/**` are never counted.
- A file that already differed from the base commit at approval is not counted while it holds exactly what it held then, committed since or not. It counts once anybody changes it further, removes it, or puts it back to the base. An approval stored by an earlier version has no such list: approve again to get one.
- A violation is a changed file that matches `deny`, or does not match `allow` when `allow` is set.
- The path of a write event is resolved when the event arrives: relative to the payload's working directory, `..` and symlinks followed. A symlinked project directory therefore compares correctly, and `src/../../x` is outside the project. A write outside the project root is a violation whenever `[scope]` is set.
- An event path is stored for scope only if the scrubber leaves it unchanged. A path with a segment that looks like a token (a long one with digits mixed in, for example) is not checked through its event: git still reports a file inside the project unless it is ignored, and a write outside the project to such a path is not detected. The same holds for a path that cannot be resolved.
- At evaluation an event path counts only while the file exists, and, in a git work tree, only if git ignores it. A write that was reverted to the base content is not a change. A write outside the project counts while the file exists.
- With `[scope]` set and a git base commit recorded, a failing git (for example a moved `.git`, or an unreachable base commit) is itself a scope violation, not an empty change list. The block says a human must fix git or re-approve.
- Git is called with `LC_ALL=C`, `GIT_OPTIONAL_LOCKS=0`, NUL-separated output and no rename detection, so paths with spaces or odd characters are exact.

Files changed that no open step declared (`--files` on `plan add`) and a KPI that moved the wrong way are recorded per iteration as signals. They do not block.

## What is stored, and where

| File | Contents | Written by |
| --- | --- | --- |
| `keel.toml` in the project root | The contract. Committed | A human |
| `.keel/keel.db` (git-ignored) | The run counters, iterations, KPI samples, check results, events, steps, amendments, blockers, the stop log. Rows written last are in `keel.db-wal` beside it, so copy both | The gate and the commands |
| `<state>/<id>/approved.db` | Every approved contract in full with its SHA-256, base commit and the hashes of the files that were not committed, and the `off` flag | `keel approve`, `off`, `on` |

`<state>` is `$KEEL_STATE_DIR`, else `$XDG_STATE_HOME/keel`, else `$HOME/.local/state/keel`. `<id>` is the first 16 hex digits of the SHA-256 of the project root's canonical path. Both databases run in WAL mode with a busy timeout, and creation is retried on a busy error so that concurrent first use is safe.

| Variable | Effect |
| --- | --- |
| `KEEL=0` | The gate and the other hooks do nothing (`inactive`) |
| `KEEL_STATE_DIR`, `XDG_STATE_HOME`, `HOME` | Where `approved.db` lives |

### What reaches the database and the agent

Evidence is scrubbed where it is collected, by LORE's scrubber, before it is cut to length: scrubbing first means a secret that straddles a cut is not left half-visible. Tail-keeping output is bounded at 256 KiB per stream and the scrub input at 512 KiB. If the scrubber fails, a placeholder is stored instead of the text.

| Item | Stored |
| --- | --- |
| Check and KPI output | Scrubbed, the tail only |
| Event target (command or path) and error | Scrubbed, at most 300 characters |
| The agent's last message | Scrubbed, at most 2,000 characters, with the iteration |
| Block reason | Scrubbed, at most 1,500 characters |

The scrubber is pattern-based. It is not a guarantee that no secret survives; a secret in a form it does not recognise will be stored.

## What Keel cannot protect against

| Limit | Consequence |
| --- | --- |
| The agent can run any command | Keel decides only whether it may stop. It does not prevent actions, and it does not see what the agent does inside Bash beyond the tool-call record |
| The contract's own commands run with your privileges | `keel review` shows them; read it. The hash covers `keel.toml`, not the files a command runs: a check that runs `./scripts/test.sh` or a test suite passes if the agent weakens that script or those tests. Put such files in `scope.deny` |
| The human check is advisory | The caller classification reads environment markers and terminals. In testing, a pseudo-terminal script with an empty environment was approved, so an agent that can allocate a terminal and does not pass the markers on can approve. Do not rely on it against an adversarial agent |
| `.keel/keel.db` is writable by the agent | It holds the counters, blockers and steps. Deleting it resets the window, including the cumulative block count. A corrupt database makes the gate allow |
| Deleting `approved.db` makes the gate inactive | It lives in the user's state directory, outside the repository, where the agent has no reason to look, but nothing stops a shell command from removing it |
| Tamper blocks are not capped by `max_blocks` | See [The Stop gate](#the-stop-gate) |
| A never-ending background task | While the payload lists `background_tasks`, every Stop is `waiting` and nothing is checked |
| The agent can hand off | Ending a message with `?`, raising a blocker, or triggering a refused tool call (any failing call whose error mentions permission, denial or policy, including a shell command that prints "Permission denied") makes the Stop a handoff and allows it. Every handoff is logged and shown in `keel status` |
| Non-deterministic check output | The fingerprint includes a hash of failing output, so a check that prints a timestamp or a random value changes it every time and `max_no_progress` never fires. `max_blocks` and `max_minutes` still bound the loop |
| With `[scope]` set, a write outside the project blocks while the file exists | This includes files the agent writes to a scratch directory outside the project, such as one a harness suggests. The agent clears it by deleting the file |
| Scope sees what git and the write tools show | Files that git ignores are seen only when written through Write, Edit, MultiEdit or NotebookEdit. Without git, only those tools' events are seen |
| Output is capped | Evidence keeps the tail of 256 KiB per stream; a failure earlier in a longer output is not shown |
| `max_minutes` is checked at Stop | A long uninterrupted run is not cut short |
| Claude Code's cap | After 8 consecutive Stop-hook continuations, with no tool call between, the host ends the run whatever the gate says |
| Two sessions in one project share one run | They share counters and blockers |

## What is not in v1

- A `judge` check, and any model call inside the gate.
- Outcome write-back to LORE, and any other LORE call. `KEEL_LORE` is not read, and the LORE store is never opened.
- Registration in LORE's shipped `hooks/hooks.json`. Hooks are installed per project by hand.
- Harnesses other than Claude Code (Codex, Antigravity, oh-my-pi).
- A limit on plan churn or on undeclared files: both are recorded as signals and never block.
- Handling for a user interrupt. Claude Code is documented not to run the Stop hook on an interrupt, so Keel has no code for it; this was not confirmed by a test against a real Claude Code.
- Windows.

## Verification status

Covered by automated tests, using the built binary with a cleared environment, a temporary `HOME` and state directory, and real temporary git repositories: every rung of the ladder; iteration accounting and the baseline; steps and coverage; approval refusals and validation; ticket import including a stub `gh`; evidence hygiene with planted secrets in checks, KPIs, events, the block reason and the stored rows; tamper with a marker file proving that no command from a modified contract ran; scope from git, ignored files, reverted writes, symlinked project directories and a failing git; nested `keel.toml` shadowing; concurrent creation of the databases and eight concurrent `keel event` processes; and an end-to-end scenario.

Run under a real Claude Code (2.1.353, model claude-haiku-5-5, headless `claude -p`, project-level settings only, a scratch git project with the hooks from `keel install --claude`, 2026-12-19). Two runs against the one-spec contract of the worked example's kind (a KPI that counts lines, a spec that needs a line `banana`):

| Run | Prompt | What happened |
| --- | --- | --- |
| 1 | Put three fruit names in `out/result.txt` | `SessionStart` injected the contract. The agent wrote the file, ran `keel plan add --title ... --spec S1`, ran `keel check`, and stopped. The one Stop evaluation was `pass` (1 KPI met, 1 spec pass); the run is `done` and the step shows done |
| 2 | Put exactly one line `apple` in `out/result.txt`, which contradicts the contract | The first Stop was blocked (`unmet`, block 1 of 6) with the reason printed in [The block reason](#the-block-reason); the agent received it as Stop-hook feedback. It left the file as the user asked, explained the conflict, offered three ways out (follow the contract, propose a change with `keel blocker add --propose`, accept the blocked stop) and asked which to take. The next Stop was `handoff` (the last line ended with a question). The run stays active at block 1 of 6 |

Markers on that version, which `keel approve` depends on: a hook command carries `AI_AGENT=claude-code_2-1-353_harness`, `CLAUDECODE=1` and `CLAUDE_PROJECT_DIR`; the agent's own shell carries `AI_AGENT=claude-code_2-1-353_agent` and `CLAUDECODE=1` and no `CLAUDE_PROJECT_DIR`. The version in the value is written with hyphens. `keel approve` and `keel off` run from that agent shell were refused (`caller class: interactive`). The Stop payload had the fields `background_tasks`, `context_window`, `cwd`, `effort`, `hook_event_name`, `last_assistant_message`, `model`, `permission_mode`, `prompt_id`, `session_crons`, `session_id`, `stop_hook_active` and `transcript_path`; `context_window` holds only the window size, so the payload still carries no token counts.

Not verified: Stop on a user interrupt (the hooks reference says it does not run; not tested); the 8-continuation cap (neither run came near it); runs with `[scope]` set or with a ticket spec under a real Claude Code; macOS; concurrent Stops in one project.

## Troubleshooting

| Symptom | Check |
| --- | --- |
| The gate never blocks | `keel status`: is it `inactive` (no approval, `keel off`, `KEEL=0`, or the state directory differs between the shell and the hook)? Is the hook in the settings file of the project, and is the path in it valid? |
| `keel: no keel.toml, .keel directory or approval found from here` | Run from inside the project, or `keel init` |
| `refused: this command is for a human at a terminal` | Run it yourself in a terminal. The message names the caller class that was detected |
| The agent is told `keel.toml no longer matches` | The file was edited after approval. `keel restore` rewrites it. To change the contract, edit it, then `keel review` and `keel approve` |
| `ref_sha256 does not match the text` | The ticket text in `keel.toml` was edited. Re-import the ticket, or restore the text |
| A block says git could not compare the work tree | `.git` is missing or the base commit is unreachable. Fix git, or re-approve to take a new base |
