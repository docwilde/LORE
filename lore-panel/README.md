# lore-panel

A side panel for [LORE](../README.md) in Claude Code.

```text
/plugin install lore-panel@lore
/lore-panel            # or: /lore-panel pending, memory, tools
```

It needs a Claude Code build that loads plugin hooks modules, and `lore-rs` on
`PATH` (`./task install`). Set `LORE_RS`, or the plugin's `carrier` option, to
use another binary. In a fullscreen
terminal of 110 columns or more the pane docks beside the chat; otherwise it
sits above the prompt.

## What it shows

| Tab | Contents |
| --- | --- |
| Beliefs | Active beliefs of every project, newest first, with a text filter. A row opens the whole claim and its evidence, newest first. |
| Pending | Global and current-project proposals. A row opens every field of the proposal, with its JSON type, and its digest. |
| Memory | Curated facts for the user, this project and this machine, with the cap in use. |
| Tool evidence | This project's recorded tool calls and their outcomes, newest first. A belief also lists the calls linked to it. |

## Keys

Press `ctrl+x tab` or click the pane to give it the keyboard.

| Key | Action |
| --- | --- |
| `1` `2` `3` `4` | Beliefs, pending, memory, tool evidence |
| `d` | Approve or reject the proposal, accept or reject the belief |
| `Tab`, `Enter` | Walk the rows, open one |
| `b` | Back to the list |
| `[` `]` | Previous and next page |
| `/` | Filter beliefs |
| `r` | Read the current view again |
| `u` `p` `m` | Memory scope: user, project, machine |
| `Esc` | Give the keyboard back to the chat |

## Deciding

`d` hands the terminal to `lore-rs`, which shows the proposal or the belief
again and asks `a`, `r` or `c`. You type the answer and press Enter. The panel
never answers: it names what to ask about, then reads what became of it. A
failure stays on screen until you press Enter.

`lore-rs` accepts this from a Claude Code plugin only on a real terminal and only
at its own prompt. A marked agent shell stays refused. Like the rest of LORE's
write gate this is advisory: a process that clears its markers and opens a
terminal of its own passes. A belief is decided from the project it belongs to,
and a claim that changed meanwhile is refused.

The `lore-rs` prompt prints the whole proposal and, for memory, the current
entries above it. Where your terminal cannot scroll back (mosh), read a long
proposal in the pane before pressing `d`. Most tool evidence rows show the tool
and its outcome only.

Where the terminal cannot be handed over (a remote client, a headless session,
Windows) or `lore-rs` is older than this panel, the panel shows the command and
can copy it (`c`, or `a` and `x` for a belief).

Stored text is drawn inside a frame, and characters that would hide or reorder
it are spelled out as `\u{…}`. In a proposal's action, kind, scope and key names
every character outside ASCII is spelled out, so a look-alike letter cannot pass.
Everything outside a frame is the panel's own.

Panel contents are drawn on screen only. They are not added to the
conversation, so the model does not read them. This holds for what the panel
draws; another installed plugin can see the processes it starts and the text it
copies.

## Development

```sh
claude plugin validate lore-panel
claude plugin test lore-panel
claude --plugin-dir lore-panel
```

To try it against a throwaway store, start Claude Code with `LORE_ROOT` set to
an empty directory and `LORE_DISABLE_SYNC=1`.
