---
description: Diagnose lore — environment checks, effective config, memory/index state. Read-only.
allowed-tools: Bash
---

Run these three via Bash and report one line per check with the exact fix for anything not ok — change nothing:

1. `lore doctor`
2. `lore config`
3. `lore status`

Additionally check, still read-only:

- Is `native_permission_configured` true? Without the rules every memory write costs a permission prompt. If `broad_permission` is true, the rule of an earlier version is still there: it lets an agent run every LORE command without asking, `config set` included. `lore setup` adds the rules for everyday commands and removes that one.
- Does `lore_on_path` carry a `warning`? A bare `lore` is then not the installed plugin: name the `path`, and that the file there has to go or be updated.
- Does `index_refused` in the doctor output count any transcripts? Name each file with its reason. `bad_name` is usually a copy the user can move away; `unsafe_path` a second hard link; `unreadable` a missing permission. What was indexed from such a file before is still searchable.
- Does `synced_without_checkout` list any project? Sync filed that data under a name no checkout has, so no session reads it. If the user has the checkout, `lore project move <slug> <path of the checkout>` moves it there; add `--dry-run` first to see the counts. A row whose `project_key` is `null` is what such a move could not file, usually because the target was full: make room there, then run the same command again.
- Did `lore doctor` print a `warning:` line on stderr? The installed `lore-rs` is older than the plugin: it works, without the fixes made since. The line names the command that updates it. Setup keeps a compatible carrier, so it does not help here.
- Is `last_error` under `background_review` newer than `last_finished`? Then sessions end without a review, and nobody saw it. Give the `error` and the time. `lore review --latest` in that project repeats a review where its message shows; it costs one model call. An older error is history. Its `stage` `dream` means that the review itself was saved.
- Does `misnamed_machine_files` list any file? An earlier version filed machine memory there under the host name as it was typed, and nothing reads it. Rename `file` to `read_as`; if `read_as` exists already, add the lines to it and delete `file`.
- Does the built-in auto-memory directory for this project (`~/.claude/projects/<slug>/memory/`) contain entries that were never ported into lore?
- **Is there an unreviewed session backlog?** `review` only ever fires on SessionEnd and PreCompact, so sessions that ended before lore was installed were never reviewed and never will be. A large session index next to a belief store at `0 total` and near-empty memory is that gap, not a healthy install. Count the transcripts per project and report the total, top-level only — the `subagents/` subdirectories are not sessions:

  ```sh
  find ~/.claude/projects -maxdepth 2 -name '*.jsonl' \
    | sed 's|.*/projects/||; s|/[^/]*$||' | sort | uniq -c | sort -rn
  ```

End with: what works, what is missing, and that `/lore:setup` applies the fixes.

If Bash does not find `lore`, run `"${CLAUDE_PLUGIN_ROOT}/bin/lore"` instead.
