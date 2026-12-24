---
description: Delta view — what changed in lore since you last looked (new beliefs, pending count)
allowed-tools: Bash
---

Run `lore motd` and show the output verbatim. If pending proposals exist, remind the user of /lore:pending. Keep commentary to one line — this is a greeting, not a report.

If Bash does not find `lore`, run `"${CLAUDE_PLUGIN_ROOT}/bin/lore"` instead.
