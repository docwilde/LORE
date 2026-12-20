# Event log: decisions, actions and results

Status: slice 1 is released as `lore events` (0.62.50). Slice 2a (typed links) is implemented on the `feat/events-links-external` branch (not merged, not released). Slice 2b (classified decisions), slice 3 (external events) and beliefs that cite events are not started. [Deviations from this design](#slice-2a-as-implemented) are listed below, after the slice-1 ones. Drafted 2026-12-19, updated 2026-12-20.

## Goal

Keep a forensic trace of what an agent decided, did and got back, so that a human or a gate can later check whether the work stayed aligned with the plan. LORE already holds the *what* (actions) and the *outcome* (results) in separate places. It does not hold the *why*: the reason the agent gave just before it acted. This plan adds the why, and a single typed view over all three.

The need grows if LORE ever runs the loop itself (open question 10 of the Keel spec, `docs/plans/keel.md` on the `docs/keel-spec` branch): a harness that gates an agent has to be able to show, afterwards, what the agent said it was doing at each step.

## Why a log beside the belief store, not categories on beliefs

A belief is a claim about the world that can become false: it has a confidence, a status, a `superseded_by` link and outcomes (`confirmed`, `contradicted`, `stale`). The `beliefs` table has no kind column, and its supersession logic is what lore-bench measures on changing facts.

A decision, an action and a result are different. They are things that happened, and none of them is ever superseded. Putting them in the belief store would give them confidence and a supersession path they cannot use, and it would put event rows in front of recall queries that ask about facts. So events get their own log, and beliefs stay derived claims that can cite events (the review worker already cites calls by `T:` tag).

## What exists today

| Store | Holds | Where | Local only |
| --- | --- | --- | --- |
| `tool_actions` | One row per tool call: tool, scrubbed argument line (at most 600 characters), pointer to the result (byte offset, length, SHA-256 of the transcript line), `is_error` | `tool_actions.rs` | Yes |
| `tool_action_fts` | The action line and outputs of at most 2,000 characters, for `lore search` and `lore ask` | `tool_actions.rs` | Yes |
| `tool_observations` | Provider-reported outcome per call (`success` or `failure`), deduplicated | `tool_evidence.rs` | Yes |
| `tool_call_excerpts` | Scrubbed output kept as evidence once a reviewer links or cites the call | `tool_actions.rs` | Yes |
| `msg` | User and assistant text, indexed per session | `index.rs` | Session text only |
| `beliefs`, `belief_call_evidence` | Claims, and the calls cited for them | `beliefs.rs` | Via sync ops |

The join key between actions, observations and excerpts is `(session_id, call_id)`; `call_ref` (the first 8 hex digits of the call id's SHA-256) is the short form the review worker uses.

Missing: the stated reason before an action, and one query that returns the three kinds in order.

## Event model

An event has a kind, a position in a session, and a pointer back to its source.

| Kind | Meaning | Source | Provenance label |
| --- | --- | --- | --- |
| `decision` | The assistant's visible text immediately before one or more tool calls | Transcript text block | `stated` |
| `action` | A tool call: tool name and scrubbed argument line | `tool_actions` | `transcript` |
| `result` | What the call reported: `success`, `failure` or `unknown`, plus whether an excerpt is kept | `tool_observations`, `tool_actions.is_error` | `hook` or `transcript` |

A `decision` is positional, not interpreted. It is the verbatim text, scrubbed and cut, and it carries no model's judgement about what counts as a decision. A call with no visible text before it has no `decision` event. That is common: in one measured session (2,478 calls), 28% had visible assistant text between the last user or tool-result line and the call, with a median of 129 characters. Parallel calls issued after one text block share it. The view says so rather than inventing a reason for the other 72%.

Later kinds (not in slice 1): `observation`, `blocker`, `handoff`, and `check` events written by an external gate.

### Event identity

`<session_id>:<call_ref>:<kind>`. It is stable across re-indexing, because the actions it is built from are replaced per session and keyed by call id.

### Order

Events sort by the transcript line of their source, then by kind (`decision`, `action`, `result`). The `result` line is the line that holds the result, so a parallel batch shows its calls first and its results in the order they returned.

## Capturing the why

At index time, `tool_actions::extract` reads the transcript one record at a time. Claude Code writes each content block of an assistant message as its own line, so text and `tool_use` arrive as separate records. The extractor keeps the last non-empty assistant `text` block seen since the most recent `user` record (a prompt or a tool result). Each `tool_use` record that follows takes that text as its `why`.

Rules:

- Visible assistant text only. `thinking` blocks are never stored. The API does not return the raw chain of thought, display is `omitted` by default, and what a summary contains is the model's own account, not a statement made to the user. In the measured session 364 of 2,028 thinking blocks carried any text. Whether to store summaries is open question 1.
- The text passes through the scrubber, then is cut to 500 characters on a word boundary and flattened to one line.
- The row stores a pointer to the line that holds the text: line number, byte offset, length and SHA-256, the same fields a result pointer has. `lore events --verify` re-reads the line and reports `changed` or `missing`, so the stored text can be checked against the transcript while the transcript exists.
- A sidechain record (a subagent's own transcript lines) is skipped, as today.
- Harnesses whose layout is not mapped store `NULL`. Slice 1 maps Claude Code. Codex, oh-my-pi, DOXA and Antigravity follow once each layout is read, and `lore events` marks their sessions as having no decisions rather than none made.

The earlier stance, taken from InkWatch, was to read the why on demand and never store it. That is reversed here: a forensic trace that exists only while a transcript does cannot answer a question after the transcript is compacted or deleted. The stored text is local, scrubbed and bounded, and the pointer shows when it no longer matches its source.

## Slice 1: capture and a read-only view

**Storage.** Additive columns on `tool_actions`: `why`, `why_line`, `why_offset`, `why_len`, `why_sha256`. Older builds that share the store ignore them. Rows indexed before the change have `NULL`; `lore index --force` fills them. `tool_actions::delete_session` and every retention path that removes a session's actions remove the why with the row, because it lives in the row.

**Command.** `lore events` is read-only and works on the indexed store.

```text
lore events [--session ID] [--kind decision|action|result]... [--failed]
            [--since TIMESTAMP] [--limit N] [--before CURSOR]
            [--verify] [--json]
```

Without `--session`, it reads the current project's most recent session. Text output is one event per line: timestamp, kind, tool, text. `--json` prints an array of objects:

```json
{
  "id": "S:ab12cd34:decision",
  "seq": 41,
  "ts": "2026-12-19T20:01:12Z",
  "kind": "decision",
  "session_id": "S",
  "project": "…",
  "engine": "claude",
  "call_id": "toolu_…",
  "call_ref": "ab12cd34",
  "tool": "Bash",
  "text": "The test fails on the second case; run it alone to see the diff.",
  "outcome": null,
  "provenance": "stated",
  "line": 1832
}
```

`outcome` is set on `result` events only. `--verify` adds `verified: "ok" | "changed" | "missing"` to each event that has a pointer.

**Not in slice 1.** These stay out until a lore-bench regression run covers them:

- The why is not in `tool_action_fts`, so it does not reach `lore search` or `lore ask`.
- No event is written to the sync log or the session message index. They are local, like action rows.
- No model classifies anything, and no belief derivation changes.

## Slice 1 as implemented

User documentation: [Events in tool evidence](../tool-evidence.md#events). Where the implementation settles something this design left open, or differs from it:

| Topic | Design | Implemented |
| --- | --- | --- |
| Cursor and limit | `--before CURSOR`, `--limit N`, no values given | `seq` numbers the whole session from 1 before any filter. `--before C` keeps events with `seq` below C; `--limit` keeps the newest N of what matches. Default 100, at most 500. A cut text listing prints the cursor of the page before. |
| `ts` | One timestamp per event | The timestamp of the call's record, on all three kinds. The text's own timestamp is not stored. |
| `--since` | `TIMESTAMP` | UTC `YYYY-MM-DD` or `YYYY-MM-DDTHH:MM[:SS[.fff]]Z`, compared as text; an event with no timestamp is left out. |
| `--failed` | Failed calls | Every event of a call whose outcome is `failure`, so the reason and the action stay with the result. |
| Result events | One when the outcome is known | One when a hook, DOXA record, transcript observation or `is_error` gives an outcome, or a result line is recorded (then `unknown`). Precedence in that order. A DOXA record counts as `hook` provenance. |
| `line` of a result | The line that holds the result | The same, or `null` for a result only a hook reported, which sorts with its call. |
| `--verify` | `verified` on each event with a pointer | Decisions and results. An action has no pointer of its own and carries no field. A transcript outside the provider directories reports `missing`. |
| Cut text | 500 characters | 500 including the closing `…`. A text the scrubber refuses is not stored and the call is kept. |
| Scrubbing | At capture | At capture and again when printed, so a gap closed later covers rows written earlier. |
| "Read-only" | Reads the indexed store | Writes no event data. It opens the store read-write as `lore session --call` does, so it adds the five columns when an older build created the file. |
| Live indexing | Not covered | `lore index --live` starts each increment without the previous one's text; a call whose text is in an earlier increment has no decision until a full index. Pinned by a test. |
| Prompts | A tool-result record clears the text | Any user record does, including a prompt whose content is a plain string. |
| Withheld actions | Open question 4 | Unchanged: the decision text is kept, scrubbed. |

**Coverage on real transcripts**, from copies of the five largest Claude Code session files on the author's machine, indexed into a throwaway store (counts only):

| Transcript, by size | Calls | With a decision | Share | Median length (chars) | Cut at 500 |
| --- | --- | --- | --- | --- | --- |
| 1 (100 MB) | 2,504 | 696 | 27.8% | 129 | 2 |
| 2 (40 MB) | 1,172 | 348 | 29.7% | 143 | 5 |
| 3 (25 MB) | 485 | 148 | 30.5% | 127 | 1 |
| 4 (14 MB) | 327 | 92 | 28.1% | 140 | 0 |
| 5 (13 MB) | 440 | 109 | 24.8% | 134 | 0 |

Every stored text had a full pointer. `lore events --verify` on the newest 500 events of transcripts 1 to 3 reported `ok` for every decision and result (52, 81 and 47 decisions). Only Claude Code was measured; no other harness has a mapping yet.

**Validation status.**

- Done: the extractor cases listed under Validation, a planted secret, pointer `ok`, `changed` and `missing`, removal with the session, a store with the previous schema built by hand, and an INSERT, UPDATE and SELECT that name columns as an older build's do. No older release binary was run against the store.
- Not done: the lore-bench regression run. Retrieval is unchanged by construction, since the text is in no search index, but the suite was not run.
- Release: `MIN_CARRIER_VERSION` is not changed here. The release that ships `lore events` has to raise it, so an installed older carrier without the command is not accepted.

## Slice 2a: typed links (implemented on `feat/events-links-external`)

A `decision` event lists the `action` events it explains: all calls whose stored reason is the same text, so a parallel batch issued after one text block has one reason. The action names its own call's decision event. Both fields are additive; the slice-1 fields, ids, order, per-call decision events and filters are unchanged. [As implemented](#slice-2a-as-implemented).

## Slice 2b: classified decisions (not started)

- A reviewer may classify a stated decision (`choice`, `correction`, `hypothesis`, `abandon`). A classification is a heuristic: it is stored as a staged proposal next to the verbatim text, labelled `classified`, and applies only after a human approves it, as beliefs do.
- It needs a model, so it needs a lore-bench run before it ships. Nothing of it is built.

## Beliefs cite events (not started)

- Reviewed beliefs may cite events as well as calls. Today they cite calls by `T:` tag (`belief_call_evidence`); nothing of the event ids is wired into the review worker.

## Slice 3: events from outside the transcript

A gate such as Keel produces facts that no transcript holds: a KPI sample, a failed acceptance check, an amendment to the plan. These enter as `check` and `amendment` events through an append path that records the writer, the way belief writers are recorded. Open: whether that path reuses the staged-proposal gate or a separate append-only table (question 3).

## Slice 2a as implemented

User documentation: [Events in tool evidence](../tool-evidence.md#events). Where the implementation settles something this design left open, or differs from it:

| Topic | Design | Implemented |
| --- | --- | --- |
| Fields | A decision "may carry the id of the `action` events it explains" | `explains` on decisions: an array of action ids in call order, never empty (it holds at least the decision's own call). `decision_id` on actions: the id of that call's own decision event, or `null`. A result has neither. |
| One decision per call | Not stated | Unchanged from slice 1. In a batch each call keeps its own decision event with the same text, and each lists the whole batch. `decision_id` names the call's own decision event, not a first one chosen for the batch. |
| Which calls share a reason | "All calls issued before the next user record" | Calls whose stored reasons have the same transcript line and the same SHA-256. A text written between two calls is a new reason for the later call, so two calls with such a text between them are not linked, though no user record separates them. A decision whose row has no complete pointer explains only its own call. The indexer writes the pointer whole or not at all, so the second case is a hand-made row only. |
| Filters | Not stated | Links are computed over the whole session before `--kind`, `--failed`, `--since`, `--limit` and `--before`, and printed whether or not the events they name are on the page. No filter selects differently or numbers differently because of them. `--failed` lists a failed call's decision with the actions of the batch's other calls, which did not fail. |
| Text output | "A short marker" | A decision shared by two or more calls ends in `  [explains N calls]`, before the `--verify` state. A decision with one call is printed as in slice 1. |
| Compatibility | Additive only | Checked against the 0.62.50 binary: two transcripts (nine and eleven records, one with a parallel batch) indexed and listed by it and by this branch print the same bytes once `explains` and `decision_id` are dropped. The expected output is kept as two fixture files in `rust/lore-core/tests/fixtures`. |

**Validation status.**

- Done: parallel batch (two calls, one text), a call with no decision, a text between two calls, a decision with no complete pointer, links against `--kind`, `--failed`, `--limit` and `--before`, the text marker, and the compatibility check above.
- Not done: the links were not measured on real transcripts, so how many decisions explain more than one call is unknown. The lore-bench run was not made: retrieval is unchanged, since no index, table or column was added.

## Alignment

"Aligned" splits into two kinds of check.

| Check | Needs a model | Where it lives |
| --- | --- | --- |
| Edits stay inside the approved scope; each step touches the files it declared; KPIs did not regress | No | The gate (Keel), which reads `lore events --json` as one input |
| The stated reason matches the plan's objective | Yes | A judge, labelled heuristic, in a later slice of Keel |

LORE supplies the trace. It does not decide alignment, and it does not depend on the gate.

## Safety

- The why is assistant prose and may quote a secret the model read. It goes through the same scrubber as action lines, and the scrubber gaps found in the InkWatch comparison (space-separated `--token` flags, `x-api-key` headers, `Cookie` values, 32-character hex keys) are closed in a separate change before slice 1 stores any text.
- An action recorded as `withheld` (a command that reads credentials or prints secrets) keeps its decision text, scrubbed. If that proves too permissive, the text for withheld actions is dropped; question 4.
- Nothing here is injected into context. `lore events` runs only when asked.
- The log grows with every session. Slice 1 adds one bounded text per call and no new table; a retention policy for events as a class is needed before slice 3 (question 5).

## Validation

- Unit tests on the extractor: text then one call, text then parallel calls, two texts then a call (the later wins), a call with no text, a sidechain record, a tool-result record between text and call (clears the text).
- A fixture transcript with a planted secret in the text: the stored `why` holds the placeholder, not the secret.
- A pointer test: change the line, `--verify` reports `changed`; remove the transcript, `missing`.
- Compatibility: open a store written by the previous release and by an older cached plugin build that shares it; both keep working after the new build adds the columns.
- Coverage on real transcripts: the share of calls with a `decision`, reported per harness. The 28% above is one session, not a result.
- Retrieval is unchanged in slice 1; the lore-bench suite is run once to confirm it.

## Open questions

| # | Question | Why it matters |
| --- | --- | --- |
| 1 | Store the model's thinking summaries as a separate kind? | They hold more reasoning than the 28% of calls that have visible text, but they are the model's own account and not a statement to the user |
| 2 | Cut the why at 500 characters, or keep the whole block? | The median is 129 and the longest measured 565, so the cut rarely bites; a longer limit raises what a leaked secret exposes |
| 3 | Append path for external events | Staged proposals need a human per event, which a per-iteration gate cannot wait for |
| 4 | Decision text for withheld actions | A withheld action is the case where leaked content is most likely |
| 5 | Retention class for events | `docs/retention.md` covers diagnostic traces only |
| 6 | Should `lore events --json` be the only interface a gate uses? | A gate that reads the SQLite file directly couples itself to the schema |
