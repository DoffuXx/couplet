# Change log

## 0.3.0

Six test personas each lived a working day with the demo, in three rounds. This is what came of it.

### New

- `:` or `Ctrl+p` finds a command by its words and runs it, such as `:theme`.
- `N` goes to the next Claude session that waits for you.
- `T` tells Claude the next thing without leaving the inbox.
- `.` lists only what is new since you were away, and `O` puts the oldest first.
- The details say what a session left uncommitted, such as "3 files, +40 -2".
- `z` takes a time of your own. Type it right away: `17:30`, `3d`, `fri 14`, `next week`, `15 jan`.
- `V` selects the whole list, and `b` prepares everything that is selected. It asks for a missing folder once.
- `:standup` shows the daily update and copies it, `:sent` lists what you posted, `:privacy` says what leaves this machine.
- `couplet log --sent` prints every reply that was posted, word for word.
- `:forget` or `couplet forget` deletes an item and everything about it. Of a reply that was posted, time and place stay.
- `couplet done`, `couplet prepare` and `couplet tell` do what `d`, `b` and `T` do, for scripts.
- `send = false` in the settings turns off posting replies.
- `couplet standup` says the status of each item, once. `--links` adds links, `--days 0` is only today.
- A reply that seems to hold a password gets a warning, and so does an answer to a suspicious message.

### Changed

- Page keys go through the list while you are in it. `J` and `K` still scroll the details.
- Sections say how many items they have. A search says what is done, later or their turn.
- A session that is ready shows Claude's last words in the list.
- The send dialog shows the last message, and `w` shows what you answer.
- With items selected, keys for a single item say so and do nothing.
- The send dialog says when a reply goes into a thread, and the message after it where the item is now.
- A reply that hands the work to somebody else waits for that person. One about a pull request that is not merged keeps
  the item in the inbox.
- Finishing more than 20 items asks first, and the message names what was finished.
- The list says when it shows only what is new.
- A question of Claude stands above the breakdown, and in a short window the next step comes first.
- Ctrl+C quits when you press it twice.
- `couplet status` no longer counts an item twice.
- Without `$EDITOR`, replies open in nano when it is there.
- The help starts with five keys and what the marks mean.

### Fixed

- `u` stays in the search that you work through.
- When a check, a sent reply or a tab key moves the selection, the next `d`, `z`, `m` or `s` only says which item it is.
- `gd` and other habits from Vim do nothing. `gt` and `gT` go from tab to tab.
- `u` means your last key, also when Claude finished a reply since.
- Words that you were typing are still there after a lost connection.
- After a key that was refused, the words you type no longer act on the inbox.
- `couplet next` reaches sessions that were prepared with `b`, and skips finished items.
- `couplet --continue` and `--resume WEB-142` leave no second inbox in your shell.
- After an item leaves the list, the next key no longer acts on the details of another one.
- On a terminal that does not say whether it is light or dark, the app takes the terminal's own colours.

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
