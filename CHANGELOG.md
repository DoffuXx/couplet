# Change log

## 0.6.0

Six people tested Couplet, one after the other, and each of them changed it.

### New

- A tab can fill itself: `F`, `→`, and words such as `WEB-, #bike-shop`. `couplet recap --tab "Bike shop"` is the month of
  that tab alone.
- `Tab` in the field for `w` takes your own words as they are, without Claude and without an editor.
- `Ctrl+r` does again what `u` undid.
- The month has a part for what you handed to others with `M`. `o` there, or `couplet recap --for-others`, makes a page for
  a manager or a client: without your own notes, and without what is about Claude.
- `couplet schedule 08:30 weekdays` leaves out the weekend, and `couplet schedule` says what the last morning found.
- `:` understands everyday words, such as `:go back`, `:mistake` or `:answer`.
- `R` during a check waits for its turn. `:messages` shows what was said at the bottom.
- In `Q`, `Ctrl+p` and `Ctrl+n` go through earlier questions, and `Ctrl+y` copies the answer.
- `?` marks each key that uses Claude with `✦`, and says what a check, a reply and a question usually take.
- In `E`, `b` goes back to a built-in prompt, and shows it below yours. Your own one stays next to it as `NAME.md.old`.
- `:forget` takes selected tasks, so a search and `V` clear a whole topic. `couplet forget --all jonas` does it in the shell.
- `couplet export FOLDER` writes every task as Markdown, for the day you leave.
- The title of the window says how many items need you. Over SSH, the bell rings where a notification would not arrive.
- `Ctrl+z` goes to the shell, and `Ctrl+l` draws the screen again. Text fields know `Ctrl+k`, `Ctrl+←` and `Ctrl+→`.
- `M` and `z` understand `next friday`.

### Changed

- Markdown files have a mark at the top, so you can rename them and move them into other folders. They also say when a
  tick was taken back, and the inbox says when one could not be written.
- Before a file is deleted, the question names it, says when you wrote into it, and can keep it.
- A check that failed shows at every window size, and the brief starts with the reason.
- In the dialog of `F`, every letter starts the name of a new tab. What changes a tab is behind `→`.
- The question before a reply is sent waits a moment, so that a double press of `Enter` sends nothing. `dd` finishes one
  task and not two.
- The brief, `couplet status` and the inbox agree on their numbers. The brief names what looks like a scam.
- The charts of `U` have a shade for each part, and a number on your tab has a `!` when something is urgent. Nothing needs
  colours any more.
- `r` right after the end of a check doesn't start another one.
- The standup no longer lists as done what somebody else finished.

### Fixed

- **With Markdown files on, a note of your own whose name starts with a number, such as `0001-interview.md`, could be
  taken for a file of Couplet: it got new lines, and `couplet forget` could delete it.** Now only files that Couplet made
  are touched. This was wrong in 0.5.0, where the files are off at first.
- Opening a finished task again and then undoing that keeps the day on which it was finished.
- After a reply was sent, `u` no longer says that it changed.
- `7` without a seventh tab says so, and no longer asks where a task belongs.

## 0.5.0

Your own order, and a way to look back.

### New

- Tabs of your own: `F` puts a task into one, makes a new one, renames, moves or removes it. `6` to `9` go there. In your
  own tabs the order is yours, and `<` and `>` move a task up and down.
- A task that Claude looks at right now has a colour and a sign of its own, and says "checking".
- Exact dates: when something was written, when Couplet found it, and when it was last checked.
- `E` shows every prompt in full and lets you change it. In the fields for `Q`, `w` and `:remember`, `Ctrl+o` changes the
  prompt behind them, and your words stay.
- `U` and `couplet usage` show how many tokens Claude used: by day, by what for, and in which sessions. Counting starts
  with this version, and sessions are counted back to their start.
- `:recap` and `couplet recap 2026-12` put a month on one page: what you finished, what goes on, and who needed you.
- `couplet morning` checks your apps once and shows your brief. `couplet schedule 08:30` does that every day with the timer
  of your system, so nothing of Couplet has to keep running.
- A Markdown file for each task, which grows with a date and a time for everything that happens. It is off at first:
  `,` turns it on.

### Changed

- The database has one new table, for the tokens. Nothing else in it changes, and older versions can still open it.
- A narrow window shows as many tabs as fit, and no longer only the name of one.

## 0.4.1

### Changed

- `couplet init` has the whole screen: a list that you move through with the arrow keys, `Space` to turn an app on or
  off, and next to it what the app may do. Nothing changes before you finish.
- Whoever leaves the first setup is asked again at the next start.

### Fixed

- `couplet init` and `couplet doctor` wait a minute for Claude Code to list its servers, and no longer ten seconds. When
  there is no answer, they don't call your apps "not connected" any more.
- The bottom line doesn't show the last problem of an app that is off.
- A server that `claude mcp add` made for one folder is not called connected, because checks can't use it. `couplet init`
  and `couplet doctor` say how to add it for all folders.

## 0.4.0

Couplet for other people's work, not only for whoever uses ClickUp, Slack and Circleback.

### New

- Profiles: `couplet profile new support` makes a setup with an inbox of its own, and `couplet -p support` opens it.
- `couplet profile share` writes your apps, prompts and statuses into a folder for others, without anything about you.
  `couplet profile new NAME --from FOLDER` shows what it may do and asks first.
- `couplet app asana` lets Claude write the file for any app that it is connected to. You see the tools before it is on.
- GitHub, Jira and Linear are built in. Linear only reads for now.
- `couplet init` asks which apps to read, shows the tools that each one may use, and lets you change or keep each
  prompt. The first start of `couplet` asks the same. `Enter` keeps what is suggested.
- `brew install`, and ready programs for Linux and macOS on the release page, so nobody needs Rust.
- The shell completes commands, flags and profile names with `Tab`. docs/DAILY.md says how to turn it on.
- Couplet has a licence: MIT. Everybody may use and change it.
- The documentation has a page for each subject, and is a website: https://doffuxx.github.io/couplet/
- Items about the same thing stand together. `#` sorts the whole inbox by topic, and `:topic` changes the topic of an item.
- `T` works before there is a session: your words start it.
- `S` lists your Claude skills and uses one on the item.
- `P` and `couplet prompt` show what Claude gets, word for word. docs/PROMPTS.md explains all prompts.
- The first message of a session is a prompt that you can change: `I`, then `session`.
- People and topics have a colour that stays. `[colors]` in the settings sets your own.
- In an app file, `numbers` names the arguments of a reply that have to be a number, such as an issue on GitHub.

### Changed

- No app is on until you choose it. Without a settings file, `couplet` asks when it starts. A settings file that names its
  apps works as before.
- `couplet init` doesn't copy the built-in prompts into your folder any more, because a copy missed later improvements.
  Copies that you never changed are not used any more.
- An app file has to send a reply to the item's own ID. Whatever else it adds is shown in the send dialog.
- The first message asks Claude to read the task in its app, because the description is not in what it gets.

### Fixed

- An app that is connected under another name is found, such as `circleback` in place of `claude.ai Circleback`. A check
  reads it at once, and `couplet doctor` says the name.
- After a check brought news, `u` for an older key put the old reason back over it.
- The folder field said "No folder like that" about a path that exists.
- Claude was told "Answer Claude in its session" as its next step when it had asked something before.
- `@Name` notifies people in apps whose IDs have dashes or dots, such as Jira and Linear.
- A server that takes long to connect is no longer reported as missing after it was read.

## 0.3.0

Six test personas each lived a working day with the demo, in several rounds. This is what came of it.

### New

- `B` shows the morning brief: what needs you today, which sessions are ready, what comes back, and who has something of
  yours. It opens by itself the first time you are back on a day. `brief = false` turns that off, and `couplet brief`
  prints it.
- `M` says who has an item now, and when you want to ask again: `jonas fri 14:00`. Nobody is told.
- Waiting is sorted by who has the items, the longest wait first.
- `w` offers short answers that are ready to send, when somebody asked something that can go more than one way.
- `+` and `-` make an item more or less urgent. Checks keep that until there is news.
- `n` reminds you: `Call the printer @fri 14:00` goes away and comes back then.
- `:remember` tells Claude something about you, for every check and every reply. `u` takes it back.
- `Q` asks Claude about your inbox, such as "what did I promise Aisha?", and leads to the items. `couplet ask` does the
  same in the shell.
- When a reply names a time, such as "by noon", the send dialog can remind you half an hour before.
- `:learn-style` looks at how you write, so that replies sound like you. It asks first, and you read it before it is kept.
- `:mute` puts an item away for good, whatever is written there.
- `couplet add "Call the printer @fri 14:00"` reminds you too, and times such as `5pm` and `noon` are understood.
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

- When there is something to do before the answer, a sent reply keeps the item in your inbox and ticks no step.
- `couplet standup` says who has what you wait for, and `couplet list`, `status` and `brief` know what is due by now.
- `w` refuses words that look like a password, before Claude gets them.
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

- When a check moves the selection before `w`, `M` or `T`, a box takes the words that you type next.
- An item with news that is not on the screen yet stays, whatever key you press.
- A text field that you emptied stays empty.
- `u` brings items back also when a check changed something else about them.
- `u` after `:forget` says that it can't be undone, and no longer undoes something older.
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
