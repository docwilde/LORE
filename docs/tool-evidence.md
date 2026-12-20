# Tool evidence

Tool recording is on by default. Each observation records the provider, project, session, call ID, tool name and reported outcome. LORE stores these observations locally and deduplicates repeated deliveries of the same call. Hook arguments, command output and error text stay out of the observation itself; the transcript index records what each call ran and where its output is (below), and output enters the store only as a reviewed excerpt. Set **LORE_TOOL_EVIDENCE=0** in the environment that launches the agent to turn recording off.

## Provider support

| Harness | Source of outcome |
| --- | --- |
| Claude Code | The LORE plugin registers **PostToolUse** and **PostToolUseFailure**. |
| Codex | The plugin registers **PostToolUse** and **SessionEnd**. The first reports MCP results through their error flag, but sends a shell command’s output without its exit code. LORE records those outcomes from the session log when the session ends. |
| Antigravity | The companion plugin uses **PostToolUse**, which reports success or failure in its **error** field. LORE uses the conversation and step IDs to identify each call. |
| oh-my-pi | The LORE extension reads each **tool_result** event of the main agent, whose **isError** says whether the call failed. A call made from inside another tool, such as **eval**, has no line of its own in the session file and is left out. |
| DOXA | The daemon records structured tool results from Claude, Codex, Antigravity, DeepSeek and GLM. Router observations carry the active worker engine. DOXA writes up to 128 observations at the end of each turn. |

For Antigravity, build and install the LORE CLI from this checkout with **./task install**, then run **agy plugin install "$PWD/antigravity"**. Launch Antigravity with **lore-rs** on **PATH**. The plugin includes memory and indexing hooks for standalone conversations. DOXA handles LORE integration for its own Antigravity sessions. [Antigravity setup](../README.md#google-antigravity)

DOXA uses its embedded LORE core when it supports tool evidence. A build with an older core looks for an updated **lore-rs** on **PATH**. Set **DOXA_LORE_RS** to an absolute path to select the executable explicitly. **DOXA_LORE=0** also disables recording for that DOXA session.

## Review and link observations

Use **lore tool-evidence list** from the relevant project. Results are newest first. Pass **--before ID** to read the next page. In a human terminal, attach a reviewed observation to a belief or learned recipe:

~~~sh
lore tool-evidence link 42 --belief 7
lore tool-evidence link 42 --recipe verify-build
lore tool-evidence list --belief 7
lore tool-evidence list --recipe verify-build
~~~

The link lets you retrieve the tool result with the selected belief or recipe. Each recipe link identifies the exact recipe revision. It carries the provider’s reported success or failure. Belief confidence, belief outcomes and recipe success counters retain their existing review and evaluation paths.

## When sessions are reviewed

| Harness | Review |
| --- | --- |
| Claude Code | When the session ends and before compaction. |
| Codex | When the session ends and before compaction. Codex asks you to trust the hooks once with `/hooks`, and again after they change. |
| Antigravity | When the next conversation starts in the same workspace, for up to three finished conversations. Antigravity has no session-end hook. |
| oh-my-pi | When the session ends, when you switch to or branch into another session, and before compaction. |

A review runs in the background through the CLI of the harness that wrote the session, and receives a scrubbed digest of it. [Who reviews](manual.md#who-reviews) Neither the session's end nor a compaction waits for it, and what the session writes meanwhile is left for the next review. A session needs at least three user messages. The session is indexed before its review. Set **LORE_DISABLE_REVIEW=1** to turn automatic reviews off.

## Actions, outputs and excerpts

`lore index` also records each tool call from Claude Code, Codex, oh-my-pi and DOXA transcripts, and Antigravity's `Stop` hook does the same for its transcript: the tool name, its arguments reduced to one scrubbed line of at most 600 characters, and a pointer to its result (the byte offset, length and SHA-256 of the transcript line that holds it). File bodies passed to **Write** or **Edit** are not part of the action. An output of at most 2,000 characters goes into the same index, scrubbed and on one line, so **lore search** and **lore ask** can find it. Left out are reads of files and web pages, whose current state is at the source; commands from the withheld list below; and LORE's own queries.

Codex runs shell commands from inside a script and writes an `item_completed` record for each command and MCP call, with the command, its exit code and its output. LORE indexes those records under the item's id. It leaves out the script when it only ran commands that all have a record, and keeps it otherwise. DOXA writes `tool_call`, `tool_result` and `tool_result_detail` records for its Codex sessions; LORE indexes them under the DOXA session.

oh-my-pi keeps each call in a **toolCall** block of the assistant's message and its result in a **toolResult** message, which says whether the call failed. LORE indexes the call under its id. Some providers join two ids with **|**; an id like that, or one the scrubber would change, is stored as **omp-** and the first 32 hex digits of its SHA-256, in the index and in the observation alike.

Antigravity writes one step per line. Each call listed in a `PLANNER_RESPONSE` step is paired with the next `GENERIC` step, which holds its result, and is named after that step: `step-N`, the same id its `PostToolUse` observation records. A step still `RUNNING` has no result yet; the next `Stop` re-reads the transcript and replaces the session's actions.

- **lore tool-evidence list** shows each observation's action line once its session is indexed, and its excerpt status.
- **lore session ID --call CALL_ID** reads the result back from the transcript, scrubbed and cropped to 16,000 characters, while the recorded bytes still match. It reports **changed** or **missing** otherwise. The output is labelled as untrusted data from a past session.
- **The review worker** copies excerpts on its own for calls it cites as evidence. Each `T:` line in its digest ends with a tag, the first 8 hex digits of the SHA-256 of the call id, and a derived conclusion may list up to 3 tags in `calls`. LORE resolves each tag to one call of the reviewed session and keeps a scrubbed excerpt of up to 4,000 characters, marked **derived**, at most 5 calls per belief. A tag that names a session not yet indexed waits and resolves when the session is indexed. **lore belief show ID** lists the calls and whether their output was kept.
- **lore tool-evidence link** copies the same excerpt the first time a reviewer links an observation, marked **reviewed**; a derived copy of that call becomes reviewed. Either way the excerpt keeps the hash of the line it came from and outlives the transcript. Actions that read credential files (`.env`, keys, `~/.ssh`, `~/.aws`, `.netrc` and similar) or print secrets (`printenv`, `env`, `export`, `set`, `gh auth token`, `aws sts`, `kubectl get secret` and similar) are recorded as **withheld** and no output is stored. LORE judges the full command, wherever in it such a command starts. For calls indexed before 0.62.41 it has only the action line, and withholds the output when that line is cut off or could hide one. When the call cannot be resolved yet, nothing is stored and a later link tries again.

Action rows, pointers and excerpts are local. They are never written to the session message index or the sync log.

A store indexed before actions existed records them only for lines written since. The same holds for outputs, which are searchable since 0.62.44. Run **lore index --force** once to index the calls and short outputs of existing transcripts.

## Events

**lore events** shows one session as a list of events: what the assistant said it was about to do, the call it made and what came back. The events are built when you ask, from rows `lore index` already wrote. Nothing is stored for the view itself, and reading writes no event data. Like **lore session ID --call**, it opens the local store and adds the missing columns and the `external_events` table of [what is stored](#what-is-stored) if an older build created it. Two kinds, `check` and `amendment`, are not built from a transcript: a gate appends them with [`lore events append`](#appending-events-from-outside-the-transcript), and the list merges them in.

**To read events, a gate uses `lore events --json` and nothing else.** It does not open the SQLite file: the tables are not an interface and change between releases.

| Kind | What it is | Pointer for `--verify` |
| --- | --- | --- |
| **decision** | The last text the assistant wrote before the call, scrubbed. Only calls that have one get a decision. | The transcript line that holds the text |
| **action** | The call: tool name and the scrubbed one-line action. One per call. | None |
| **result** | The call's outcome: `success`, `failure` or `unknown`, and "excerpt kept" when a copied excerpt exists. Only when the outcome is known. | The transcript line that holds the result |
| **check** | A fact a gate recorded about the session that no transcript holds, such as a KPI sample or the result of an acceptance check. A JSON object, appended. | None; `--verify` compares the stored payload with its digest |
| **amendment** | A change to the plan, recorded the same way. | As for `check` |

A call's outcome comes from the first of these that has one: a hook observation, a DOXA record, a transcript observation, the `is_error` flag of the result record. A result with none of them but a recorded result line is `unknown`.

**One reason can explain several calls.** Calls issued together after one text block share it. Each of them still has its own decision event, with the same text, and every one of those decision events lists the actions of the whole batch in `explains`, in call order. An action names the decision event of its own call in `decision_id`, or `null` when the call has no stated reason. Two calls are in one batch when their stored reasons point at the same transcript line and carry the same SHA-256. A text the assistant writes between two calls is a new reason for the later one, even with no user message in between, so the two calls are not linked. A result carries neither field.

Links are computed over the whole session before any option below is applied, so a page can name events it does not show. `--kind decision` lists decisions whose `explains` names actions that are not on the page; `--failed` lists the decision of a failed call with the actions of the batch's calls that did not fail; `--limit` and `--before` can cut a batch in two. The ids are printed in every case and no option changes what it selects or how events are numbered because of them. To read the events a link names, list them with `--kind action` or without a filter.

**Not every call has a stated reason.** Often an assistant calls a tool without writing anything first, and then the call has an action and a result but no decision. In the large transcripts measured while building this (see the [design](plans/event-log.md)), fewer than a third of the calls had one. A missing decision does not mean no decision was made. The text is what the assistant wrote to the user. It is not its reasoning: `thinking` blocks are never read or stored.

```text
lore events [--session ID] [--kind decision|action|result|check|amendment]...
            [--failed] [--since TIMESTAMP] [--limit N] [--before CURSOR] [--verify] [--json]
```

| Option | Effect |
| --- | --- |
| `--session ID` | The session to read; an id the store knows neither as an indexed session nor from a call or an appended event is an error. Without it, the current project's most recent indexed session. |
| `--kind K` | Only events of that kind: `decision`, `action`, `result`, `check` or `amendment`. Repeat for several. |
| `--failed` | Every event of the calls whose outcome is `failure`. An external event belongs to no call and is never listed. |
| `--since TIMESTAMP` | Events whose call is at or after the time, as UTC `YYYY-MM-DD` or `YYYY-MM-DDTHH:MM[:SS[.fraction]]Z`. Compared as text, so other shapes are refused; events without a timestamp are left out. |
| `--limit N` | The newest N matching events, 1 to 500, default 100. |
| `--before CURSOR` | Only events whose `seq` is below the cursor. When a text listing is cut, it prints the cursor for the page before. |
| `--verify` | Re-reads the pointer of each decision and result and adds `verified`: `ok` when the bytes are the indexed ones, `changed` when the line differs, `missing` when the transcript is gone, outside the provider directories or too large. Actions carry no `verified`. An external event has no transcript line: its `verified` is `ok` when the stored payload still has the digest it was appended with and `changed` when it does not. |
| `--json` | Print a JSON array instead of text. |

Events sort by the transcript line of their source, then by kind (decision, action, result). `seq` numbers the whole session from 1 before any filter, so a filter or a limit never renumbers an event. A call's three events all carry the call's timestamp. A result that only a hook reported has no line of its own and sorts with its call.

**Where an external event sorts.** It has no transcript line, so its own time places it: immediately before the first event, in transcript order, whose call is later than it, or at the end when no call is. Times are compared as times, with the seconds and the fraction filled in, and not as text (`…06.123Z` is later than `…06Z`). An event with no time is not compared. Events that land at the same place keep the order of their times and then of their appends. Transcript events never move. A result carries its call's time but sits at its own, later line, so an event dated after that call and before a call issued meanwhile lands before the result. Calls and results carry their call's time, so an event dated between the two calls of a parallel batch lands among that batch's decision events. `seq` numbers the merged list from 1 over the whole session before any filter, as before; appending an event dated before other events therefore moves the `seq` of everything after it. The `id` does not move. Page with `--before` only while nothing is being appended.

Text output is a header, then one event per line: time, kind, tool, text, then `[explains N calls]` on a decision whose reason is shared by two or more calls (nothing is added to a reason with one call), then `[ok]`, `[changed]` or `[missing]` with `--verify`. The header says how many calls have a stated reason. When a session has none, a note names the possible causes: its harness is not mapped (see below), it was indexed before reasons were captured, or the assistant wrote no text before its calls. For a session whose engine is not Claude Code, it says that reasons are captured for Claude Code only. The listing is labelled as untrusted data from a past session. `--json` prints only the array, one object per event:

```json
{"id": "S:ab12cd34:decision", "seq": 41, "ts": "2026-12-19T20:01:12Z", "kind": "decision",
 "session_id": "S", "project": "...", "engine": "claude", "call_id": "toolu_...",
 "call_ref": "ab12cd34", "tool": "Bash", "text": "...", "outcome": null,
 "provenance": "stated", "line": 1832, "explains": ["S:ab12cd34:action", "S:ef56ab78:action"]}
```

A decision also has `explains` (an array of action ids, never empty: it holds at least the decision's own call), and an action has `decision_id` (a string or `null`). No other field of a slice-1 event was renamed, removed or given another type. `id` is `<session_id>:<call_ref>:<kind>`. `outcome` is set on results only. `provenance` is `stated` for a decision, `transcript` for an action and `hook` or `transcript` for a result, by where its outcome came from (a DOXA record counts as `hook`). `line` is the transcript line of the source record, `null` for a result no transcript line backs. Output over 1 MiB is refused with a too-large error; lower `--limit`.

### Appending events from outside the transcript

A gate, such as Keel, produces facts no transcript holds: a KPI sample, a failed acceptance check, an amendment to the plan. It writes them with:

```text
lore events append --session ID --kind check|amendment --writer NAME [--ts TIMESTAMP] [--json]
```

The command reads one JSON object from stdin and prints the new event id, `<session_id>:ext<n>:<kind>`, where `<n>` counts up for the whole store and is not reused when rows are removed (**lore reset --index** drops the table and starts the count again). With `--json` it prints the stored fields instead. It needs no human, stages nothing, and writes nothing to beliefs, memory or the pending queue. A refused append prints `lore-rs: <code>` on stderr, exits non-zero and stores nothing.

| Input | Rule | Code when refused |
| --- | --- | --- |
| `--session` | Required. A session id (letters, digits, `-`, `_`, up to 128 characters, or `codex:` and one). The session does not have to be indexed yet: a gate appends while the session runs and the index catches up at its end. | `invalid_request` |
| `--kind` | `check` or `amendment`, given once | `invalid_request` |
| `--writer` | 1 to 64 printable ASCII characters, not blank. The name the appender gives itself, such as `keel 0.1.0`. | `invalid_request` |
| `--ts` | UTC `YYYY-MM-DDTHH:MM:SS[.fraction]Z` with up to 9 fraction digits, on a date that exists; seconds are required. Default: now, with milliseconds. | `invalid_request` |
| stdin | At most 16,384 bytes, one JSON object | `output_too_large`, `invalid_request` |
| payload | An object. At most 4,096 bytes serialized without whitespace, both as received and as stored after scrubbing. At most 4 nested containers, the object itself counting as one: `{"a":{"b":{"c":{"d":1}}}}` is allowed and one level more is not. No NUL in a string or a key. | `output_too_large`, `invalid_request` |
| per session | At most 2,000 events | `over_cap` |

Every string and every key of the payload, and the writer, goes through the scrubber before it is stored, and again when `lore events` prints it, so a gap closed later covers rows written earlier. Two keys that scrub to the same text are refused. The stored text is the scrubbed one, and `payload_sha256` is its SHA-256, so the digest does not fingerprint a secret. A payload the scrubber refuses when printing is shown as `{"unavailable": "…"}` and the row stays. This is the scrubber used everywhere else, with its limits. It replaces any run of exactly 32 hexadecimal characters and any run of 40 or more with `[REDACTED:hex]`, so a full commit id (40) or a SHA-256 digest (64) in a payload is stored as the placeholder, while a short id of 7 to 12 characters is kept (runs of 16, 24, 31, 33 and 39 were kept in a test; 32, 40, 48 and 64 were replaced). A gate that needs to name a commit or a file digest records a short form or a label, not the full hex. Strings of 40 or more base64 characters are replaced the same way.

An external event in `--json` has every field of the slice-1 events, with `null` for `call_id`, `call_ref`, `tool`, `outcome` and `line`, and `provenance` set to `external`. It adds `writer`, `caller`, `payload` (the object), `payload_sha256` and `appended_at` (the store's clock; `ts` is the writer's). `text` is the payload as one line of compact JSON, so a reader of `text` needs no special case. An event whose payload is about 4 KiB takes about 8.8 KB in `--json`, since `text` repeats the payload: 100 such events printed 884,287 bytes in a measurement on a debug build, so a page of a little over a hundred of them reaches the 1 MiB output limit and is refused. Lower `--limit` then.

```json
{"id": "S:ext7:check", "seq": 52, "ts": "2026-12-19T20:03:00.250Z", "kind": "check",
 "session_id": "S", "project": "...", "engine": "claude", "call_id": null, "call_ref": null,
 "tool": null, "text": "{\"kpi\":\"K1\",\"value\":0.8}", "outcome": null, "provenance": "external",
 "line": null, "writer": "keel 0.1.0", "caller": "model", "payload": {"kpi": "K1", "value": 0.8},
 "payload_sha256": "…", "appended_at": "2026-12-19T20:03:00.251Z"}
```

Text output prints `external[<writer>; caller <class>]` where a call shows its tool, and says in its header that these lines were appended and are not authenticated.

**`caller` is the class `lore` gives the appending process.** It is the one the [write gate](write-gate.md) assigns, read from the process's environment: `terminal` when stdin is a terminal and no agent marker is set (a person typing the payload; a pipe or a heredoc is never one); `interactive` for an agent's tool call (a Claude Code `AI_AGENT` ending in `_agent`, `CLAUDECODE` alone, Codex's `CODEX_THREAD_ID` or `CODEX_SESSION_ID`, oh-my-pi's `PI_SESSION_ID`, or `LORE_WRITE_GATE=off`); `model` for a Claude Code hook (`AI_AGENT` ending in `_harness`, or `CLAUDECODE` with `CLAUDE_PROJECT_DIR`) and for any process with no marker whose stdin is not a terminal; `derived` is what LORE's own derivation uses and no command line gets it. Any caller may append: the class is recorded, not required. These cases were run with the variables set by a test, not under a running Claude Code.

**The trust rule.** Nothing about events is an input to a gate verdict. External events are forensic and alignment evidence for a person or a later review. A gate decides from its own checks and never from what `lore events` returns. Any process that can run `lore events append` can add a `check` or an `amendment`, including the agent the gate watches, which has the same shell. A forged event is possible and is handled by labelling, not by prevention: LORE records the `writer`, which the appender chooses, and the `caller` class, which comes from the appender's environment and can be set by any process (see [the gate is advisory](write-gate.md#the-gate-is-advisory)). The labels let a reader discount an event. They do not prove who wrote it.

**Local only.** External events are not in the search index, not in the session message index, not in the sync log, and never injected into context. `lore events` is their only reader. They are not copied to another machine. [Retention](retention.md#event-log)

### What is stored

Each call in a Claude Code transcript takes the last non-empty assistant text block since the most recent user record. A user record clears it: a tool result, and also a prompt. Calls issued together share one text. Records of subagents (sidechains) are skipped. The text is scrubbed, put on one line and cut to 500 characters on a word boundary; a cut text ends in `…` and the 500 includes it. A text the scrubber cannot process is dropped and the call is kept. The row also keeps a pointer to the line that holds the text: line number, byte offset, length and SHA-256, the fields a result pointer has. The text is scrubbed again when `lore events` prints it.

Five nullable columns of the `tool_actions` row hold it: `why`, `why_line`, `why_offset`, `why_len`, `why_sha256`. An older build that shares the store ignores them. Codex, oh-my-pi, DOXA and Antigravity calls have `NULL` there, because their layouts are not mapped; their sessions have no decisions, which `lore events` states. A session indexed before this was captured has none either until **lore index --force** reads it again.

- **Local only.** The text lives in the action row. It is not in the search index, so **lore search** and **lore ask** do not find it, and it is not in the session message index or the sync log. The assistant's visible text is itself part of the session message index, as it was before, and syncs with that class if it is on; the stored copy adds nothing to what syncs.
- **External events.** Appended events are rows of `external_events`, a table of its own: `id` (counts up and is not reused when rows are removed), `session_id`, `project`, `kind`, `ts`, `writer`, `caller`, `payload`, `payload_sha256`, `appended_at`. The command and the library only INSERT and SELECT. A trigger makes an UPDATE fail; it is a guard against a mistake, not a boundary, because whoever can open the file can drop it, and `--verify` then shows a changed payload by its digest. DELETE is not blocked, because removal with the session needs it. The table is created when the store is first opened by a build that has it; an older build that shares the store never names it. A row of a kind this build does not know is not listed. `project` is the session's own when it is indexed and the working directory's when not, and `lore project move` does not rewrite it (it does not rewrite action rows either).
- **Removal.** The text goes with its row: when **lore index** replaces a session's actions after its transcript changed or with `--force`, when a session is dropped from the index, and with **lore reset --index**. No separate retention policy covers action rows. Deleting a transcript does not delete the stored text; **--verify** then reports `missing`.
- **Removal of external events.** They go with their session's rows, with one exception to "the text goes with its row": **lore index** replacing a session's actions after its transcript changed, or with `--force`, does not remove them, because no transcript can bring them back. They are removed when the session leaves the index (a session LORE itself ran, or a Codex thread DOXA took over) and by **lore reset --index**. An event appended for a session that is never indexed, for instance under a mistyped id, has no such moment and stays until **lore reset --index**. Nothing removes events by age or count. [Retention](retention.md#event-log)
- **Live indexing.** With `LORE_STREAM_INDEX=1`, **lore index --live** reads a transcript in increments and starts each without the text of the one before. A call whose text sits in an earlier increment has no decision until a full index reads the session.
- **Secrets.** The scrubber is the one used for action lines. The text is assistant prose and may quote something it read, so a secret the scrubber does not recognise is stored as written.

[Claude Code hooks](https://code.claude.com/docs/en/hooks) · [Codex hooks](https://learn.chatgpt.com/docs/hooks) · [Antigravity hooks](https://antigravity.google/docs/build-plugins/#lifecycle-hooks) · [oh-my-pi setup](../README.md#oh-my-pi)
