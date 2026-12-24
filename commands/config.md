---
description: View and toggle LORE stages (inject, index, review, beliefs, skills, streaming) and short answers
allowed-tools: Bash, AskUserQuestion
---

Run `lore config` and show the user the stage table it prints (stage | switch | state), plus the models/caps lines above it.

Then offer an AskUserQuestion with multiSelect: "Which stages should be ON?" — one option per stage (inject, index, review, beliefs, skills, streaming), each description noting its CURRENT state from the table (e.g. "currently on — SessionStart memory snapshot") so the user sees what a change means. Pre-selecting is not possible, so the descriptions carry the current state.

Apply the diff between the user's selection and the current states, and only the diff:

- Stage newly OFF (kill-switch stages): `lore config set LORE_DISABLE_<STAGE> 1`
- Stage newly ON (kill-switch stages): `lore config unset LORE_DISABLE_<STAGE>`
- Streaming is the one opt-IN stage, inverted: ON = `config set LORE_STREAM_INDEX 1`, OFF = `config unset LORE_STREAM_INDEX`.
- Short answers are no stage. `short_answers` in the output is `null` (off), `1` or `caveman`. Change it only when the user asks: `config set LORE_SHORT_ANSWERS 1` (short sentences) or `caveman` (fragments), OFF = `config unset LORE_SHORT_ANSWERS`.

Only the user can change the programs LORE starts (`LORE_*_BIN`, `LORE_RS`, `LORE_NATIVE_CACHE`), `LORE_WRITE_GATE`, and who gets their memory: `LORE_SYNC_URL`, `LORE_SYNC_AUTH`, `LORE_SYNC_TOKEN`, `LORE_SYNC_HMAC_KEY`, `LORE_SYNC_PEER` with `_SECRET`, `_AUTH` and `_ALLOW`, and `LORE_TEAM_*`. `config set` and `config unset` of these answer `untrusted_write` here. Do not work around that, for example by editing `settings.json`: show the user the exact command, such as `lore-rs config set LORE_SYNC_URL https://hub.example`, to run in their own terminal. They type keys and tokens there themselves, never in this chat.

Stages already in the requested state get no command. Re-run `lore config` afterwards and show the resulting table as confirmation.

Close with the reminder: hook-read switches apply from the next hook fire of a session that carries them in its environment — a restart of Claude Code refreshes everything at once. `LORE_SKIP=1` remains the master off-switch over all stages.

Native caps, stage controls, review model preferences, context refresh and sync transport settings read saved values from `${CLAUDE_CONFIG_DIR:-$HOME/.claude}/settings.json` on each invocation. Explicit process environment values take precedence, including an empty value used to clear a saved signing key. The default `$HOME/.claude/lore` store also honors an explicitly selected `CLAUDE_CONFIG_DIR`. A nondefault `LORE_ROOT` uses only process overrides unless it matches the settings directory's `lore` child. Saved secret values require an owned regular settings file with private permissions; malformed or unsafe settings are rejected. No configuration is copied into the process environment.

If Bash does not find `lore`, run `"${CLAUDE_PLUGIN_ROOT}/bin/lore"` instead.
