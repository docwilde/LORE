# Event log: decisions, actions and results

Status: slice 1 is released as `lore events` (0.62.50). Slices 2a (typed links) and 3 (external events) are implemented on the `feat/events-links-external` branch (not merged, not released). Slice 2b (classified decisions) and beliefs that cite events are not started. [Deviations from this design](#slices-2a-and-3-as-implemented) are listed below, after the slice-1 ones. Drafted 2026-12-19, updated 2026-12-20.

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
| `check` | A fact a gate recorded that no transcript holds: a KPI sample, an acceptance check (slice 3) | `external_events`, appended | `external` |
| `amendment` | A change to the plan, recorded the same way (slice 3) | `external_events`, appended | `external` |

A `decision` is positional, not interpreted. It is the verbatim text, scrubbed and cut, and it carries no model's judgement about what counts as a decision. A call with no visible text before it has no `decision` event. That is common: in one measured session (2,478 calls), 28% had visible assistant text between the last user or tool-result line and the call, with a median of 129 characters. Parallel calls issued after one text block share it. The view says so rather than inventing a reason for the other 72%.

Later kinds, not built: `observation`, `blocker` and `handoff`. `check` and `amendment` are slice 3.

### Event identity

`<session_id>:<call_ref>:<kind>`. It is stable across re-indexing, because the actions it is built from are replaced per session and keyed by call id.

An external event has no call: its id is `<session_id>:ext<n>:<kind>`, where `<n>` is the row id of `external_events`. The column is `AUTOINCREMENT`, so a number is not used again after its rows are removed; only `lore reset --index`, which drops the table, starts the count again.

### Order

Events sort by the transcript line of their source, then by kind (`decision`, `action`, `result`). The `result` line is the line that holds the result, so a parallel batch shows its calls first and its results in the order they returned.

External events have no line. Each goes immediately before the first event, in transcript order, whose call is later than it (at the end when none is), and events that land at the same place keep the order of their times and then of their appends. Transcript events never move. The [deviations table](#slices-2a-and-3-as-implemented) has the detail.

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

A `decision` event lists the `action` events it explains: all calls whose stored reason is the same text, so a parallel batch issued after one text block has one reason. The action names its own call's decision event. Both fields are additive; the slice-1 fields, ids, order, per-call decision events and filters are unchanged. [As implemented](#slices-2a-and-3-as-implemented).

## Slice 2b: classified decisions (not started)

- A reviewer may classify a stated decision (`choice`, `correction`, `hypothesis`, `abandon`). A classification is a heuristic: it is stored as a staged proposal next to the verbatim text, labelled `classified`, and applies only after a human approves it, as beliefs do.
- It needs a model, so it needs a lore-bench run before it ships. Nothing of it is built.

## Beliefs cite events (not started)

- Reviewed beliefs may cite events as well as calls. Today they cite calls by `T:` tag (`belief_call_evidence`); nothing of the event ids is wired into the review worker.

## Slice 3: events from outside the transcript (implemented on `feat/events-links-external`)

A gate such as Keel produces facts that no transcript holds: a KPI sample, a failed acceptance check, an amendment to the plan. They enter as `check` and `amendment` events through `lore events append`, which records the writer and the class of the caller, the way belief writers are recorded.

**Decisions taken by the owner** (recorded here on 2026-12-20; not open):

- **Append path (question 3): a separate append-only table, not staged proposals.** A per-iteration gate cannot wait for a human per event. Nothing is staged, and the append touches no belief, memory entry or pending file.
- **Read interface (question 6): `lore events --json` is the only interface a gate uses to read events.** Never the SQLite file: its tables are not an interface and change between releases.
- **Retention (question 5): external events live and die with their session's rows**, the same lifetime as the session's `tool_actions` rows. [Retention](../retention.md#event-log) lists the class.
- **Trust rule: nothing about events is ever an input to a gate verdict.** Events are forensic and alignment evidence for a person or a later review. A `check` event forged from an agent's shell is possible, because the agent has the same shell as the gate. It is handled by labelling, not prevented: each event carries its `writer`, which the appender chooses, and its `caller` class, which `standalone::authority()` derives from the appender's environment and which any process can set. Both are shown on every listing. Neither proves who wrote the event.

The command, its limits and the stored fields are in [Events in tool evidence](../tool-evidence.md#appending-events-from-outside-the-transcript). What is not built: any Keel code, any hook, any entry in `hooks/hooks.json`, and any change to `MIN_CARRIER_VERSION`. The release that ships `lore events append` has to raise the floor, so a Keel that calls it is not run with a carrier that lacks the command.

## Slices 2a and 3 as implemented

User documentation: [Events in tool evidence](../tool-evidence.md#events). Where the implementation settles something this design left open, or differs from it:

**Slice 2a**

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

**Slice 3**

| Topic | Design | Implemented |
| --- | --- | --- |
| Append path | A staged proposal or a separate table (question 3) | A separate table, `external_events`: `id` (`AUTOINCREMENT`), `session_id`, `project`, `kind`, `ts`, `writer`, `caller`, `payload`, `payload_sha256`, `appended_at`. `ts` is the writer's time or now; `appended_at` is always the store's clock. `kind` is checked in code, not in SQL, so a later kind needs no table rebuild; a row of an unknown kind is not listed. The table is created with the other action tables (`tool_actions::ensure`), so any first use of the store by this build adds it. An older build that shares the store never names it. |
| Append-only | "By construction" | The command and the library run INSERT and SELECT only. A `BEFORE UPDATE` trigger aborts any UPDATE. DELETE is left open: removal with the session needs it. The trigger is not a boundary: whoever opens the file can drop it. `lore events --verify` re-hashes the stored payload against `payload_sha256` and reports `changed` for an edited row. |
| Who may append | Not stated | Any caller. The class from `authority()` is recorded in `caller`, not required, because the gate runs without a human. Over a pipe it is `model` or `interactive`, never `terminal`; the injected-caller unit test records all four classes. The environment markers were set by tests, not read from a running Claude Code. |
| Session | `session_id` required | Required, and checked for shape only. It need not be indexed: a gate appends while the session runs and the index catches up at its end. `lore events --session ID` lists a session that only has appended events, with `engine` `null`; without `--session` the command reads the latest indexed session. A mistyped id is accepted and its rows are orphans (question 7). |
| Project | The identity the other tables use | The session's own when it is indexed (`sessions`, else `tool_actions`), the working directory's `project_slug` otherwise. `lore project move` does not rewrite it, as it does not rewrite action rows. |
| Bounds | 4,096 bytes serialized, an object, nesting at most 4 | As designed, and the 4,096 holds before and after scrubbing, because a placeholder can be longer than the text it replaces. Added: stdin is read up to 16,384 bytes before parsing; the writer is 1 to 64 printable ASCII characters; NUL is refused; a session takes at most 2,000 events (not in the design: it bounds a loop that appends without end). |
| Scrubbing | Every string, at write and when printed | Every string, every key and the writer. Two keys that scrub to the same text are refused on append, and shown as `{"unavailable": "…"}` if a later scrubber makes it happen to a stored row. A consequence of the shared scrubber: a full 40-character commit id or a 64-character SHA-256 in a payload is stored as `[REDACTED:hex]`; a gate records short ids or labels. |
| Order | By time relative to the calls, then append order | Immediately before the first event, in transcript order, whose call is later; at the end when none is. Times compare as times (seconds and a 9-digit fraction filled in), not as text, because `…06.123Z` sorts before `…06Z` as text. An event with no time is not compared. Ties keep (time, id). Transcript events never move, so an external event can land before a result of an earlier call that came back late, and between the decision events of a parallel batch. |
| `seq` | "Keeps its slice-1 meaning" | Numbered over the merged session before any filter. Inserting an event dated before others moves the `seq` of the events after it, so a cursor is not stable while appends continue. The `id` is (question 8). |
| Fields | `writer`, `caller`, `payload`, label `external` | Those, plus `payload_sha256` and `appended_at`. `call_id`, `call_ref`, `tool`, `outcome` and `line` are `null`. `text` is the compact payload, so a reader of `text` has no special case; it makes an event with a 4 KiB payload about 8.8 KB in `--json`. |
| Options | Not stated | `--kind check` and `--kind amendment`. `--failed` never lists them (it is about calls). `--since` compares the event's `ts` as text, as for calls. `--verify` checks the digest. |
| Text output | Not stated | A header note says the events were appended and are not authenticated, and counts them. A line reads `external[<writer>; caller <class>]` where a call shows its tool. A session with no external event prints exactly as before. |
| Retention (question 5) | The same lifetime as the session's rows | `delete_session` is also how a re-index replaces a session's actions, so it cannot carry the delete: the events would go at the next re-index and nothing can bring them back. A separate `remove_session` runs at the four places where a session leaves the index: a session that turns out to be one of LORE's own reviewer sessions (found by `lore index --live` or by `lore index`), an oh-my-pi session that is one, and a Codex thread DOXA took over. `lore reset --index` lists the table. (`reset --all` would drop it with every other table, but the command line refuses `--all` in this release and in 0.62.50, so it was not run.) |
| Read interface (question 6) | `lore events --json` only | Stated in the plan, the manual and the tool-evidence page. Nothing enforces it: the file is readable by anything that can read the store. |

**Validation status.**

- Done: both kinds appended; every refusal (bad kind, no session, oversize, non-object, nesting, bad time, bad writer, empty or invalid JSON on stdin, extra flags) with nothing stored; a planted secret as a placeholder in the stored rows and the output, in a value, a key and the writer; a row written before a scrubber gap closed, cleaned on output; the caller class from seven environments and from four injected callers; two appends in append order; the merged order against calls, including a result that comes back after a later call, a call with no time and a time with a fraction; `seq` over the merged list and under `--kind`, `--failed`, `--since`, `--limit` and `--before`; an append that adds nothing to `msg`, `sync_ops`, the action index or beliefs, and is in no other table; a re-index and a forced index keep the events, a session that leaves the index and `lore reset --index` remove them; a store with the 0.62.50 schema (the table, index and trigger dropped by hand) gets them back on a read, an index and an append; the 0.62.50 INSERT, UPDATE and DELETE statements on `tool_actions` run beside the table; an UPDATE fails and `--verify` shows an edited row; a session with no external events prints the 0.62.50 fields byte for byte.
- Not done: no older release binary was run against a store that has the table. No Keel code calls the command, so the pairing is untested. The lore-bench run was not made: the events are in no search index, so retrieval is unchanged by construction. `lore reset --all` is refused by the command line, in 0.62.50 as well, so what it would do to the table is read from the code and was not run. `MIN_CARRIER_VERSION` is unchanged.

## Alignment

"Aligned" splits into two kinds of check.

| Check | Needs a model | Where it lives |
| --- | --- | --- |
| Edits stay inside the approved scope; each step touches the files it declared; KPIs did not regress | No | The gate (Keel). It decides from its own checks of the repository and the plan. It may read `lore events --json`, and only through that command, to cross-check its report against what the session did; nothing in the events is an input to its verdict (the trust rule) |
| The stated reason matches the plan's objective | Yes | A judge, labelled heuristic, in a later slice of Keel |

LORE supplies the trace. It does not decide alignment, and it does not depend on the gate.

## Safety

- The why is assistant prose and may quote a secret the model read. It goes through the same scrubber as action lines, and the scrubber gaps found in the InkWatch comparison (space-separated `--token` flags, `x-api-key` headers, `Cookie` values, 32-character hex keys) are closed in a separate change before slice 1 stores any text.
- An action recorded as `withheld` (a command that reads credentials or prints secrets) keeps its decision text, scrubbed. If that proves too permissive, the text for withheld actions is dropped; question 4.
- Nothing here is injected into context. `lore events` runs only when asked.
- The log grows with every session. Slice 1 adds one bounded text per call and no new table. Slice 3 adds one table, bounded by 4,096 bytes an event and 2,000 events a session, and settles retention (question 5): the events have the lifetime of their session's rows.
- An external event is not authenticated. Its `writer` is a string the appender chooses and its `caller` comes from the appender's environment. A gate never takes a verdict from events (the trust rule above), and a reader discounts them by their labels.
- A payload may carry a secret the gate read. Every string, key and the writer is scrubbed before it is stored and again when printed, and the digest is of the scrubbed text.

## Validation

- Unit tests on the extractor: text then one call, text then parallel calls, two texts then a call (the later wins), a call with no text, a sidechain record, a tool-result record between text and call (clears the text).
- A fixture transcript with a planted secret in the text: the stored `why` holds the placeholder, not the secret.
- A pointer test: change the line, `--verify` reports `changed`; remove the transcript, `missing`.
- Compatibility: open a store written by the previous release and by an older cached plugin build that shares it; both keep working after the new build adds the columns.
- Coverage on real transcripts: the share of calls with a `decision`, reported per harness. The 28% above is one session, not a result.
- Retrieval is unchanged in slice 1; the lore-bench suite is run once to confirm it.
- Slices 2a and 3: the cases listed under [Validation status](#slices-2a-and-3-as-implemented) above. Slice 2b needs its own lore-bench run before it is built.

## Open questions

| # | Question | Status |
| --- | --- | --- |
| 1 | Store the model's thinking summaries as a separate kind? They hold more reasoning than the 28% of calls that have visible text, but they are the model's own account and not a statement to the user | Open |
| 2 | Cut the why at 500 characters, or keep the whole block? The median is 129 and the longest measured 565, so the cut rarely bites; a longer limit raises what a leaked secret exposes | Open |
| 3 | Append path for external events | Resolved by the owner's decision: a separate append-only table. Staged proposals need a human per event, which a per-iteration gate cannot wait for |
| 4 | Decision text for withheld actions. A withheld action is the case where leaked content is most likely | Open |
| 5 | Retention class for events | Resolved by the owner's decision: external events live and die with their session's rows. [Retention](../retention.md#event-log) |
| 6 | Should `lore events --json` be the only interface a gate uses? | Resolved by the owner's decision: yes. A gate that read the SQLite file would couple itself to the schema |
| 7 | An event appended under an id that is never indexed is not removed by any session event. Sweep such rows by age, or require the session to exist once the index has run? | Open. Bounded by 2,000 events a session; removed by `lore reset --index` |
| 8 | `seq` shifts when an event dated before others is appended, so a cursor taken before is not stable. Give external events a cursor of their own? | Open. The `id` is stable |
| 9 | Can a writer be authenticated, for example by a signature made with a key the agent cannot read? | Open. Not possible while the appender runs as the same user as the agent and gets the same environment ([write gate](../write-gate.md#the-gate-is-advisory)); the labels are all there is today |
