# Changelog

## 0.63.3 — 2026-12-26

**Upgrade**

- Run **`./task install`** or **`/lore:setup`** as well as the plugin update; **`lore doctor`** now warns when `lore-rs`
  is older than the plugin.
- The first push sends everything that was never sent; **`lore sync status`** shows how much as `unpushed`.
  `LORE_SYNC_PUSH_AFTER_REVIEW=0` keeps pushes manual.

**Search and projects**

- Fix **`lore search`**, **`ask`** and **`belief search`** cutting words at letters outside ASCII: "Prüfung" looked for
  "Pr" and "fung", and a Cyrillic query was refused. ASCII queries find the same as before.
- Sessions started in a subfolder or a linked worktree count for their repository in the index, **`lore backfill`** and
  **`lore review --latest`**; stored ones are corrected once. An empty `.git` folder is no repository.
- Fix sessions that were never reviewed because they changed their folder. The review belongs to the project the
  session was started in.

**Sync between machines**

- A push runs when a background review ends, as the manual said. It is detached and goes on where an interrupted one
  stopped; a failure shows as `push_error` in **`lore sync status`**.
- One operation that a machine cannot apply no longer holds back the later ones; it is counted as `refused`. What came
  before `LORE_SYNC_HMAC_KEY` was set is applied at the next pull.
- A change made while the store is busy is logged later instead of never. **`lore index`** holds the store for about
  0.2 seconds at a time.

**Memory, file map and reviews**

- Fix ordinary paths with long names being stored as `[REDACTED:base64]`, and **`lore memory move --to-machine`** filing
  a fact where its host did not read it.
- Items with `*`, `+` or a number and wrapped lines in memory files are entries now. A file with other text is copied to
  `<file>.bak-<id>` before LORE rewrites it.
- A `~/.claude/skills` that is a link no longer ends reviews. **`lore doctor`** shows the last failed one under
  `background_review`.

## 0.63.2 — 2026-12-25

**Upgrade**

- The separate `lore-panel` plugin is gone. Claude Code removes it at the first start after
  `/plugin marketplace update lore`; its `carrier` option is replaced by `LORE_RS`.

**Side panel in the LORE plugin**

- **`/lore-panel`** comes with the Claude Code plugin: beliefs, pending proposals, memory and tool evidence beside the
  chat, with [a guide and screenshots](docs/panel.md).
- The panel runs the same `lore-rs` as the hooks, also when it is not on `PATH`. `bin/lore carrier-path` names it and
  builds nothing.
- An older Claude Code without plugin panels ignores the module, and one that fails to load leaves the hooks running.

**Beliefs**

- Fix **`lore belief add --evidence`**, which dropped the text. It is now the note of the evidence record, also for a
  belief that waits for approval.

**Not covered**

- Evidence given before this version cannot be restored.

## 0.63.1 — 2026-12-25

**Moving a project in parts**

- Fix **`lore project move`** answering `match_not_found` when run again for a project of which only file-map entries
  were left, because the target's file map was full the first time.
- **`lore doctor`** keeps such a project under `synced_without_checkout`. Its `project_key` is `null`, since the name
  already belongs to the target.

**Not covered**

- `--dry-run` counts every entry and does not check whether the target has room for them.

## 0.63.0 — 2026-12-25

**Upgrade**

- On every machine that syncs: update the plugin, run `./task install` and **`lore setup`**, restart Claude Code. The
  0.63 hooks need a 0.63 `lore-rs`, and 0.62 hooks refuse it.
- Open one session per checkout, then run **`lore doctor`**. File each project under `synced_without_checkout` with
  `lore project move <slug> <checkout>`, first with `--dry-run`.
- Run `lore index --force` to scrub text indexed before, and approve Keel contracts again.

**What asks for permission, and secrets**

- **`lore setup`** permits everyday commands one by one and takes back the rule that permitted all. Export, import,
  `outcome`, `graph`, `index`, `dream`, `motd`, `snapshot` and `pending --all` now ask.
- Only a person at a terminal can change which programs LORE starts, the write gate, and whom sync and teams trust.
- Staged proposals and JSON keys are scrubbed too, as are passwords given to `curl` and `mysql`, tokens in https URLs,
  and GitLab, Hugging Face and temporary AWS keys.

**Sync between machines**

- A project is known by its `origin` remote everywhere, so synced memory and proposals reach its checkout. Data that
  fails verification never counts as this machine's own.
- Retractions, opposite supersessions, file-map additions, `memory move` and skills put back now end the same on every
  machine. Opt-in classes apply only where they are on.
- Large operations no longer stop a pull, nor a large log `sync seed` and `resign`. A refused push says what to do, and
  operations of a restored store are reported as `conflicting`.

**Store, reviews and Keel**

- Fix **`reset --dry-run`**, which did reset, and memory entries that `replace` and `remove` could not name.
- **`lore index`** no longer blocks other writers while it reads, and reads a rewritten transcript anew. Reviews from
  hooks count skill uses, a failed dream repeats no review, and the panel shows the session's own project.
- **Keel** tells your uncommitted edits from the agent's, counts parallel Stops, keeps events on a busy disk, and shows
  hidden characters in `keel review`.

**Not covered**

- Beliefs that sync ended wrongly before stay ended. The sync log still grows with each copy of a session. A permitted
  command can still write to another project with `--cwd`.

## 0.62.53 — 2026-12-24

**Damaged transcripts**

- One damaged, unsafe, unreadable or oddly named transcript no longer fails **`lore index`**, **`search`** and **`ask`**:
  the file is left out, and what was indexed from it before stays searchable.
- **`lore index`** names the first 20 such files with a reason under `refused_files`, and **`lore doctor`** under
  `index_refused`. `refused` counts all of them, not only those past the size limits.
- A line that is not valid UTF-8 costs only itself. A last line cut inside a character is read again once it is complete.

**Search and review**

- When the index cannot be refreshed (locked store, failed write), **`lore search`** and **`lore ask`** answer from the
  existing one and say so on stderr; `ask` adds `index_stale`, `search` stays a bare array.
- A message or claim that is one token of 64 KB or more is cut instead of failing the command with `output_too_large`. In
  `ask` and belief lists a claim over 4,096 characters is cut and marked `claim_truncated`.
- One bad transcript, stray file, proposal file or `SKILL.md` no longer stops **`lore backfill`**, **`review --latest`**,
  staging by sync, `lore_remember` or the list of learned skills.

**Not covered**

- A damaged line still refuses the review of a Codex session, and a belief over 64 KB still fails `belief show`, `audit`,
  `dream`, `review` and the `graph` commands.

## 0.62.52 — 2026-12-24

**Search**

- **`lore ask`** shows up to 1,200 characters around the match for its best 8 messages and a 64-token passage for the
  other 16, instead of 16 tokens each, so an answer inside a long message is shown and not only found.
- **`lore ask`** leaves English filler words out of the message query. Numbers, names in capitals, paths and quoted text
  always count, and a question of only filler words keeps them all.
- It scrubs a whole message before it cuts it and shows no `[ ]` match marks in messages. **`lore search`**, tool-call
  hits, beliefs, curated memory and all JSON field names are unchanged.

**Not covered**

- Evidence for a question about long conversations grows about threefold. The coding benchmark shows no significant change
  (1,187 questions), but its messages are too short to test long excerpts.

## 0.62.51 — 2026-12-21

**Claude Code side panel**

- Add **`lore-panel`**, an optional second plugin: `/lore-panel` opens a pane with beliefs, pending
  proposals shown field by field, curated memory with its caps, and tool evidence.
- **`d`** opens `lore-rs`'s own prompt on your terminal for a proposal or a belief; nothing is copied.
  Needs a Claude Code build with plugin hooks modules.

**Approval at a handed terminal**

- **`lore approve`** and **`reject`** without `--expected` now accept a Claude Code plugin's child
  (`AI_AGENT=claude-code_*_harness`) on its own terminal. Marked agent shells and hooks stay refused.
- Add **`lore belief decide ID`**: one belief and its evidence, then accept or reject at the same
  prompt, refused if the claim changed meanwhile.
- The review prompt spells out hidden characters and repeats the proposal above the question.

**Event log**

- Add **`explains`** to a decision and **`decision_id`** to an action in **`lore events --json`**: calls that
  share one stated reason (a parallel batch) link up. No slice-1 field, event id or order changed.
- Add **`lore events append`**: a gate stores a **`check`** or **`amendment`** (one JSON object on stdin, at most
  4,096 bytes and 4 levels, scrubbed) in **`external_events`**; `lore events` merges it with its writer and caller.
- **`external_events`** rows survive a **`lore index`** re-read and go when the session leaves the index or on
  **`lore reset --index`**; they are local only (no search, sync or context).

**Not covered**

- Events are not authenticated: a forged **`check`** is labelled by writer and caller class, not prevented, and no
  gate verdict may read events. Keel is unchanged and **`MIN_CARRIER_VERSION`** is not raised here.
- Classified decisions and beliefs that cite events are not started. An event appended under an id that is never
  indexed stays until **`lore reset --index`**.

## 0.62.50 — 2026-12-20

**Event log**

- Add **`lore events`**, a read-only, local list of decisions, actions and results from the tool-call
  store (`--session`, `--kind`, `--failed`, `--since`, `--verify`, `--json`). It is not in search or sync.
- Keep the stated reason of each Claude Code tool call (the last visible assistant text since the
  user's last message, scrubbed, 500 characters) with a transcript pointer in five **`tool_actions`** columns.

**Scrubbing**

- Redact `--token`-style flags whose value follows a space, `x-api-key`-style headers, `Cookie` and
  `Set-Cookie` lines and standalone 32-digit hex keys, in **`scrub.rs`** and **`scrub.py`** alike (94 shared cases).

**Keel**

- Add **`rust/keel`**, a separate opt-in Stop-hook gate that holds an agent loop to approved objectives,
  KPIs and specs (`docs/keel.md`). Build it with `cargo build --release -p keel`.

**Plugin hooks**

- Raise **`MIN_CARRIER_VERSION`** to `0.62.50`. Install `lore-rs` 0.62.50 or newer before enabling the
  updated hooks; older carriers lack `lore events` and the new scrub rules.

**Not covered**

- Only Claude Code stores a stated reason (25–31% of calls have one on real transcripts); Codex,
  oh-my-pi, DOXA and Antigravity store none. Keel registers no hooks and `./task install` does not build it.
- A scrub side effect: `--token` in prose is redacted, and an id like `chatcmpl-tool-<32 hex>` now counts
  as a secret, so tool observations reject it.

## 0.62.49 — 2026-12-15

**Plugin hooks**

- Fix **`MIN_CARRIER_VERSION`** allowing carriers without 0.62.47 memory-correction behavior.
  Install `lore-rs` 0.62.47 or newer before enabling the updated hooks.

## 0.62.48 — 2026-12-15

**Plugin hooks**

- Fix plugin-only updates rejecting an installed compatible native carrier. **`bin/lore`** now reads
  **`MIN_CARRIER_VERSION`** (`0.62.46`); releases that change the carrier contract must raise that floor.

## 0.62.47 — 2026-12-15

**Keeping memory true**

- The injected rules tell a live session to fix a memory entry or belief the moment its own evidence
  (command output, a file, a version) contradicts it, with `memory replace`, `remove`, `move` or
  `belief retract`, and to report the old wording, the new one and the evidence. Text it only read
  is not evidence; entries marked "explicit instruction" need the user's OK. The old rule said model
  writes stage for approval, which is false for live sessions.
- The reviewer may propose `remove` for an entry that a tool call in the digest contradicts. Staging
  keeps it only when `match` names exactly one current entry and `reason` carries the evidence;
  applying it stays behind the pending gate.
- `/lore:pending` also checks the entries and beliefs the queue touches. `approve.md` allows an
  announced direct write for a reworded proposal when the user asked for it in the live session.

**Docs**

- The Claude Code skill no longer documents `approve all`, `--text` and `--match`, which the native
  CLI refuses, and says approving and rejecting need the user's own terminal.

**Not covered**

- The reviewer is not shown machine-memory entries, so it cannot propose removing one. Live sessions
  can still correct them.

## 0.62.46 — 2026-12-14

**oh-my-pi**

- Install with `omp plugin install "$PWD/omp"`: the new `omp/package.json` loads the extension and a
  `lore` skill for recall and memory writes. Checked against oh-my-pi 19.6.0.
- `lore index` and `lore search` read oh-my-pi sessions from `~/.omp/agent/sessions` or
  `LORE_OMP_SESSIONS_DIR`, scrubbed as other engines. Task subagents and copied parent entries stay out.
- Reviews run through `omp -p --mode json` without tools before compaction, at session end and on a
  switch or branch. `LORE_OMP_BIN` and `LORE_OMP_MODEL` set the CLI and model; `lore doctor` lists it.

**Tool evidence and writes**

- The extension records each `tool_result` outcome under the call id the index uses.
  `LORE_TOOL_EVIDENCE=0` turns this off. Calls made inside another tool are not recorded.
- Commands in oh-my-pi carry `PI_SESSION_ID`, so their writes apply as interactive with source engine
  `omp`, as in Codex. Reviews stage proposals.

**Upgrade**

- Run `./task install` and `omp plugin install "$PWD/omp"`, then delete the old
  `~/.omp/agent/extensions/lore.ts` link. Run `lore index` once for existing oh-my-pi sessions.

**Not covered**

- A `/fork` copy has no boundary to its parent, so its copied history is indexed and reviewed again.
- Renaming a session while its review runs discards that review; the next session end repeats it.
- An oh-my-pi review goes to oh-my-pi's default model, which can be another provider than the
  session's. Set `LORE_OMP_MODEL` to choose.

## 0.62.45 — 2026-12-13

**Session search**

- `lore ask` returns up to 24 messages and 12 tool calls, up from 12 and 6, and a line repeated across
  sessions takes one slot. Belief matches stay at 12. The Python carrier does the same.
- On 1,187 benchmark questions not used to design it, Sonnet 5.5 answered 89.4% right, against 87.7%
  with 0.62.44. Values the user stated rose from 93.8% to 97.9%.
- On histories padded to 400,000 tokens, Sonnet 5.5 answered 90.6% right with 1,220 tokens of evidence,
  the whole history 92.7%, 0.62.44 80.2%. These questions shaped the change.

**Upgrade**

- No reindex is needed. Evidence from `lore ask` grows from about 340 to 460 tokens on short histories
  and from 640 to 1,250 on long ones.

**Not covered**

- Wrong answers went from 50 to 57 on the 1,187 questions, within noise.
- File reads stay out of search. Indexed with the new search, they raised wrong answers from 57 to 103.
- `lore search` keeps its limits and still lists a repeated line once per session.

## 0.62.44 — 2026-12-13

**Session search**

- `lore search` and `lore ask` also find tool calls: the command, and its scrubbed output when that
  has at most 2,000 characters. DOXA's `lore_session_search` returns them as `tool_calls`.
- Leave out reads of files and web pages, commands that can print secrets and LORE's own queries.
  Stale copies of files cost more right answers than they added.
- On 1,187 new synthetic questions Sonnet 5.5 answered 87.7% right, against 76.7% with the search
  of 0.62.42. Wrong answers fell from 128 to 44. With reads indexed it was 86.9% and 97.

**Speed**

- Fix a search that parsed every native Codex transcript again: 74 s on a store with 640 of them
  (4.3 GB). LORE now records what an unchanged file holds, and the next search took 0.05 s.

**Upgrade**

- Run `lore index --force` once to make older calls searchable. On a store of 49,309 calls this took
  88 s and grew the database from 290 to 350 MB.

**Not covered**

- Output over 2,000 characters is not searchable. `lore session --call` still shows it.
- Successful output still does not reach the reviewer, so it does not become a belief.
- `lore search --actions` of 0.62.43 and older shows the command as the snippet of a hit in its
  output.

## 0.62.43 — 2026-12-13

**Short answers**

- Add `LORE_SHORT_ANSWERS`, off by default. `1` asks the model for short sentences, `caveman` for
  fragments. It works in Claude Code, Codex and Antigravity. Code, commits and warnings stay normal.
- In one run of 8 questions with Sonnet 5.5, replies had 30% fewer tokens with `1` and 38% fewer
  with `caveman`. The request itself adds about 200 tokens to a session.
- Claude Code switches it on from the next prompt, Codex and Antigravity from the next session. To
  switch it off in an open session, restart that session.

## 0.62.42 — 2026-12-13

**Changed facts**

- Fix a changed fact that was counted as a confirmation of the old one. "The deploy branch is
  release" shares most words with "the deploy branch is main", so the new value was lost.
- Store such a claim beside the old one. The dreamer then merges the two or replaces the one last
  said earlier. Evidence now has the date of the session, not of the review, also after a sync.
- Stage a memory proposal unless it repeats an entry. Sharing 60% of the words was enough to drop it.

**Reviews**

- Show the reviewer the 30 beliefs closest to the session. LORE searched for the alphabetically
  first five words, mostly numbers, so a review could hardly confirm or correct a belief.
- Hand every contradiction a review reports to the dreamer. Both facts stayed active when their
  wording differed.

**Not covered**

- Changes lost before this version are not restored. `lore backfill` reads old sessions again.
- The Python library `lore_core` still uses the old rule.
- A change of only upper and lower case still counts as the same belief.

## 0.62.41 — 2026-12-12

**Reviews**

- Fix the review before compaction: its hook stopped after 25 seconds, so a longer review was paid
  for and lost. It now runs in the background, and compaction no longer waits for it.
- Keep a review when the session went on writing meanwhile. Before, one new line discarded it. The
  new messages are left for the next review.
- Start the reviews at session end and before compaction on macOS too. Only CI has run this there.

**Reviewers**

- Start `claude` with no tools, MCP servers or advisor, in a folder of LORE's own. Before, a review
  could read files of the project it ran in.
- Retry without the configured model only when the CLI's own error refuses that model. Before, the
  text of the reviewed session could trigger the second call.

**Tool evidence**

- Withhold the output of `env`, `printenv`, `export` and `set` wherever they start in a command,
  also past the 600 characters LORE keeps of it.
- Scrub the arguments of other tools before they are cut for a review. A token across the cut used
  to reach the reviewer in part.

**Sync**

- Pull a history over 128 MiB in parts. Before, the pull was refused, so a new machine could never
  catch up. An interrupted pull continues after the last part.
- Log a session only when it changed. On one store 63 of 108 MiB were identical copies; those stay
  in the log.
- Not covered: one page of operations over 32 MiB is still refused.

## 0.62.40 — 2026-12-12

**Codex and Antigravity reviews**

- Review a session with the CLI of the harness that wrote it: `claude`, `codex` or `agy`. One of
  these subscriptions is enough for reviews, `dream`, `backfill` and `graph derive`.
- Review a Codex session at its end and before compaction, and an Antigravity conversation when the
  next one starts in the same workspace. `backfill` and `review --latest` include both.
- Discard a Codex review whose `--json` stream shows any item other than text. `agy` reviewer runs
  are never indexed or reviewed themselves.

**Models**

- Codex derives beliefs with `gpt-6-luna` and reconciles them with `gpt-6.2-astra`, both at low
  effort. Antigravity uses `gemini-4-hydrogen-low` and `gemini-4-hydrogen-medium`.
- `LORE_REVIEWER=claude|codex|antigravity` uses one CLI for everything. `LORE_CODEX_MODEL` and
  `LORE_ANTIGRAVITY_MODEL` each set one model for both roles.
- The Codex skill gives a question for LORE to a subagent on `gpt-6.2-astra`. Antigravity has no
  such skill; its sessions answer with their own model.

**Tool evidence**

- Index the commands and MCP calls Codex ran, with exit code and output. Before, LORE indexed only
  the script around them and knew no outcome.
- Index the tool calls DOXA writes for its Codex sessions, and match DOXA's observations to their
  calls so `lore tool-evidence link` can keep the output.

**Upgrading**

- Codex asks you to trust the changed hooks: run `/hooks`. Reinstall the Antigravity plugin.
- Reviews of Codex and Antigravity sessions now run on their own and use that subscription.
  `LORE_DISABLE_REVIEW=1` turns them off. DOXA's reviews keep using `claude` for now.
- Run `lore index --force` once to add commands and outcomes of older Codex sessions.

## 0.62.39 — 2026-12-12

**macOS review supervisor**

- Run `review`, `backfill`, `dream`, `graph derive` and `sync pull|push|bootstrap` on macOS, where
  **`supervisor::run`** refused them with `unavailable_operation`.
- End a worker's process group when its parent exits. macOS has no subreaper, so a provider
  process that leaves the group survives cleanup. Linux behavior is unchanged.
- Run the full Rust suite and the native launcher test in macOS CI.

**oh-my-pi memory**

- Add the **`omp/lore.ts`** extension: it injects the shared user and project snapshot with the
  first prompt and again after clear and compaction. The README has the setup steps.
- Accept `--engine omp` in `lore-rs hook` for `session-start` and `prompt` only. LORE does not
  index or review oh-my-pi transcripts or record their tool evidence.

## 0.62.38 — 2026-12-12

**Tool-call index**

- Index tool-call names and scrubbed arguments from Claude Code, Codex and Antigravity
  transcripts. List them with `lore session <id> --actions`; search with `lore search --actions`.
- Output stays in the transcript. `lore session <id> --call <id>` reads it back only while its
  recorded byte range still matches its SHA-256. Action rows never enter `msg` or the sync log.
- Antigravity's `Stop` hook pairs each `PLANNER_RESPONSE` call with the `GENERIC` step holding
  its result, as `step-N`, the id its `PostToolUse` observation already carries.

**Tool-call evidence for beliefs**

- The review digest tags each call. A derived conclusion can cite up to 3 calls, and LORE keeps
  a scrubbed excerpt of each, at most 5 calls per belief. User-model conclusions cite no calls.
- A reviewer's `lore tool-evidence link` copies a scrubbed excerpt of up to 4,000 characters.
  Credential-file reads and commands such as `printenv` or `gh auth token` are never copied.
- `lore belief show` lists a belief's cited calls and whether their output was kept;
  `lore tool-evidence list` shows each observation's excerpt status.

**Upgrading**

- Sessions indexed before this release gain actions only for new lines. Run `lore index --force`
  once to index existing transcripts. Stores from the first build of this feature migrate on use.
- `lore reset --index` also clears the action index; `lore reset --beliefs` clears call citations.

## 0.62.37 — 2026-12-01

**Reviewed team sharing**

- Draft shares from selected sessions, project beliefs, and skills with `lore team draft`.
- Review the exact draft before publishing, then pull and search the project's team feed.
- Activate exact skill revisions locally and apply publisher retractions from lore-hub 0.4.0.

**Private hub validation**

- Verify four signed facts across two clients over a Tailnet SSH forward, including
  repeat sync, stored cursors, and disposable deployment cleanup.

## 0.62.36 — 2026-11-26

**Standalone Antigravity**

- Load workspace memory through the native `SessionStart` hook.
- Index completed transcript messages locally through the native `Stop` hook.

**AST codegraph**

- Add `lore codegraph` queries for Rust and Python definitions, imports,
  calls, symbols, and modules in a Git worktree.

## 0.62.35 — 2026-11-25

- Exclude historical heuristic audit outcomes from belief calibration, graph ranking, and the STEER threshold. Preserve signed ledger history.
- Report the excluded audit count and the eligible calibration total in `lore stats`.

## 0.62.34 — 2026-11-25

- Fix **`lore audit`** writing belief outcomes from path existence and literal Git matches. Report fragment matches for review and count historical audit outcomes.

## 0.62.33 — 2026-11-25

- Fix Claude Code `SessionEnd` cancellations by running the final review in LORE's detached supervisor.
- Review transcripts from linked Git worktrees under the shared project memory scope.
- Exit cleanly when Claude Code ends a session without a saved transcript.

## 0.62.32 — 2026-11-21

- Record provider-reported tool outcomes by default in Claude Code, Codex, Antigravity and DOXA.
- Store deduplicated observations locally and let reviewers link them to beliefs and exact learned recipe revisions.
- Set `LORE_TOOL_EVIDENCE=0` to turn recording off.

## 0.62.31 — 2026-11-19

- Document LORE memory injection and local transcript indexing for Antigravity sessions in DOXA.
- Correct README command and integration references.

## 0.62.30 — 2026-11-14

**Bounded memory maintenance**

- Add pending continuation pages and CLI fallback for oversized queues while
  retaining complete-proposal human review and strict full-scan consumers.
- Pin paged proposal reads to directory descriptors, use portable continuation
  positions, and bound cursors and rendered output for long project paths.
- Add opt-in diagnostic retention with reference protection, recent-capture
  protection and reviewed cleanup plans. Add explicit owner-selected codegraph
  orphan cleanup bound to the complete inventory and file proofs.
- Add default-off signed skill usage components, convergent per-author counts,
  reset generations, conservative legacy baselines, seed and offline transfer.
  Shared observations cannot authorize skill update or retirement.

**Verification tools**

- Add retained-source replay inspection, isolated historical replay and
  fresh-stream cursor evidence. Issue #112 retains its exact state-parity gate.
- Add an isolated private hub verifier and subscription coding-suite tools with
  explicit budgets and independent verifiers. Live Codex compatibility and
  strict Tailnet-only hub verification remain open acceptance work.

## 0.62.29 — 2026-11-12

**Codex graph hooks**

- Bundle a native Codex `UserPromptSubmit` hook and include graph context in
  Codex startup snapshots when `LORE_GRAPH_CONTEXT=1`. The prompt hook retrieves
  graph context from the first prompt without scheduling review or indexing.
- Keep startup memory available when graph retrieval fails, honor injection
  and belief disable switches, and retain graph budgets and citation labels.
- Use the declared hook engine for startup memory-refresh instructions.
- Run the startup hook on fork. Review the updated hooks in Codex with `/hooks`
  and install the matching native carrier with `./task install` after updating
  the plugin.

## 0.62.28 — 2026-11-12

**README reference**

- Document startup memory availability when pending enumeration fails, carrier
  setup after plugin updates, and empty replacement and match-error behavior.
- Clarify interactive CLI writes, staged model proposals, Codex hook trust and
  MCP registration, and the graph-context defaults and Codex prompt-hook setup.
- Describe learned skill outcomes, sync conflicts, and memory refresh behavior.

## 0.62.27 — 2026-11-12

**Startup memory**

- Keep curated memory available in startup and refresh snapshots when pending
  proposal enumeration fails. Report the pending count as unknown with its
  diagnostic code. Pending listings retain their bounded scan and review checks.

## 0.62.26 — 2026-11-12

**Empty memory replacements**

- Fix **empty memory replacements** (#132): Rust direct/internal mutations and
  Python `memory_replace` reject text that normalizes to empty before changing
  the entry, provenance or sync log. Native model/derived requests are refused
  before staging; deletion still uses `memory remove`.
- Add end-to-end coverage for **historical belief recovery** (#112), implemented
  in 0.62.7: authenticated peer replay preserves signed quarantine, banks its
  cursor, matches portable state, and remains idempotent. Unsigned hub copies
  stay unapplied; their receipt cursor alone cannot prove recovery.

## 0.62.25 — 2026-10-20

**Memory match errors**

- Fix **`memory replace|remove|move`** and **`filemap replace|remove`** reporting `review_changed` when `--match` hit no entry or several. They now return **`match_not_found`** or **`match_ambiguous`** and change nothing: the caller's match needs fixing, not a concurrent writer or stale review.
- Refuse a missing or empty `--match`, and a positional these commands do not take, as `invalid_request`. Previously `memory replace "<old>" "<new>"` joined both into the text and matched every entry; `filemap remove <path>` removed the only row of a one-row map.
- Report an unresolved or ambiguous project name (`memory move --to`, `project move`, `backfill --project`) the same way. `review_changed` remains for reviewed-snapshot, exact sync-replay and pending-listing changes.

## 0.62.24 — 2026-10-19

**Diagnostic traces**

- Add **`trace capture|show`** for linked Claude/Codex actions and successful observations, with scrubbing, source hashes and explicit omission counts; automatic native review capture is opt-in.
- Keep traces local and separate from the reviewer digest. Provider success flags do not verify task outcomes.

**Skill experiments**

- Add **`skills evaluate`** for exact pending coding skills: freeze baseline, candidate, fixtures and verifier; require training improvement, validation non-regression and preservation of each replay success.
- Consume final tests once; retain immutable candidates, task traces and reports. Human approval remains required; the included deterministic fixture does not measure real model improvements.

**Quality checks**

- Check a **16 KiB** skill cap, excessive growth and operator-supplied answer markers before execution; label changed proposals/baselines stale and damaged evidence unavailable in pending review.
- Scripts require human terminal authority and run without inherited credentials. They are trusted local code, with process deadlines and output limits; no sandbox or model adapter is supplied.

## 0.62.23 — 2026-10-19

**Background review history**

- Fix **`worker::provider`** and **`run_claude`** saving background reviews as resumable user sessions; disable session persistence for Deriver, Dreamer and their shared review callers.
- Retain that setting during OAuth retries. Existing session files and Desktop imports require separate archival.

## 0.62.22 — 2026-10-13

**Codex memory writes**

- Fix **`standalone::authority`** and **`detect_writer`** ignoring Codex session markers; interactive memory writes now apply instead of staging or receiving `untrusted_write`.
- Infer **`source_engine`** from Codex or Claude caller markers when **`LORE_ENGINE`** is unset; explicit overrides still win.
- Retain hook staging, detached-write gating, and MCP proposal review; empty session markers and engine labels grant no write authority.

## 0.62.21 — 2026-10-12

**Reviewed Python codegraph snapshots**

- Allow Python paths through **`codegraph_snapshot_read_v1`** and **`codegraph_snapshot_store_v1`**, retaining exact-source rehash checks.
- Keep Python snapshot binding `unknown`: syntax candidates do not prove semantic imports, calls, or name resolution.

## 0.62.20 — 2026-10-09

**Reviewed codegraph snapshots**

- Add **`codegraph_snapshot_read_v1`** for worktree-scoped Rust syntax snapshots. Reads recheck the requested source hash and return unknown binding; other-file candidates remain unverified.
- Add **`codegraph_snapshot_store_v1`** and **`lore-rs codegraph store`** with terminal review and revision checks. Snapshots stay local; no TUI background write or sync occurs.

## 0.62.19 — 2026-10-09

**Pending summary completeness**

- Fix **`pending_for_sessions_v1`** reporting `complete: true` and zero pending when `pending/*.json` has an invalid or non-UTF-8 filename stem. These entries now make every requested session incomplete; valid IDs remain visible.

## 0.62.18 — 2026-10-09

**Session-scoped pending review**

- Add **`pending_for_sessions_v1`** with source-project proposal IDs and explicit incomplete states for legacy, unreadable, overflow, or unresolved claims.
- Serialize pending reads with stage, resolve, sync, and project-move writes, so a complete result describes one namespace snapshot.

## 0.62.17 — 2026-10-04

**Internal sessions with an earlier assistant row**

- Fix **`index::parse_record`** missing LORE's own provider sessions that start with an assistant row (the "Not logged in" first attempt): the prompt now flags the session when no earlier row is a user row and drops the rows already read.
- On a live store 161 such sessions were indexed as normal work after 0.62.14; `lore index --force` removes them.

## 0.62.16 — 2026-10-04

**Index with an over-limit transcript**

- Fix **`lore index`** aborting every run when one transcript exceeds a size limit (256 MB file, 8 MB line, 20000 messages): **`index::index`** now refuses that file alone and reports it as **`refused`**; other errors still abort.
- On a live store a 518 MB Codex rollout blocked the index after the 0.62.15 fix; the new test indexes a small session beside a transcript with a line past the limit.

## 0.62.15 — 2026-10-04

**Index with an oversized session**

- Fix **`lore index`** aborting every run when one session's messages exceed a sync frame (1 MiB): **`index::emit`** now indexes that session locally and skips only its `msgs` operation, where it used to roll back the whole index transaction.
- Verified on a live store: one 2.3 MB session had frozen the index at 295 sessions; the new test indexes a 1.2 MB session beside a small one.

## 0.62.14 — 2026-10-04

**Own sessions and large messages**

- Fix **`scrub::scrub`** refusing any message over ~100 KB: the key-value patterns spend ~10 backtracking steps per byte against a cumulative 1M budget. Inputs over 32 KB now get a 128M budget; matches are unchanged.
- Fix LORE's own reviewer, dreamer and graph-derive sessions being indexed and reviewed as work: **`index::internal_prompt`** flags them by their opening line and Claude-engine indexing skips them.
- Record internal sessions as reviewed so `lore doctor` stops counting them as backlog (210 of 315 on one live store); `lore index --force` drops rows indexed earlier.

## 0.62.13 — 2026-10-02

**Historical sync replay**

- Fix **`sync_seed._replay_bucket`** and **`sync_admin::replay`** to translate signed remove and replace keys from the author's project slug before checking replay coverage.
- Keep the original signed operation unchanged; `lore sync seed` now identifies file-map entries missing after cross-machine replay.

## 0.62.12 — 2026-10-01

**Platform documentation**

- Document Linux and macOS verification, native Windows limits and the unverified WSL 2 route in the README and manual.
- Align the Codex plugin manifest with the 0.62.12 release.

## 0.62.11 — 2026-10-01

**macOS native build**

- Compare **`files::link_at`** device and inode identities with checked conversion across Linux and macOS stat types.
- Add macOS Rust build coverage for the native memory carrier.

## 0.62.10 — 2026-10-01

**Sync safety and review scope**

- Retry failed signed native effects only with their original authenticated proof, without advancing the pull cursor past a failed effect.
- Preserve locally owned or edited skills during sync; stage conflicting changes for review and report failed removals.
- Bind staged project belief reviews to their checkout, including older proposals without an explicit project field.
- Keep peer cursors separate by URL path and advance past excluded terminal pages using the scanned stream position.
- Refresh indexed search rows when a live transcript is truncated or rewritten.

## 0.62.9 — 2026-09-30

**Pending review scope**

- Fix **`pending::visible`** to hide project-bound file-map, skill, and belief
  proposals outside their project in listings and exact review.
- Keep **`status.pending`** as the whole-store count; the pending browser shows
  global proposals and those for the current project.

## 0.62.8 — 2026-09-30

**Credential scrubbing**

- Fix **`scrub::replacement`** to recognize only redaction markers LORE emits.
  Unknown marker text in a secret field is redacted during replay and ingestion.

## 0.62.7 — 2026-09-30

**Historical sync convergence**

- Fix **`sync_apply`** to quarantine signed belief operations with missing UID
  references. Keep their original payloads and MACs for audit and relay.
- Fix **`sync_apply._envelope_error`** to accept signed session message snapshots
  up to 4 MiB, matching the native receiver; other operations retain the 1 MiB cap.
- Fix **`sync_network::apply_drained`** to report dependencies resolved across
  chunks as applied. A private replay settled 4,555 ops and quarantined 13.

**Evidence replay**

- Fix **`scrub::scrub`** to preserve existing redaction markers without adding
  closing brackets during signed belief evidence replay.

## 0.62.6 — 2026-09-30

**Historical session replay**

- Fix **`sync_apply::newer`** to compare session snapshot order in SQLite without
  loading prior payloads under the smaller generic text limit.
- Receive large signed session snapshots in sequence. Historical null belief
  references still fail closed and require source repair.

**Network tests**

- Serialize environment-changing peer tests so parallel runs retain their
  configured endpoint identity.

## 0.62.5 — 2026-09-30

**Historical sync repair**

- Fix **`sync_admin::resign`** to apply receiver envelope checks and class-specific
  signing limits. Valid large local session operations can now be re-signed.
- Keep invalid oversized memory operations unsigned. Foreign unsigned history
  still needs authentic source provenance before it can be applied.

## 0.62.4 — 2026-09-29

**Session sync**

- Fix **`sync_apply::validate_envelope`** to receive signed session message
  snapshots up to 4 MiB; keep per-row limits and signature checks.
- Preserve failed cursors when oversized unsigned data cannot enter review.
  Historical unsigned operations still require reconciliation.

**Pending review**

- Expose **`pending_cluster_v1`** through the native dispatcher using the
  existing CLI clustering rules; individual review and approval stay exact.
- Fix **`pending::archive_uid`** to match portable identities as data keys.
  Resolve 46 previously failed signed operations without changing trust gates.

## 0.62.3 — 2026-09-29

**Shared native settings**

- Fix **`Config::from_env_with_root`** to read saved caps, signing keys,
  stage switches and transport settings across CLI, hooks, MCP and DOXA.
- Preserve explicit environment overrides and isolate custom stores from
  host credentials. Reject malformed, oversized and unsafe settings files.

**Plugin compatibility**

- Fix **`bin/lore`** to accept newer carrier patch releases within the same
  major/minor version. Preview versions still require an exact match.
- Add isolated settings and carrier regressions; startup hooks continue
  to use installed binaries without compiling.

## 0.62.2 — 2026-09-28

**Native sync recovery**

- Respect advertised payload limits and split rejected HTTP 413 batches.
  Preserve settled cursors and refuse an oversized single operation.
- Retain each source's pull result and report incomplete exchanges as failures.
  Deduplicate endpoint aliases and require an explicit bootstrap source.
- Apply canonical receiver byte/count bounds and bounded bundle digests.
  Keep existing signed bytes, conflict gates and staged review semantics.

**CLI and verification**

- Wire recovery into the native CLI and list its full command families in help.
  Add real CLI, socket and signed-store regressions.
- Report unverified imports and possible partial writes as failed commands.
  Preserve their per-operation results and curated-memory gates.

**Cursor ownership**

- Bind hub/peer cursors to canonical endpoint and configured credential.
  Preserve legacy rows and safely replay instead of inheriting ambiguous cursors.
- Calculate backlog and freshness from active streams only.
  Keep missing-store status lazy and unavailable measurements unknown.

## 0.62.1 — 2026-09-28

**Codex documentation**

- Clarify shared user/project startup context, local transcript recall and
  explicit memory proposals in **`README.md`**.
- Distinguish the full Codex plugin from skill-only recall; document that
  Claude review and native MCP registration are separate.

## 0.62.0 — 2026-09-28

**Native plugin runtime**

- Route **`bin/lore`**, Claude/Codex hooks and MCP through the Rust core.
  Setup builds a version-matched carrier once; startup hooks never compile.
- Port standalone memory, belief, graph, review, skills and administrative
  commands; keep exact review, provenance and capacity gates.
- Preserve existing files and SQLite stores. Python remains a development
  compatibility library and interoperability oracle.

**Sync and administration**

- Serve pull-only peers with Hyper; use bounded Reqwest hub/peer clients.
  Require configured authentication by default and preserve signed bytes.
- Add native offline bundles, seed/resign and project relocation.
  Report partial effects and retain failed receipt cursors for retry.
- Stage setup memory imports for review; preserve curated user facts.
  Native hook cancellation terminates and reaps owned reviewer descendants.

**Validation and authority**

- Apply caller authority to the public bridge; reject untrusted reviewer files.
  MCP reports refused calls without terminating the request stream.
- Invalidate cached builds when embedded schemas/templates change.
  Restore both native launchers when installation fails partway through.

## 0.61.1 — 2026-09-28

**Sync replay**

- Fix **`_entry_for_key`** and native key lookup across checkout paths. Translate
  the local bucket while preserving the original signed operation and digest.
- Scope conflict lookup to the signed project identity. Preserve competing
  file-map wordings and target replacements/removals by exact entry text.

**Canonical files**

- Persist Python/Rust memory and file maps in identical Unicode text order.
  Existing files reorder on their next successful mutation; provenance remains.
- Keep cap overflow staged for review. Previously applied faulty records remain
  idempotent; affected files require comparison and manual reconciliation.

## 0.61.0 — 2026-09-27

- Add the canonical Rust core and native carrier for DOXA: shared memory and file maps, beliefs and graph evidence, bounded session indexing/history, context refresh, learned skills, pending review and signed sync replay. Existing Python stores and plugins remain compatible.
- Run native detached review and reconciliation with proven transcript bytes, frozen caller identity, bounded pipes and owned process groups; memory promotions remain proposals.
- Confine filesystem reads and atomic writes through pinned directories, bound database loading, and report landed partial effects instead of silently losing sync failures.
- Preserve original verified belief, memory and file-map provenance across Python/native replay; typed public sync metadata no longer falsely triggers secret refusal.
- Add read-only `lore-rs memory show` / `filemap show`, Python/native interoperability fixtures and a native CI gate.

## 0.60.2 — 2026-09-27

**Fix: an SSH key fingerprint was redacted, so `lore sync seed` re-seeded its memory entry forever.**

- **`lore_core/scrub.py`** exempts `SHA256:` + exactly 43 base64 chars (`ssh-keygen -lf` output).
  Any other 40+ base64 run, including one after a literal `SHA256:`, is still redacted.
- **`lore_core/sync_seed.py`** compares memory, file map and skill text through `scrub_secrets`
  before checking coverage, so any legitimately redacted entry stops re-seeding. 5 new tests.

**Fix: a supersede recorded before 0.60.1 with `by_uid: null` left the belief active on receivers.**

- `seed` no longer counts such an op as coverage and never emits one; `--apply` appends a correct
  supersede. Measured: 132 superseded on the source, 130 after import; now 132. 1 new test.
- Not fixed: 9 `reinforce` and 2 `edge` ops of the same vintage name no belief and stay deferred.

**Fix: skills imported into a custom `LORE_ROOT` were written to the real `~/.claude/skills`.**

- **`SKILLS_DIR`**: the default root still uses `~/.claude/skills`; any other root uses
  `<LORE_ROOT>/skills`. `LORE_SKILLS_DIR` still wins. 4 new tests in `tests/test_config.py`.

## 0.60.1 — 2026-09-26

**Fix: beliefs written by a LORE older than 0.50.0 never got a uid, so sync could not carry them.**
The one-time back-fill ran when the column was added; a stale 0.48.5 hook kept inserting after it.

- **`_backfill_uids`** in `lore_core/store.py` now runs on every connect for `beliefs` and
  `belief_outcomes`. Measured: 430 of 2001 beliefs on one store, 2026-09-16 to 2026-09-23.
- Run `lore sync seed --apply` afterwards to add the newly named beliefs and their edges to the log.
  1 new test in `tests/test_belief_uid.py`.

## 0.60.0 — 2026-09-26

**`lore sync seed` back-fills the op log for state older than the log itself.**

- Appends one signed op per memory entry, file map row, belief (insert, edge, status) and skill
  the log cannot reproduce. `export` and `bootstrap` previously shipped only a fragment.
- Dry run by default; `--apply` writes `sync_ops` only, in one transaction, after a
  `state.db.bak-<UTC>` backup. Existing op kinds only; machine memory and `pending` are not seeded.
- Idempotent: a second `--apply` appends 0. 12 tests in `tests/test_sync_seed.py`, including
  seed → export → import compared by content.

## 0.59.0 — 2026-09-26

**`lore sync resign` signs a backlog written before `LORE_SYNC_HMAC_KEY` existed.**

- Dry run by default: counts this machine's ops as unsigned, signed with the current key, signed
  with another key, or malformed. `--apply` signs the unsigned ones; `lore sync export` then succeeds.
- Writes only `sync_ops.mac`, in one transaction, after a `state.db.bak-<UTC>` backup. Ids,
  content, order and author are unchanged. Other machines' ops are never signed.
- `--replace-foreign-key` also re-signs own ops that carry a different key; off by default.
  8 tests in `tests/test_sync_resign.py`.

## 0.58.6 — 2026-09-26

- Approve a memory proposal as edited: `lore approve <id> --text "..."` applies
  the reviewer's wording instead of the staged one, and `--match "..."` makes it
  replace the existing entry that substring names — refused, never added as a
  duplicate, when nothing matches. It takes the same listing check, claim and
  archive as a plain approval. The archive keeps the staged text under
  `edited_from`, and the provenance ledger records the entry as approved,
  edited on approval of that id. A reworded or merged proposal no longer has
  to be rejected and rewritten by hand, which archived facts that landed as
  `rejected`.

## 0.58.5 — 2026-09-25

- Add an exact-snapshot approval and rejection API for trusted interfaces. It
  claims one pending file before mutation, verifies its reviewed bytes and inode,
  and preserves any replacement staged under the same ID.
- Require a recorded full review before applying unverified sync proposals.
  Partial archive failures report whether the curated write already landed, so
  callers can avoid an unsafe retry.

## 0.58.4 — 2026-09-25

- Add `index_live_fd(conn, fd, logical_path)` for callers that verify and open
  a transcript themselves. The live indexer reads the descriptor without
  resolving or reopening the logical path, preserves the caller's file offset,
  and shares the canonical cursor and full-index interleaving behavior.

## 0.58.3 — 2026-09-24

- Preserve canonical order when applying synced skills, sessions, and transcript
  chunks; reject malformed sync operations before recording them.
- Give distinct peers separate cursors, index complete live session tails, and
  give colliding synthetic project names stable unique slugs.
- Redact slash-prefixed encoded secrets, adjacent reference tokens, and quoted
  multiword credentials and URL passwords from stored memory and sync data.
- Claim reviewed proposals before applying their writes, and bind clustered
  pending listings to the reviewed content.
- Honor class opt-outs for deferred sync operations, advance Lamport time after
  manual approval, and report retried failures accurately.
- Serialize live and full transcript indexing so they cannot duplicate messages,
  and retain session metadata when live indexing runs first.
- Keep IPv6 peer cursors distinct and reject malformed message batches before
  they can suppress valid earlier session history.
- Redact connection passwords in IPv6 URLs and prose, and preserve caller-owned
  transactions during live indexing.

## 0.58.2 — 2026-09-24

- Reindex native Codex rollouts when DOXA sidecars change, including files
  whose session metadata appears after the bounded header probe.

## 0.58.1 — 2026-09-24

- Pending resolution claims the reviewed file before archiving. A concurrent
  replacement stays visible for a separate review, and a failed archive keeps
  its unique claim instead of losing a proposal.
- Session indexing removes a native Codex entry when a DOXA sidecar takes over
  its thread, and clears the rollout cache so removing the sidecar can restore
  native indexing. The sidecar check reads only a bounded rollout header.

## 0.58.0 — 2026-09-24

**One memory across Claude Code, Codex, and DOXA.**

- User and repo memories retain one shared scope. Approved facts now record their originating engine as informational provenance in the snapshot and provenance view. Belief evidence records the source engine too, without changing belief scope or confidence.
- Engine provenance survives signed sync through a hub, a direct peer, or a manual export/import bundle. Older entries remain valid and show no engine label when their origin is unknown; `lore-hub` treats the extra payload field as opaque.
- A portable Codex plugin manifest and session-start hook load the same LORE snapshot. Codex can read and explicitly propose memories through the shared skill; automatic Claude review is not run for standalone Codex sessions.
- The FTS5 index now includes standalone Codex user and assistant messages alongside Claude Code and DOXA sessions, with engine labels in search results. It skips internal Codex rollouts and DOXA duplicates, and excludes instructions, reasoning, and tool output.
- The transcript scrubber now redacts GitHub fine-grained PATs before indexing or sync. All 33 test files pass on the release branch.

## 0.57.0 — 2026-09-20

**The sync receiver verifies before it records, and nothing outside LORE_ROOT is ever written.**

- **`sync_apply.apply_ops`** verifies the MAC before an op takes a `(machine_id, machine_seq)` slot or bumps the clock; an unverified op sits under a partial index so the genuine op still lands. A keyless peer could shadow any machine.
- The page is validated before it is sorted, `lamport`/`machine_seq` are bounded to int64, and one op's exception lands as `applied = 4` (`failed`) instead of aborting every later pull. `unknown = 3` marks a class with no handler.
- A transcript op's `session_id` and project key are allow-listed and resolved under `ROOT/transcripts`; `LORE_SYNC_CLASSES` now gates receive as well as send (`skipped` in the report).

**Secrets stop at the scrubber, credentials stop at the hub's door.**

- **`scrub.py`** now redacts `KEY=<base64>`, `AWS_SECRET_ACCESS_KEY=…`, `secret_key:`, quoted `"password"`, base64 runs with `/` only and `sk-…` with underscores; prose, a short sha, a UUID and a URL path survive. Each string is a test.
- **`sync_client.py`** refuses cross-host redirects and strips `Authorization` otherwise, caps a response at 32 MiB and an op at 1 MiB, retries the hub's `503 busy`, stops on `409 op_id_conflict`, sizes batches from `/health`.
- `lore sync serve` says in its banner and `/v1/whoami` that loopback trust is same-user trust; optional **`LORE_SYNC_PEER_SECRET`** is a shared bearer required beside the identity header. A bad `Content-Length` is a 400.

**Approval means the text the human saw.**

- **`pending.apply_item`** validates the slug before any path (`memory_path`/`filemap_path` refuse `/`, `..`), lists a staged skill's body and diffs every install, and refuses an item whose bytes changed since `lore pending` listed it.
- Files are private: `umask 077` at every entry point, `ROOT`, `pending/`, `state.db` and `settings.json` at 0700/0600. The graph export escapes claim text; the dream and derive prompts carry the untrusted-data note the deriver had.
- Fix: `deriver.live_entries` keyed machine scope as `""`, so coverage was measured against a file that never exists.

**Docs and tests.** `docs/sync-protocol.md` §5.2, §5.5 (new), §6, §6.2, §6.6, §7, §8, §9; `docs/manual.md` for `LORE_SYNC_CLASSES`, `LORE_SYNC_PEER_SECRET` and the pending rows. 67 new tests, each failing on 0.56.0; 752 green, 14 pre-existing environmental failures on the author's box that CI does not see.

## 0.56.0 — 2026-09-18

- New **`lore_core/sync_peer.py`**: `lore sync serve` and the peer client, so two machines converge with **no hub**. `pull_targets` hands hub and peers to the same `pull_ops`: one drain, one canonical order, one MAC check, one apply engine.
- Loopback bind by default. A non-loopback bind refuses to start unless the operator says so in words, rather than opening a port that only serves refusals. A Tailscale identity header counts only on the loopback listener.
- A forged op from a peer is staged `unverified` and applied by nothing. Proven against a build with the check removed, which does apply it — so the assertion cannot pass vacuously.
- Fix: the hub's peer key was unnamespaced, so a tailnet node called `hub` would have shared the hub's cursor row and the two transports would have resumed each other's drains.
- The README describes sync for the first time, led by the containment: nothing leaves the machine until a hub or peer, a token and a key are configured, and a receiver holding no key stages everything.
- Tests: `tests/test_sync_peer.py` (43, new). 27 files green by exit code on Python 3.11 through 3.14.

## 0.55.0 — 2026-09-17

- New **`sync_client.py`** + **`sync_cmds.py`**: `lore sync push`, `pull`, bare `sync`, `bootstrap`, `login`, `classes`, on stdlib `urllib`. A pulled page sorts into canonical order before it applies: paging order is never merge order.
- A **detached pull at SessionStart** and a push after the review worker's `dream_run`, guarded by `LORE_SYNC_PUSH_AFTER_REVIEW`. Hook-path failures stay silent, the explicit command is loud, and `UserPromptSubmit` is untouched.
- Fix **`peer_state`**: it never committed, so sqlite3's legacy isolation held the transaction open and later reads missed ops others had committed. A caller that touched it then wrote memory pushed an empty log, reporting success.
- Fix **`gate.append_pending_stage_op`** (#74): `db_connect` now imports at module level. Resolved at call time it went through `sys.modules`, so two `lore_core` instances in one process cross-wrote each other's staging ops.
- **`docs/sync-protocol.md` §6.1** names a third `403`: a push whose batch `machine_id` is not the token's machine. `lore-hub` 0.1.1 enforces it; the contract had not said so.
- Nothing syncs unless configured, and no key means every op stages unverified (§5.3). Tests: `test_sync_client.py` (21, new), `test_sync_hub.py` (10, new, skipped without a hub). Suite 566 across 26 files.

## 0.54.0 — 2026-09-16

- New **`lore_core/sync_apply.py`**: applying a pulled op is a pure function of `(local state, op)`. Canonical order is `(lamport, machine_id, machine_seq)` and never a wall clock, so every node converges alike.
- **An op whose `mac` is missing or wrong is staged `unverified`, never applied** — as is every op on a receiver holding no key. Checked against a build with the check removed, where the same forged entry reaches `USER.md`.
- Every merge rule in the design: memory and file map add/remove/replace with all three conflict cases, belief insert/fold/supersede/edge/outcome, pending stage/resolve, skill put. An edge whose endpoint is unknown waits and retries.
- **`suppress_append()`**: applying a remote op authors no op of its own. Without it each machine re-authored what it received, amplifying without bound and poisoning its own push cursor.
- **`lore sync status`** gains `waiting:`, `unverified:` and `conflicts:` sections, backed by new `sync_conflicts` and `sync_remote_records` tables.
- Nothing syncs yet: no transport exists, so this only applies ops handed to it. Tests: `tests/test_sync_merge.py` (19, new). Suite 535.

## 0.53.0 — 2026-09-16

- **`lore approve`** refuses a skill proposal whose name is not one lowercase, hyphen-separated path component (**`SKILL_NAME_RE`**). A model-authored name such as `../x` could write outside the skills directory on approval.
- Enforced twice. **`stage_write`** and the deriver refuse an unsafe name before it enters the pile; **`apply_item`** re-validates and resolves both the install target and the retire graveyard inside their directories.
- Refusal, not rewriting: the deriver used to substitute `-` for disallowed characters, which turned a traversal attempt into an innocuous name a reviewer would never suspect.
- **`archive()`** writes the copy to a temp name, fsyncs, renames it, then unlinks the source. A failed copy leaves the proposal in `pending/`, raises, and appends no resolve op. A corrupt source is quarantined to `pending/corrupt/`.
- `lore approve` and `lore reject` report an archive failure per proposal and leave it pending for retry, instead of claiming success.
- Found by the panel review, both external families independently on both defects. Tests: `tests/test_pending_safety.py` (15, new). Suite 516.

## 0.52.0 — 2026-09-16

- New **`lore_core/sync_oplog.py`**: every mutation to a synced class appends one op row, in the same SQLite transaction as the mutation. A store becomes a function of its log, which is what the sync design rests on.
- Four tables: **`sync_ops`**, `sync_machine`, `sync_peers`, `sync_belief_aliases`. Machine identity is a persisted uuid4; the hostname is a label, never the id.
- Order is Lamport, then machine id, then `machine_seq`, so it never reads a wall clock. `created` is for a human to read and for nothing else.
- Canonical bytes and the MAC match the wire contract's golden fixtures exactly, so a receiver built against the contract verifies what this writes. With no key configured an op carries a null mac rather than refusing.
- Payloads pass through **`scrub_secrets`** before they reach the log, and `LORE_SYNC_CLASSES` and `LORE_DISABLE_SYNC` decide what is written at all.
- **`lore sync status`** reports the machine, the unpushed count, the classes and the peer cursors. No network code yet: push and pull are the next PR.
- Measured: 3,000 belief-insert ops replay in 1.54s, 0.512ms each. Tests: `tests/test_sync_oplog.py` (39, new). Suite 501.

## 0.51.0 — 2026-09-16

- New **`project_key(cwd)`**: a project's identity on the wire, from its `origin` remote with scheme, `.git` and case normalised, so two checkouts of one repository agree. No remote, or a git failure, falls back to the slug.
- New **`sync_projects`** table maps key to slug. An author records its own pair; a receiver meeting an unknown key gets a synthetic `sync-<key>` slug and a store there.
- **`lore inject`** reconciles identity: a synthetic slug for this key spawns `lore project move` detached, so the store re-files once and the second run is a no-op. Failures are swallowed; inject never fails over this.
- **`project_move`** now re-points `sync_projects` rows in the same commit as the move, so a concurrent inject sees a settled state instead of racing a separate update.
- **`project_root`** also degrades on a git timeout, not only on `OSError`. It previously let a timeout escape the fallback chain.
- **`lore doctor`** prints the key beside the slug. `project_slug()` is unchanged and no transcript directory moves.
- Tests: `tests/test_project_key.py` (14, new). Suite 447.

## 0.50.0 — 2026-09-16

- Every belief and every outcome row carries a **`uid`** (uuid4) beside its integer id. The integer stays the local join key; the uid is the name a row can travel under. Two ALTER-inside-except migrations, each with a `CREATE UNIQUE INDEX`.
- Existing rows **backfill once**, at the next `db_connect()`. Measured on a synthetic store of 8,000 beliefs and 20,000 outcomes: 0.098s for the migration, 0.0006s for the second open, which does nothing.
- The backfill `UPDATE` commits explicitly. DDL auto-commits, the update does not, so a connection closed without another write would have rolled the backfill back while the ALTER stayed done.
- Staged proposals carry a `uid` in their payload (**`stage_write`**, **`stage_proposals`**). The `<stamp>-<nn>.json` filename is unchanged, because `resolve_ids` sorts on it.
- **`belief_edges`** and **`belief_edge_assertions`** get no uid: on the wire they are addressed as `(src_uid, dst_uid, rel)`, which their composite key already means.
- Nothing syncs yet, and nothing changes for a reader: `lore belief show` and `lore belief list` print the integer id exactly as before. This is groundwork for the op log.
- Tests: `tests/test_belief_uid.py` (15, new). Suite 433.

## 0.49.0 — 2026-09-12

- New **`lore project move <old> <new> [--dry-run]`** re-files a project identity: beliefs, evidence, session index, staged proposals, `MEMORY.md`, file map. A slug is a flattened path; a moved checkout leaves its store under a dead slug.
- Measured on the 2026-09-12 laptop reorganisation: 1,022 of 1,131 active beliefs, 1,358 evidence rows, 911 sessions and all 582 staged proposals sat under dead slugs; `approve` would have written into emptied `MEMORY.md` files.
- `<old>` may be a bare belief subject (`finch-releases`, `infra`, `doxa-ci`): free-form peer subjects are accepted by `belief add`, read by nothing that queries by project. 12 such beliefs folded into their projects.
- A claim `<new>` already holds verbatim is superseded by its row via **`belief_supersede`**, evidence and edges carried. Memory and file-map rows go through `memory_move` / `filemap_add`, cap and provenance unchanged.
- A slug's leading `-` reads as `-h` to argparse: the dash-less spelling is accepted, `--` before the positionals is the other form, a path that exists is the recommended `<new>`.
- Not covered: `lore index --force` re-reads transcripts from their original directories and re-files those sessions under the old slug. Manual says so.
- Tests: `tests/test_project_move.py` (10, new). Suite 418.

## 0.48.5 — 2026-09-12

- Fix **`pending --cluster` labelled clusters with path fragments**: the label was the slug's last dash token, so `…-meeting-ai` read `ai`, `…-re-ab-harness` read `harness`, a worktree read `menu` — lanes that are not memory stores.
- **`cluster_label`** shows the lane approve writes into: `(user)`, or `(project/<slug minus the home prefix>)`, so `Schreibtisch-doxa` and `repo-docwilde-doxa` stay distinct instead of both reading `doxa`.
- **`cluster_key`** blocks user rows as one pile. User memory is one store; keying it per session project spread 21 user rows over four repo-named lanes. Live pile: 13 user clusters → 11. Project rows still key on their slug.
- The Haiku adjudicator is unchanged — it only splits blocked groups; blocking and labelling were wrong.
- `/lore:pending` gains a lane column; a lane naming a checkout that no longer exists routes with `lore memory move`, not approve.
- Tests: `tests/test_clustering.py` (20; 8 new). Suite 408.

## 0.48.4 — 2026-09-11

- User memory cap 4500 → 9000 chars (`LORE_USER_CAP`). User memory holds who the user is across every project, so it fills with facts that never stop being true while project memory rotates with the repo — a live store sat at 99% and met every new fact with consolidation pressure that deletes signal rather than drift. 9000 chars costs ~2250 tokens per session.
- `pending --cluster` groups a backfill pile by **meaning, not word overlap**. On a 752-row store, true duplicates scored jaccard 0.11-0.54 while the old single threshold sat at 0.42 inside that range: it split the very themes it existed to merge, leaving 231 of 242 clusters at n=1. Lexical similarity is now the recall filter and a model is the judge.
- Blocking keys on `(project, scope)` and takes the max of jaccard and either containment, so a terse line restating a verbose one still pairs. At 0.30 it keeps every known duplicate while discarding 99% of the 282,376 pairs, and one batched `haiku` call splits what survives into same-fact groups. `LORE_CLUSTER_MODEL=off`, no claude on PATH, a refused call or unparseable output all leave the lexical grouping standing.
- Grouping is single-link over members rather than against a group's union of tokens. A union grows with every member it absorbs, so the Jaccard denominator grew too and a cluster got harder to join the more it held.
- A split that would drop a row is discarded whole: a row lost between blocking and display is a staged proposal nobody sees.
- Each cluster line carries its scope and project, so a pile spanning several repos reads as lanes instead of one list.
- Clustering uses its own tokenizer and threshold. `overlap_tokens` and `containment` are untouched, because they decide what never gets staged and their callers are calibrated to them.
- Tests: `tests/test_clustering.py` (12, new), `tests/test_config.py` (17; 2 new, pinning the cap default and the env override). Suite 419.

## 0.48.2 — 2026-08-28

- The co-derived hint pointed at the whole asserted view, which is exactly what the cluster note warns produces an unreadable ribbon — the tool argued with itself. It now points at `--belief <id> --depth 2`, and says why filtering the whole graph fragments it: co-derivation is what holds the drawn clusters together.
- Tests: `tests/test_graph.py` (85; 1 new, asserting the two notes agree). Suite 386.

## 0.48.1 — 2026-08-28

- New `--max-clusters` (default 8), and it is the knob that decides whether a view is readable. Mermaid stacks disconnected clusters vertically, so a view's shape follows how MANY islands it draws, not how many nodes: measured on a live store's asserted-only graph, the top 1/3/6 components render at aspect 2.87/0.83/0.48 and read fine, while all 44 render 1188x13814 — aspect 0.09, fitting at 5%, legible at no zoom level. A 60-node cap over three-node islands is already 20 clusters, so the node cap could not prevent it.
- The note names the clusters left out and how to see them, rather than silently drawing a fraction: `8 largest cluster(s) of 44 · 438 unrelated belief(s) not drawn`.
- `/lore:graph` states that `--rel` asserted-only will fragment, because the co-derived edges it removes are what hold the default view together. It is the right view for reading one relation and the wrong one for a first look.
- The default view is unchanged — its mermaid source is byte-identical, verified against a file written before this release.
- Tests: `tests/test_graph.py` (84; 5 new). Suite 385.

## 0.48.0 — 2026-08-28

- The graph viewer **pans and zooms by mouse**: drag to pan, wheel to zoom, double-click or `f` to fit, `+`/`-` to step. The wrapper stopped being an `overflow:auto` box — a 3657x5661 diagram in a 1000px pane is not navigable by scrollbars, and moving around one is the whole point of the view.
- Zoom is **anchored on the cursor** (`tx = mx - (mx - tx) * (ns / s)`), so the wheel magnifies what the pointer is over instead of the top-left corner. Verified live: the graph point under the cursor was identical before and after a zoom from 0.118 to 0.203.
- A `deltaMode === 1` wheel (lines, not pixels) is scaled before use; unscaled, a notch barely moves the zoom.
- The page **fits the diagram on load**, so the first paint shows the whole graph rather than its top-left corner.
- Drag uses pointer capture, so a gesture that leaves the window still ends cleanly.
- `/lore:graph` and the auto-triggered skill document the controls, the `view` argument and `--rel` for hiding the co-derived hairball.
- Tests: `tests/test_graph.py` (79; 5 new). Suite 380.

## 0.47.1 — 2026-08-28

- Fix **`lore graph html` showed raw mermaid source instead of a diagram**. `initialize({startOnLoad: true})` hooks `DOMContentLoaded`, which a dynamic `import()` always resolves after, so mermaid loaded cleanly, logged nothing, and never touched the `<pre>`. The page now calls `run({querySelector: "pre.mermaid"})` explicitly and then checks for an SVG, since a silent no-op is this surface's failure mode.
- The stall message names the `file://` case: a local page is a null origin and a browser may refuse the module fetch, so serving the file over http is the fix rather than a missing network.
- Verified in a real browser at 500 beliefs: 60 SVG nodes, real edge labels, no `flowchart LR` text left in the body.
- Tests: `tests/test_graph.py` (74; 3 new). Suite 375.

## 0.47.0 — 2026-08-28

- `lore doctor` reports the **belief graph**: stored edges, how many are asserted, superseded beliefs still missing a `supersedes` edge, and the exact command for each gap. A fresh install has an empty graph and nothing else said so — neither the free structural pass nor the cheap asserted one runs on its own, so a store could sit for weeks with a graph nobody knew was empty.
- A store with fewer than two active beliefs reports `nothing to relate yet` instead of nagging.
- `/lore:setup` gains a gated graph step: offer `lore graph backfill` (free) when there are no edges, then `lore graph derive --dry-run` to price the asserted verbs before running them. It explicitly does not offer `lore backfill` — that re-reads transcripts and produces beliefs, a different job at a much larger spend.
- `skills/lore/SKILL.md` describes the graph, so the auto-triggered skill can reach `stats`, `neighbours`, `path`, `html`, `backfill` and `derive` instead of only the memory and search tiers. It states the read rule too: an edge says two beliefs are bound, not that either is true.
- Tests: `tests/test_graph.py` (71; 5 new). Suite 372.

## 0.46.0 — 2026-08-28

- New **`lore graph derive`**: asks a model for relations between the beliefs the store already holds. The five verbs are judgements about *claims*, not about the transcripts claims came from, so this reads no transcript — a whole 500-belief store is one call of ~22k tokens against the tens of millions it costs to page a few hundred sessions back through the deriver. It writes no belief and changes none.
- `--dry-run` prints the prompt and its token estimate and calls nothing. `--subject` (repeatable) or `--all` set the scope; the default is `user`, `user-model` and the current project, so cross-subject edges are reachable. `--max-edges` (60) and `--model` (default `LORE_DREAMER_MODEL`).
- Every returned id is checked against the set the model was shown and every verb against `BELIEF_RELATIONS`; a hallucinated id, an invented verb, a self-loop or a malformed entry is dropped and counted, never written. `supersedes` is refused — a structural transition is not a judgement a model may assert.
- The assertion id is **stable** (`DERIVE_SESSION`): a derive pass reads the same claims however often it runs, so re-running it is not independent corroboration and must not inflate an edge's distinct-session support off one store read.
- The prompt states what NOT to emit, since precision is the whole value: two claims about the same file, tool or project are not related, a resemblance is a duplicate rather than a relation, and most pairs have no edge. Measured live on a 5-belief subject: 3 proposed, 3 written, 0 dropped.
- `/lore:graph` corrected. It said the asserted verbs "cannot be backfilled without re-deriving" — true of what was built, not of what was possible. It now names both paths and what each actually buys.
- Tests: `tests/test_graph.py` (66; 11 new, model call stubbed). Suite 367.

## 0.45.0 — 2026-08-28

- Learned skills join the graph-context block as a **second tier**. New **`skill_candidates`** (`lore_core/deriver.py`) ranks them by track record: a recipe whose last outcome is a success and whose successes outnumber its failures comes first, then tested, then untested.
- Beliefs fill first, which makes "a high-confidence belief outranks a confirmed skill" structural rather than a sort key a later edit could invert. A recipe cannot displace a belief.
- Filling beliefs against the whole cap made the tier decorative — five matching beliefs took 1173 of 1200 chars on a live store and no recipe ever appeared — so `SKILL_RESERVE` (320, or a quarter of the cap) is held back when a recipe qualifies, and returns to the beliefs unused.
- **A reserve never costs the first belief.** The header runs to ~280 chars, so on a small cap the reserve left no room for one belief line and the block came back empty; the fill now re-runs against the whole cap when reserving yields nothing.
- An **untested** recipe is admitted but labelled `UNTESTED` and sorted last. Gating the tier on a confirmed record would leave it permanently empty on a store where nothing has recorded a skill outcome — 8 learned skills, 0 with any usage record.
- Relevance needs **two** shared tokens once a prompt has three: `wireguard nmcli setup on linux mint` shares `setup` with a cloudflare-tunnel recipe and `linux` with a laptop-hardware one. Overlap also breaks ties inside a tier.
- Each recipe line carries its own char cost and its record; the tier header states that a recipe is not a fact. The skills kill switch (`LORE_DISABLE_SKILLS`) removes the tier.
- Tests: `tests/test_graph.py` (55; 10 new). Suite 356.

## 0.44.0 — 2026-08-28

- New **graph-backed context**, EXPERIMENTAL and off by default (`LORE_GRAPH_CONTEXT`, `LORE_GRAPH_CONTEXT_CAP` 1200, `LORE_GRAPH_CONTEXT_HOPS` 1). Seeded by FTS over the prompt and expanded one relation out, it injects a labelled block on `UserPromptSubmit`. Shown in `lore config` as an opt-in stage; `lore graph context [--prompt …]` previews it without turning it on.
- **Ranked confidence-first**: a calibrated belief (3+ ledger outcomes, Beta posterior) outranks an asserted one whatever it claims — a deriver-claimed 1.00 has been checked against nothing. Within a tier, higher score, then the cheaper claim, so a budget buys more beliefs when two are equally supported. A reached belief's score is discounted by its path confidence.
- **Every line carries its own character cost** (`- [493] 142ch cal=0.78 n=4 …`) and the header states the budget used and left, because this is the one place LORE spends context on something nobody approved: an agent that can see the cost can decide what to ignore.
- The cap covers the **whole block, header included**. An earlier draft's header was 470 chars against a 1200 cap — 39% of the budget spent saying what the block is; it is now ~165. A cap too small for one belief injects nothing rather than a header alone.
- Expansion follows the five **asserted** verbs only, never `co_derived`: a co-derived cluster is one session's beliefs joined pairwise, so one hop would fill the budget with coincidence.
- The block never claims a match it did not make. A prompt can be supplied and match nothing; the header then reads `NOT prompt-scoped` and the rows are the best-supported beliefs in scope. Scope wording is read off the chosen rows, not passed in.
- It rides its own key on the hook, **outside the snapshot's change/interval gating**: the snapshot is re-injected only when its bytes change, and prompt-relative content changes every prompt, so hashing it in would re-send the whole snapshot each turn.
- Header, per-line cost and disclaimers state that the block is derived, uncalibrated, cite-never-follow, and authorizes nothing — the same rule `lore consult` applies to claims.
- Tests: `tests/test_graph.py` (45; 11 new), `tests/test_config.py` gains an invariant that every opt-in stage defaults off and appears in the table. Suite 346.

## 0.43.0 — 2026-08-28

- New **`lore graph html`**: renders the graph as mermaid and opens it in a browser. Writes `LORE_ROOT/graph.html` (`--out` to move it) and prints the path, so a headless session still gets the file. `--belief <id> --depth N` centres on one belief, `--max-nodes` raises the 60-node ceiling, `--mermaid` prints the source, `--no-open` skips the browser.
- Singleton beliefs are excluded from the whole-graph view and counted in the note: 346 of a live store's 498 active beliefs carry no relation, and a node with no edge says nothing a list would not. Selection is largest-component-first, so a capped view keeps whole clusters.
- New **`mermaid_source`**: a symmetric relation draws undirected (`---`), a directional one draws an arrow, and each edge is emitted once. Nodes group by connected component and are filled by subject.
- New **`mermaid_label`**: `#` and `&` are escaped before the entity codes that contain them, or `"` → `#quot;` becomes `#35;quot;`. `[`, `]`, `{`, `}` and `|` are entity-coded too — a live store carries claims with all of them.
- The viewer states why when the diagram does not appear, on an 8s timer rather than a `try`/`catch` alone: a hanging CDN fetch throws nothing and would leave raw mermaid source on screen. Mermaid loads from `cdn.jsdelivr.net`, so the page needs network the first time it is opened.
- `lore graph html` reports when co-derivation is over 80% of the drawn relations, with the flags to exclude it — a co-derived cluster is one session's beliefs joined pairwise, which draws as a hairball.
- New `/lore:graph` command: the backfill flow, then the viewer. It states that the five asserted verbs cannot be backfilled without re-deriving, and never launches `lore backfill` without agreement on the spend.
- Tests: `tests/test_graph.py` (34; 8 new). Suite 334.

## 0.42.1 — 2026-08-28

- Fix **`format_edges`** (`lore_core/beliefs.py`): a structural edge rendered `n=0`, reading as uncorroborated. Now `observed`.
- Fix **`format_belief`** (`lore_core/beliefs.py`): renders `N evidence / M sessions` when the two differ. 8 of 582 beliefs on a live store had more rows than sessions.
- Tests: `tests/test_belief_edges.py` +3 (26). Suite 326.

## 0.42.0 — 2026-08-28
- New **`lore_core/graph.py`**: `adjacency`, `khop`, `best_path`, `simple_paths`, `components`, `communities`, `degree`. Stdlib only.
- New **`lore graph`**: `stats | neighbours | path | communities | backfill`. Read-only except `backfill`.
- Path confidence is the product over hops. `best_path` is Dijkstra on `-log(weight)`, so it prefers two strong hops to one weak one.
- Edge weight is distinct-session support, `1 - exp(-n/2)`, capped at `MAX_ASSERTED_SUPPORT = 0.99`. Structural edges weigh 1.0.
- Relation vocabulary split into three declared tiers: `BELIEF_RELATIONS` (deriver), `STRUCTURAL_RELATIONS` (`supersedes`, backfill only), `PROJECTED_RELATIONS` (`co_derived`, never storable). Asserted disjoint.
- `co_derived` is projected from `belief_evidence` at read time; sessions over `CO_DERIVED_MAX_SESSION = 8` dropped. 4,029 edges as cliques against 277 capped.
- New **`backfill_structural`** (`lore graph backfill`): writes `supersedes` from `beliefs.superseded_by`, idempotent. 38 edges on a live store; one lineage runs 6 hops.
- `/lore:ask` prints graph-reachable beliefs under their own heading; `lore consult` prints them below `CITE ONLY`.
- Tests: `tests/test_graph.py` (26). Suite 323.

## 0.41.0 — 2026-08-28
- New **`belief_edges`**, **`belief_edge_assertions`** (`lore_core/store.py`): typed relations between beliefs. Support is a count of distinct sessions, so one session restating a relation is one source.
- Five declared verbs in **`BELIEF_RELATIONS`**: `depends_on`, `specializes`, `explains`, `contradicts`, `applies_when`. `contradicts` is symmetric, stored lower-id-first.
- Deriver conclusions schema gains **`relates`**: at most 2 per conclusion, ids from `belief_neighbourhood`. Edges anchor at the belief the conclusion became, new or folded.
- Cross-subject edges allowed; cross-subject *folds* still refused (#50/#51).
- **`belief_supersede`** re-points edges onto the survivor; self-loops dropped, primary-key collisions absorbed.
- New **`lore belief edges <id>`**; `lore belief show` prints the same block.
- Fix **`project_identity_root`** (`lore_core/config.py`): `git rev-parse --show-toplevel` reports a linked worktree's own root, so `project_slug` minted a project per checkout. Now resolves via `--git-common-dir`. 42 proposals had been staged under 8 worktree slugs of two repos.
- New **`worktree_parent_repo`**: strips a `<container>/<name>` tail for a worktree already deleted, accepted only when what remains is a git repo. `project_root` still reports the worktree, which is what the file map relativizes against.
- Deriver and dreamer prompts: a git worktree is not a project.
- Perf **`pending.containment`**: split from `token_containment` so the `O(n²)` loops tokenize once per belief. `same_subject_pairs` 465ms → 48ms, arithmetic identical over 30,320 pairs.
- Tests: `tests/test_belief_edges.py` (22), `tests/test_worktree_identity.py` (17).

## 0.40.0 — 2026-08-27
- Fix (#51) **same-subject belief duplication**: one fact existed as four beliefs, each with one evidence row. `belief_insert` deduped on exact match only; the twins scored 0.56–0.94 containment.
- New **`same_subject_cover`** (`lore_core/deriver.py`): a conclusion over `LORE_DUP_CONTAINMENT` against an active same-subject belief attaches as evidence, not a new row. Active rows only.
- New **`belief_reinforce`** (`lore_core/beliefs.py`): factored out of `belief_insert`'s exact-match branch; both fold paths share it.
- New **`belief_neighbourhood`** (`lore_core/deriver.py`): 5 digest themes × 6 FTS matches into the deriver prompt. Conclusions schema gains `evidence_for` — cite an id instead of restating.
- New **`lore belief dedup-report`**: read-only same-subject containment pairs above threshold. Retracts nothing.
- Threshold held at 0.60, replayed over 52,210 live pairs.
- Tests: `tests/test_belief_dedup.py` (26).

## 0.39.0 — 2026-08-26
- Fix **`KV_SECRET`** (`lore_core/scrub.py`): an `op://` reference next to `GITLAB_TOKEN=` was redacted as if it were the secret, leaving an unrunnable command. New `REFERENCE_SHAPES` exempts pointer shapes — `op://`, `vault:`/`vault://`, `keyring://`, `${VAR}`/`$VAR`, `<placeholder>` — anchored against the whole captured value.
- `aws-vault:`, `gopass:`, `pass:` left out: no inline value-reference convention to anchor on.
- `HEX_RUN`/`BASE64_RUN` audited for the same class; unchanged.
- Relicensed to **AGPL-3.0-only**, dual with a commercial option. `LICENSE-COMMERCIAL.md` states the offer; `TRADEMARK.md` reserves the name. SPDX headers on every source file.
- Contact address is `docwilde@proton.me`.
- Tests: `tests/test_hardening.py` (29; 13 new).

## 0.38.0 — 2026-08-25
- Fix (#50) **cross-channel claim duplication**: the deriver wrote the same claim to both `user` and `user-model`. The prompt now states the channel rule — stated → `user`, inferred → `user-model`. Rationale: `docs/user-model-channel-separation.md`.
- Belief write site reuses #48's containment check (0.60, `LORE_DUP_CONTAINMENT`): a `user-model` claim already carried by `user` is dropped; the reverse is kept and reported. Zero false positives over 3,528 live pairs.
- New **`lore crosscheck`**: read-only cross-subject near-duplicate pairs above `--threshold`. Merges and retracts nothing.
- Conclusions channel gains the memory channel's drop-accounting.
- Tests: `tests/test_cross_subject.py` (29).

## 0.37.0 — 2026-08-25
- Fix (#48) **memory-proposal over-generation**: 1,240 rejections against 25 approvals, only 2% near-duplicates of each other. Analysis: `docs/memory-proposal-quality.md`.
- Proposal ceiling 5 → 3 (`LORE_MEMORY_PROPOSAL_CAP`), now one source of truth for prompt and staging. Runs hitting the old cap approved at 0.83% against 2.47%.
- Durability test replaced with ACT-NOT-KNOW: prescriptive/hazard wording discriminates approved from rejected, work-in-flight markers (PR/issue/SHA) do not.
- Stage-time containment suppression drops a proposal already covered by a same-scope entry. Threshold 0.60, replayed over 1,242 archived proposals. `replace` proposals exempt.
- Dropped proposals are counted and reported.
- Tests: `tests/test_proposal_precision.py` (26).

## 0.36.0 — 2026-08-24
- Fix (#43) **CLI writes bypassed the approval gate**: any hook, plugin or script calling `bin/lore.py` could write curated memory or beliefs directly.
- New **`lore_core/gate.py`**: every CLI write is classified by caller. Interactive (agent tool call) and terminal (human shell) apply; hook and detached stage in `pending/`. Signals and limits: `docs/write-gate.md`.
- The gate is advisory — forgeable by env var, with `LORE_WRITE_GATE=off` as the documented escape hatch.
- Every memory/filemap/belief entry records `writer`/`via` provenance; pre-release entries read `unknown`, never back-filled. New **`lore provenance`**.
- Deriver and dreamer writes unaffected: in-process, not CLI.
- Tests: `tests/test_write_gate.py` (31), verified against a real SessionStart hook.

## 0.35.2 — 2026-08-25
- User memory cap 2750 → 4500 chars (`LORE_USER_CAP`). A live store sat at 88% and forced consolidation every few writes.

## 0.35.1 — 2026-08-25
- **`lore_core`** is installable: `pyproject.toml`, hatchling, distribution `lore-core`. A bare DOXA clone previously failed to import 41 of 52 test modules. Plugin behaviour unchanged.
- Only `lore_core/` is packaged; `bin/`, `hooks/`, `commands/`, `skills/`, `assets/` stay plugin-path assets. The sdist carries `tests/` and `.claude-plugin/plugin.json`.
- Still stdlib-only (`dependencies = []`, now asserted by a test). No `[project.scripts]`.
- Version and license derive from `.claude-plugin/plugin.json` at build and run time.
- Tests: `tests/test_packaging.py` (16).

## 0.35.0 — 2026-08-24
- Fix (#40) **project memory attributed by cwd, not by subject**: a fact about repo A learned while in repo B was written to B. Deriver schema gains an optional `project` field; **`resolve_subject_slug`** matches it against known slugs (exact → unique suffix → unique substring) and never guesses between candidates. No-subject behaviour byte-identical.
- New **`lore memory move --scope project --match <substring> --to <slug|repo|path>`**: retroactive cleanup.
- Fix **`is_worker_transcript`**: read only the first 64KB, so a large preamble could misclassify LORE's own deriver output as a real session. Now reads the first 50 JSONL records structurally.
- Tests: `tests/test_issue40_project_subject.py` (31), `tests/test_worker_transcript_window.py` (8).

## 0.34.1 — 2026-08-24
- Fix **`dream_run`** (`lore_core/dreamer.py`): held the WAL writer lock across its model call. `dormant_sweep` opens a write transaction on any DML including a zero-row `UPDATE`, and the commit was conditional on rowcount — so every other writer on `state.db` failed with `database is locked` for the length of a sonnet call. Found when a 72-session backfill died mid-run. Now commits regardless.
- `busy_timeout` 5s → 30s.
- Tests: `tests/test_write_lock.py`.

## 0.34.0 — 2026-08-23
- New **project file map** (`lore filemap show|add|replace|remove`, `/lore:filemap`): a per-project `path — purpose` map at `LORE_ROOT/filemap/<slug>.md`. Own cap (`LORE_FILEMAP_CAP`, 4400), scrubbed on write, atomic. Paths repo-relative inside the project, absolute outside, `host:`-prefixed across hosts.
- The snapshot carries a one-line pointer, never the map body. Retrieval ladder becomes snapshot → file map → belief store → session index → re-derive.
- Deriver gains a `filemap` proposal kind: paths a session repeatedly rediscovered, staged and deduped like memory proposals.
- Tests: `tests/test_filemap.py`.

## 0.33.2 — 2026-08-23
- `/lore:context` called a nonexistent `memory list` — corrected to `memory show`.
- README env-knob docs cleaned up; `LORE_REFRESH_ON_CHANGE`/`LORE_REVIEW_SECS` added to Configuration.

## 0.33.1 — 2026-08-23
- `/lore:context` — the exact memory entries in context right now, verbatim, as tables.
- README: Commands + Hooks sections moved directly below "What you see at session start".

## 0.33.0 — 2026-08-23
- Change-triggered snapshot refresh, on by default — the UserPromptSubmit hook hashes the snapshot each prompt and re-injects only when its content differs from what the model last saw. `LORE_REFRESH_SECS` becomes an optional periodic floor; `LORE_REFRESH_ON_CHANGE=0` opts out.
- Mid-session deriver (`LORE_REVIEW_SECS`, off by default) — the same hook spawns a detached incremental review at most once per interval, so proposals can surface mid-session instead of only at SessionEnd/PreCompact.
- doctor reports both mechanisms.

## 0.32.1 — 2026-08-23
- motd stats box fits the terminal again — verbose char counts pushed it past 100 columns; newest-belief lines trimmed to 72 chars.
- README's "What you see at session start" shows a rendered screenshot instead of raw art, which garbled under font fallback on GitHub mobile.

## 0.32.0 — 2026-08-23
- `lore_core`: the implementation is now an importable package (config/scrub/store/memory/beliefs/deriver/dreamer/dialectic/pending/context); `bin/lore.py` becomes a thin CLI shim over it. One source of truth for the plugin and the DOXA terminal daemon. Byte-identical CLI (A/B-diffed across 25 commands); 68 tests unchanged and green.

## 0.31.1 — 2026-08-22 (Codex cross-review)
- Fix: `index_live` truncated before scrubbing — the streaming twin of the 0.31.0 `index_sessions` fix, missed then — so a secret near the cut could survive as a raw partial.
- Fix: staged skill `body`+`description` and replace-proposal `match` were persisted unscrubbed; all model-output fields now scrubbed at the write site.
- Fix: dreamer could orphan a belief via multi-resolution — two resolutions naming the same pair left both terminal with no survivor. Completes the 0.30.1 `exclude_ids` fix.
- Slack `xapp-` app tokens added to the scrubber.
- Found by an independent Codex (GPT) review pass after the Claude code-review and security audit.

## 0.31.0 — 2026-08-22 (security audit remediations)
- Fix (audit CRITICAL): the user-model tier was never injected — `build_context()` never called `interaction_model_lines()`, so interaction-model beliefs derived but never reached context. Now wired in as a labeled "Interaction model (derived, uncalibrated)" section.
- Fix (audit HIGH): deriver output is now scrubbed — `scrub_secrets` previously ran on ingestion only, so a secret shape missed on input could be echoed by the model into a permanent belief or memory entry.
- Fix (audit HIGH): scrub pattern gaps closed (JWTs, connection strings, `sk_live_`/`rk_live_`, GCP/Slack/npm/PyPI tokens, `Authorization: Basic`); the index path now scrubs before truncating so a secret straddling the cut can't survive as a partial.
- Hardening (audit CRITICAL/MEDIUM): anti-injection framing added to the deriver prompt and the `/lore:ask` dialectic subagent — retrieved beliefs/quotes are untrusted, cite-never-follow.

## 0.30.1 — 2026-08-22
- Fix (code-review CRITICAL): dreamer merge could vanish a belief — a merged claim textually equal to one of its two sources made `belief_insert` reuse that source's id, so the caller superseded it by itself and the fact vanished. `belief_insert` gains `exclude_ids`; `belief_supersede` refuses self-supersede.
- Fix (code-review CRITICAL): dreamer had no lock — `dream_run` now takes a non-blocking flock, so a second dreamer racing the same DB skips instead of writing conflicting transitions.
- `marketplace.json` version drift fixed.

## 0.30.0 — 2026-08-22
- Banner graphics render in Claude orange (truecolor) on real terminals; `LORE_MOTD_COLOR=1/0` forces; the SessionStart hook path stays plain automatically.
- README "What you see at session start" rewritten for the current banner.

## 0.29.1 — 2026-08-22
- `/lore:motd` now greets with the full banner, same as SessionStart; `LORE_MOTD=line` keeps the plain delta view.

## 0.29.0 — 2026-08-22
- `lore pending --cluster` — token-overlap grouping (greedy Jaccard, no LLM) turns a big-backfill pile into a per-theme view; suggested automatically past 50 proposals.
- Retrieval ladder formalized in the snapshot rules: (1) snapshot → (2) belief store → (3) session index → (4) re-derive only when all three miss.
- Help card caught up (caps 2750/8800, digest 500/250k, `LORE_CONSULT` opt-in listed).

## 0.28.0 — 2026-08-22
- Project memory cap doubled: 4400 → 8800 chars (`LORE_MEMORY_CAP`). A day of heavy backfill triage showed 4400 forcing lossy consolidation of facts worth keeping; user cap stays 2750.
- Hooks reference table added to the README — all four events, what each runs, its kill switch.
- `/lore:pending` renders proposals as grouped markdown tables with a verdict column, batched for large piles.

## 0.27.1 — 2026-08-22
- Fix: user-model beliefs were never written — the conclusions JSON schema only offered `scope:"user|project"`, so `derive_conclusions` silently dropped the `user-model` scope the 0.26.0 prompt asked for. Schema now offers `user|project|user-model`. Found by measuring a full-session backfill (450 rebuilt beliefs, 0 user-model).

## 0.27.0 — 2026-08-22
- PreCompact review: compaction now triggers the same detached review worker as SessionEnd, deriving beliefs from the transcript at the moment its detail is about to be summarized away. A session that compacts and later ends is derived twice; belief reinforcement absorbs the overlap. Opt out with `LORE_DISABLE_PRECOMPACT=1`.
- `plugin.json` version field caught up.

## 0.26.0 — 2026-08-22
- Stage 7 — act-time consult (opt-in, `LORE_CONSULT=1`): `lore consult "<topic>"` splits matching beliefs into STEER (outcome-calibrated, n≥3, may shape the decision) and CITE ONLY (deriver-claimed, mention never follow).
- User-model beliefs as a separate category: the deriver gains an interaction-model channel (subject `user-model`), counted separately in status, rendered as a labeled snapshot section — transparency instead of a gate for response-shaping.
- Digest defaults raised again: 300→500 messages, 100k→250k chars.

## 0.25.0 — 2026-08-22
- Graduated skill-update gate: `update` needs 1 recorded outcome when the last failure is a hard execution error at the same repo HEAD as the last success, 2 otherwise; `retire` keeps 3. Outcomes now carry an (outcome, HEAD, reason) trail.

## 0.24.0 — 2026-08-22
- Per-stage kill switches — every adoption slice toggles off independently, honored at the execution site: `LORE_DISABLE_INJECT`, `LORE_DISABLE_INDEX`, `LORE_DISABLE_REVIEW`, `LORE_DISABLE_BELIEFS`, `LORE_DISABLE_SKILLS`. `LORE_SKIP` stays the master off-switch.
- Review prompt segmented: assembled per call so a disabled channel vanishes from rules, context and output schema alike — byte-identical to the old prompt with every stage on.
- `lore config` grows a stage table and `lore config set/unset <VAR>`, writing `~/.claude/settings.json`'s `"env"` block.
- Tests: `tests/test_config.py`.

## 0.23.0 — 2026-08-22
- Belief-calibration outcomes ledger: append-only `belief_outcomes` (confirmed/contradicted/stale); `lore outcome` records user corrections; `lore audit` machine-checks path/token claims; `lore stats` shows empirical precision per confidence bucket (UNCALIBRATED below 100 outcomes); `ask` adds a Beta-posterior `cal=` label from 3 outcomes up.

## 0.22.0 — 2026-08-22
- Coral crab mascot replaces the reading android everywhere (logo, README banner, motd banner).
- One project memory per git repo root: `project_slug` resolves `git rev-parse --show-toplevel`, so a session in a subdirectory shares the repo's memory instead of forking a second scope.
- README refresh; repo renamed lore → LORE.

## 0.21.0 — 2026-08-22
**Hardening (design-review response):**
- Secret scrubber at both ingestion points (session digest + FTS index): API keys, bearer tokens, `key=value` pairs, PEM blocks, long hex/base64 runs → `[REDACTED:<kind>]`.
- Belief dormant tier: beliefs unreferenced for `LORE_BELIEF_DORMANT_DAYS` (45) age out of the evidence pack (confidence ≥0.95 exempt); re-include via `--include-dormant`.
- Honest confidence: `ask` labels confidence "deriver-claimed, uncalibrated"; the dialectic derives high/medium/low from evidence, not the self-report.
- `lore teardown [--dry-run]`: full uninstall, exports curated memory back to auto-memory format. `lore reset --index|--beliefs|--all` recreates the derived store; curated md untouched.
- Code-token search fallback: `snake_case`/dotted/camelCase queries merge a LIKE exact-substring scan into FTS results.
- Skill-loop attribution guards: outcomes recorded only on explicit evidence; update/retire proposals need 3+ recorded outcomes; every outcome stamped with repo HEAD.

**Multi-agent memory:**
- Per-agent identity: `LORE_AGENT_ID` → `derived_by` on staged proposals and per-outcome `by` records.
- `lore snapshot [--scope user|project|all]`: bare memory block for embedding into subagent prompts.
- Role-scoped views: `--scope` + `LORE_SCOPE` on snapshot/inject/refresh.
- Streaming index: `lore index --live` behind `LORE_STREAM_INDEX=1`.
- Fix: prompts travel via stdin, never argv — a dreamer prompt over 515 beliefs exceeded ARG_MAX.
- `/lore:pending` presents approvals as integrated multiple-choice prompts, skills judged in their own lane.

## 0.20.0 — 2026-08-22
- Full-transcript backfill: `review --full` pages the whole session through the deriver in windows, newest first, `--workers N` for parallel windows; `/lore:backfill` command.
- Digest defaults raised 140→300 messages, 28k→100k chars.
- Default memory caps doubled: user 1375→2750, project 2200→4400.
- Prompts travel via stdin, never argv — ARG_MAX exceeded at 515 beliefs.
- `lore motd` + `/lore:motd`: delta view.
- `/lore:help`: one-screen command + memory-model reference.
- Deriver: the fumble signal — a command retried with corrected flags becomes a skill proposal; skill quality bar (≥3 steps, env-specific).

## 0.19.0 — memory curated mid-session can reach the model mid-session (`LORE_REFRESH_SECS`)
## 0.18.0 — "Human in the loop" docs overhauled around the two contracts
## 0.17.x — durability rule reaches conclusions; --bare retry documented
## 0.16.x — backfill command; per-batch notifications; project-by-name selection
## 0.15.x — durability + personal-data rules; deferrable dreamer; atomic proposal ids; scoped do-not-repeat list
## 0.14.x — setup offers backlog backfill-review; deriver/dreamer --bare auth fallback
## 0.13.x — reader-and-tome mascot; banner fix
## 0.9.0–0.12.0 — session-start MOTD and banner art iterations
## 0.8.x — guaranteed pending notices; README loop docs; noncommercial license
## 0.7.x — closed skill-improvement loop; README lead reworked
## 0.6.0 — standalone repo; dreamer defaults to sonnet; doctor/setup; logo
