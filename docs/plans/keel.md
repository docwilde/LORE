# Keel: a plan-fidelity Stop gate (PLAN.md schema and decision logic)

Status: design proposal, not implemented. Drafted 2026-12-17.

## Goal and design

Keel, a Stop hook, keeps the agent working while the acceptance criteria in PLAN.md are unmet, and lets it stop only when they pass or a budget runs out. The checks run outside the model, so the agent does not grade its own work.

The agent may adjust the steps of its plan and continue. It may not edit the acceptance criteria or the spec: those change only with human approval, because “adjusting the plan” is where fidelity usually dies (the agent redefines done to match what it did).

**Non-goals**

- Not a memory system. LORE stays the store for beliefs, recipes and evidence.
- Not a model-side long-reasoning mode, and not a sandbox or permission layer.
- Not a guarantee. Judge-model checks are heuristics and are labeled as such.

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

**Progress fingerprint.** A hash of the diff stat since the base commit plus the ids and output hashes of the failing checks. If it is unchanged at two consecutive blocks, `no_progress` goes up by one. `stop_hook_active` alone cannot tell this: it says the agent is looping, not whether the loop moves.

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
| `max_blocks` | 6 | Gate, across the whole plan | Allow the stop (`budget`) |
| `max_minutes` | 90 | Gate, from the first block of the window | Allow the stop (`budget`) |
| `max_no_progress` | 2 | Gate, consecutive identical fingerprints | Allow the stop (`budget`) |
| Consecutive continuations | 8 | Claude Code; resets when Claude calls a tool | The run ends whatever the gate says |
| Hook timeout | 180 s, 60 s per `run` check | Gate | The check counts as unmet |
| Judge calls | 1 per fingerprint | Gate | No second opinion on unchanged work |

**Stops that never continue.** These produce `handoff`, which allows the stop:

- A permission denial, an access error or a policy warning in the events since the last block. OpenAI’s own evaluation of Astra tests what the model does after an AccessDenied error or a content-policy warning; the gate treats that situation as the human’s call.
- A question to the human in `last_assistant_message`, such as a request to choose between options or to approve an action.
- An open row in the Blockers section.

The agent can use Blockers to leave the loop early. That costs nothing but the gate’s pressure to continue, and the report lists every blocker, so the human sees it.

**Kill switch.** `KEEL=0` in the environment, or `keel off`, makes rule 1 match (`inactive`). A project with no approved PLAN.md is never gated.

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
| 1 | Does Stop fire when the user interrupts? | An interrupt must not trigger a block. If it fires, treat it as `handoff` | Test on the current Claude Code release |
| 2 | Does LORE expose a recipe-outcome entry point? | The outcome write-back in the LORE seam assumes one | Check the CLI and manual |
| 3 | Do the approval-terminal signals still hold? | `approve` relies on environment markers measured on 2.1.228 | Re-run the probe in `docs/write-gate.md` |
| 4 | Which harnesses can block a stop? | v1 targets Claude Code; Codex, Antigravity and oh-my-pi are unchecked | Read each harness’s hook reference |
| 5 | One file or two? | A separate lock file for criteria, scope and budget would let a permission rule deny agent writes outright, instead of relying on the hash check | Decide before v1 ships |
| 6 | Judge as a command or as an `agent` hook? | The agent hook type has `impossible: true`, but a command keeps the budget state in one place | Prototype both |
| 7 | Heavy replanning as a drift signal | A plan amended many times may have lost its spec. A `max_amendments` limit is not in the v1 ladder | Measure amendment counts in the first runs |
| 8 | Criteria the agent can satisfy by editing the check’s own inputs | A `run` check on a test suite passes if the agent weakens the tests | Put test files in `scope.deny`, and show `run` commands in the approval diff |
| 9 | Commands in PLAN.md run with the user’s privileges | A tampered criterion is code execution | The hash check runs before any `run` check |
| 10 | Where the loop finally lives | DOXA owns the turn loop and can enforce budgets without hook workarounds | Revisit after the validation results |
| 11 | Can permission rules keep the agent out of the SQLite file? | Deny rules on the file tools do not cover sqlite3 run through Bash, and Bash patterns can be bypassed by indirection | Keep the approved snapshot in a database under the user’s state directory, outside the repo, and rely on the rule 2 hash check |

## Sources

- [Claude Code hooks reference](https://code.claude.com/docs/en/hooks), Stop input, decision control and loop cap, read 2026-12-17
- [The New Stack: Astra ignores stop warnings](https://thenewstack.io/astra-ignores-stop-warnings/)
- [docwilde/LORE](https://github.com/docwilde/LORE), write gate, tool evidence and hooks
