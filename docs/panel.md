# Side panel in Claude Code

The LORE plugin for Claude Code brings a side panel. It shows your beliefs,
pending proposals, curated memory and tool evidence beside the chat, and lets
you decide on a proposal or a belief without leaving the session.

```text
/lore-panel            # or: /lore-panel pending, memory, tools
```

![The panel beside the chat, open on the list of beliefs](../assets/panel/beliefs.png)

In a fullscreen terminal of 110 columns or more the pane docks beside the chat;
otherwise it sits above the prompt.

There is nothing extra to install. The panel runs the `lore-rs` that LORE's
hooks run: the one `LORE_RS` names, then the one on `PATH`, then the one
`/lore:setup` built. It needs a Claude Code build that loads plugin hooks
modules; it was tried with 2.1.300 and 2.1.358. An older Claude Code, 2.1.228
for example, has no panel, and LORE's memory works there as before.

Up to LORE 0.63.1 the panel was a plugin of its own, `lore-panel`. Claude Code
removes that one after the marketplace has been updated.

The pictures show a made-up project.

## What it shows

| Tab | Contents |
| --- | --- |
| Beliefs | Active beliefs of every project, newest first, with a text filter. A row opens the whole claim and its evidence, newest first. |
| Pending | Global and current-project proposals. A row opens every field of the proposal, with its JSON type, and its digest. |
| Memory | Curated facts for the user, this project and this machine, with the cap in use. |
| Tool evidence | This project's recorded tool calls and their outcomes, newest first. A belief also lists the calls linked to it. |

A belief, with what it rests on:

![One belief with its two evidence records](../assets/panel/belief.png)

Curated memory of the project, with the share of the cap in use:

![The memory tab with three facts of the project](../assets/panel/memory.png)

Recorded tool calls and how they ended:

![The tool evidence tab with successful and failed commands](../assets/panel/tools.png)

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

A proposal opens with every field as it is stored:

![A pending proposal, opened for review](../assets/panel/review.png)

`d` hands the terminal to `lore-rs`, which shows the proposal or the belief
again and asks `a`, `r` or `c`. You type the answer and press Enter. The panel
never answers: it names what to ask about, then reads what became of it. A
failure stays on screen until you press Enter.

![lore-rs shows the proposal again and asks for a, r or c](../assets/panel/decide.png)

`lore-rs` accepts this from a Claude Code plugin only on a real terminal and only
at its own prompt. A marked agent shell stays refused. Like the rest of LORE's
write gate this is advisory: a process that clears its markers and opens a
terminal of its own passes. A belief is decided from the project it belongs to,
and a claim that changed meanwhile is refused.

The `lore-rs` prompt prints the whole proposal and, for memory, the current
entries above it. Where your terminal cannot scroll back (mosh), read a long
proposal in the pane before pressing `d`. A tool call shows its command once its
session is indexed; before that, only the tool and its outcome.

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
claude plugin validate .
claude plugin test .
claude --plugin-dir .
```

The module is `hooks/panel/register.tsx`, named by `hooks/hooks.json` beside the
command hooks. If it fails to load, the command hooks still run. To try it
against a throwaway store, start Claude Code with `LORE_ROOT` set to an empty
directory and `LORE_DISABLE_SYNC=1`.
