# Change log

## 0.2.0

### Also new

- Gmail is built in. It only reads, and you turn it on with `I`.
- `couplet init` puts the prompts next to your settings as Markdown files.
- `I` turns apps on or off, adds an app of your own, and changes the prompts that Claude gets.
- In the details, `j` and `k` choose a step, and `Enter` ticks it.
- The details show the icons of the apps.

### Fixed

- Tasks that are finished no longer fill the inbox. A status such as "deployed" or "rejected" counts as finished now,
  also when ClickUp calls it open. Your own names for it go into `check.finished`.
- Each check looks at older items again. What was solved in the meantime moves to Done, with the reason. A task that is
  opened again within a week comes back.
- A check is no longer thrown away because Claude called a tool that does not exist.
- When the folder of a session is gone, the app says so.

### New

- `f` shows what Claude is doing: every search in Slack and ClickUp, how long it takes, and what came of it. The top
  line shows that a check runs. `couplet log -f` prints the same in a shell.
- Items show what Claude does in their session, such as "Edits header.css".
- `couplet --resume` opens your sessions, `couplet --resume WEB-142` goes straight to one, and `couplet --continue`
  goes back to the last one.
- An item says when it was last seen open in its app.

### Coming from 0.1.0

Install it the same way, with `cargo install --path .`. Inbox, settings and sessions stay as they are. Close an open
inbox and `couplet watch` first.

## 0.1.0

The first version.

### Inbox

- Reads ClickUp, Slack and Circleback through your Claude connectors, so there are no keys to paste.
- Breaks every item down into what to do and what to avoid, with the next step on top.
- Drafts replies. Nothing is sent before you saw it once more and pressed Enter.
- Keeps what you answered in Waiting, and brings it back when they write or when they don't.

### Sessions

- One Claude Code session for each item, in a tmux pane next to the inbox.
- The session keeps its ID, so the same conversation comes back days later.
- Claude can prepare a session in the background while you do something else.

### Look and keys

- Eleven themes, with a preview while you choose. They are in the settings, behind the comma key.
- Icons of a Nerd Font, or plain signs for every other font.
- Vim keys, and one more key of your own for everything the app does.
