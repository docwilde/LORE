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

[Claude Code hooks](https://code.claude.com/docs/en/hooks) · [Codex hooks](https://learn.chatgpt.com/docs/hooks) · [Antigravity hooks](https://antigravity.google/docs/build-plugins/#lifecycle-hooks) · [oh-my-pi setup](../README.md#oh-my-pi)
