# lore-panel

A side panel for [LORE](../README.md) in Claude Code.

```text
/plugin install lore-panel@lore
/lore-panel            # or: /lore-panel pending, /lore-panel memory
```

It needs a Claude Code build that loads plugin hooks modules, and `lore-rs` on
`PATH` (`./task install`). Set `LORE_RS` to use another binary. In a fullscreen
terminal of 110 columns or more the pane docks beside the chat; otherwise it
sits above the prompt.

## What it shows

| Tab | Contents |
| --- | --- |
| Beliefs | Active beliefs of every project, newest first, with a text filter. A row opens the whole claim and its evidence, newest first. |
| Pending | Global and current-project proposals. A row opens every field of the proposal, with its JSON type, and its digest. |
| Memory | Curated facts for the user, this project and this machine, with the cap in use. |

## Keys

Press `ctrl+x tab` or click the pane to give it the keyboard.

| Key | Action |
| --- | --- |
| `1` `2` `3` | Beliefs, pending, memory |
| `Tab`, `Enter` | Walk the rows, open one |
| `b` | Back to the list |
| `[` `]` | Previous and next page |
| `/` | Filter beliefs |
| `r` | Read the current view again |
| `c` | Copy the command that decides the proposal |
| `a` `x` | Copy the command that accepts or rejects the belief |
| `u` `p` `m` | Memory scope: user, project, machine |
| `Esc` | Give the keyboard back to the chat |

## It only reads

LORE takes an approval or a rejection from a person at a terminal. The panel
runs inside Claude Code, which marks the processes it starts as its own, and
`lore-rs` refuses a review from them. The panel does not remove that mark. It
shows the command and can copy it, you run it in another terminal, and `r` shows
the result. Over SSH or mosh the copy may not reach your clipboard: select the
text instead.

Accepting or rejecting a belief from the command line names it by number only.
DOXA's review also checks that the claim is still the one you read.

A copied command names the folder, the store (`LORE_ROOT`) and the binary the
panel read from, and `LORE_SKILLS_DIR` when the session sets it, so it acts on
the same proposal or belief wherever you paste it.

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
