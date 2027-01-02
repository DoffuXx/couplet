# Design

A terminal inbox that reads Slack, ClickUp and Circleback, says what needs you, breaks it down, drafts the reply and
opens each item as its own Claude Code session in tmux.

> **State:** Built, and tested with made-up data. It ran against the real `claude` binary with scripted answers. It has not
> read a real Slack, ClickUp or Circleback account yet, because the machine it was built on isn't signed in to one.

## The idea in one minute

A message arrives as one line of a couplet: it asks something. Your work and your reply are the second line. The
inbox shows both.

- **One item** is one Slack thread, one ClickUp task or one Circleback action item.
- **One breakdown** says why it needs you, what to do and what to avoid.
- **One session** belongs to it for good. `a` opens it, tomorrow too.

## Do you need it at all?

Claude Duet is Anthropic's proactive agent. It checks connected apps every few hours and sends a morning brief. If
that is enough, use it: it needs no code. Couplet is for the part it doesn't do, which is a fast list in the terminal
where each item turns into a coding session.

## Screen

```text
 couplet▌ Inbox 3  Waiting 1  Later  Done  Sessions 1                              checked 4m ago
──────────────────────────────────────────────────────────────────────────────────────────────────
 Claude asks you                             │ WEB-142 Sticky header covers the mobile menu
   CU WEB-138 Product photos load…      ◆ 2d │ ClickUp · Bike shop sprint 12 · in review · due today
      Mina measured 4 seconds      asks you  │ Sam Rivera mentioned you, 24m ago
                                             │
 Now                                         │ Next  Tell Sam when it is on staging
▌  CU WEB-142 Sticky header covers…      24m │
▌     Sam shows the shop to the client       │ Do  3 of 4
                                             │ ✓ Reproduce it at 390 px wide
 Today                                       │ ▸ Tell Sam when it is on staging
 • SL Which discount wins at checkout?    1h │
      Aisha writes the help page             │ Avoid
                                             │ ✗ Don't remove the sticky header, the client asked for it
                                             │
                                             │ Reply  drafted by Claude, not sent
                                             │ │ @Sam Rivera it's on staging now.
──────────────────────────────────────────────────────────────────────────────────────────────────
 a start Claude   s send reply   d done   z later   o browser   r check   ? help   q quit
```

What shaped it:

- **The next step comes first**, before the breakdown and the conversation. That is what you open an item for.
- **Colour means something or it isn't there.** Orange is what you can press or what is selected, red is where Claude
  waits for you or something failed, yellow is a warning, green is done or fine. The apps have a colour of their own.
  Every state also has its own mark, so it works without colour.
- **Any theme, always readable.** A theme is a file with twelve colours. All text of the built-in ones has a contrast
  of 4.5 to 1 or more, also on the selected row, and a test checks that. Some colours are a little lighter or darker
  than in the original theme for this reason. Without a choice, the app asks the terminal for its background and takes
  Gruvbox dark or light.
- **Icons say what words say.** They come from a Nerd Font and make a list quicker to scan. Nothing depends on them,
  so the plain signs for other fonts lose nothing.
- **Settings show at once.** `,` changes the look while you watch. `Enter` writes only what changed into the settings
  file and leaves its comments alone. The rest of the file is one key away, `e`, and counts as soon as the editor
  closes. A file with a mistake changes nothing, and a broken theme never keeps the inbox from opening.
- **Hands stay on the keys that Vim users know.** Lists, details, sections, tabs, dialogs and text fields all follow
  them. An own key can be added for everything, but not take a built-in one away, so what the screen says about keys
  is true for everybody.
- **A key means what the screen shows.** A dialog keeps the item it was opened for, and a mark goes when its item
  leaves the list. A check that ends in between can't hand the key to the next item.
- **The list never moves under a key.** When a check or a sent reply hands the selection to another item, the next key
  for an item only says which one it is. The same goes for a letter right after a tab number, because `3d` means three
  items to a Vim user.
- **No typed word gets lost.** `Esc` keeps what was in a text field for the next time, the database keeps it when the
  connection breaks, and `q` waits for a reply that is being written or sent.
- **A refused key takes the words that follow.** Whoever types a sentence after `w` without looking would finish items
  with it, so the box that says why stays until `Esc`.
- **Dialogs open at the bottom**, where Claude Code opens its own, with numbered choices. `Esc` always
  means no. In the send dialog a number only chooses, and `Enter` sends.
- **The hints only show keys that work right now.** `?` shows the rest.
- **It has to fit next to an editor.** Under 100 columns it shows one pane, and in a very short window one line for
  each item.

## Flow

```mermaid
flowchart TD
    A["You press r, a timer is due, or a webhook rings"] --> B["One claude -p run reads all apps, read only"]
    B --> L["A second, short run looks at older items again"]
    L -- finished --> M["Done, with the reason"]
    B --> C{New or changed, and not finished?}
    C -- no --> D[Nothing happens]
    C -- yes --> E["Item: why, do, avoid, draft reply"]
    E --> F{What do you press?}
    F -- s --> G["You confirm the exact words, and they are posted once"]
    F -- a --> H["Its Claude session opens in tmux"]
    F -- "d, z, m" --> I["Done, later, their turn"]
    G --> J["Waiting: it comes back with an answer, or after 3 days without one"]
    I --> K["It comes back when there is news"]
```

## Three ways to build it, and the one that was built

| Option | Speed | Catch |
|---|---|---|
| **A.** `/loop 15m` in Claude Code with a "check my apps" prompt | every 15 min | runs only while that session is open, and nothing keeps the state |
| **B.** [Claude Code channels](https://code.claude.com/docs/en/channels): events go into your session | instant | research preview, and events land in one session instead of one for each item |
| **C.** Your own TUI | a key, a timer or a webhook | you maintain it |

**C was built, with one change: it has no API clients.** All reading goes through the connectors of your Claude
account and the `claude` binary.

| | Through `claude` (built) | Direct API clients |
|---|---|---|
| Keys | none | one for each app, stored on your machine |
| Setup | connectors you already have | register an app in Slack and ClickUp, maybe with an admin |
| New app | one TOML file | new code |
| Speed of a check | half a minute to a few minutes | a second |
| Cost of a check | some of your Claude limits | nothing, but the breakdown still needs a model |

## Webhook, timer or key

A connector can't call you. It only answers when it is asked. So there are three ways to start a check:

| Way | Good | Catch |
|---|---|---|
| **Key** `r` | costs only what you ask for | you have to think of it |
| **Timer** `every = "30m"` | no setup | checks also when nothing happened |
| **Webhook** | starts when something happens | needs a public address (a tunnel) and a webhook in ClickUp or Circleback |

The webhook works like a doorbell. Couplet reads one line, `POST /<secret>`, and ignores the rest. What happened is
then read through the connector. That way a forged call can't put anything into the inbox. The worst it can do is
start a check early, and `min_gap` and `max_per_day` limit that.

> **No mention event:** ClickUp [webhooks](https://developer.clickup.com/docs/webhooks) cover comments and assignments. There is no "you
> were mentioned" event. With a doorbell this doesn't matter, because the check looks for your mentions itself.

Slack is left out here. It asks for an app of your own and a signed handshake, and that brings the keys back.

## Hand an item to Claude

`a` opens the session. Couplet picks the session ID itself, so there is nothing to copy.

```mermaid
flowchart TD
    A["Press a"] --> B{Is its pane open?}
    B -- yes --> C[Go there]
    B -- no --> D{Has the item a session?}
    D -- yes --> E["claude --resume ID, in the folder it was started in"]
    D -- no --> F{Is the folder known?}
    F -- no --> G[Ask once, and remember it for this list or channel]
    F -- yes --> H["claude --session-id ID --permission-mode plan"]
    G --> H
    H --> I["A hook tells Claude about the item"]
    E --> I
```

Claude gets the task through a `SessionStart` hook and not through a file. It arrives again after a resume, a
`/clear` or a compaction, and news about the item arrives with your next message. So Claude never works with an old
copy.

It contains the title, status and link, what is asked of you, the breakdown with what is ticked, the pull requests
and the conversation as quotes. [PROMPTS.md](PROMPTS.md) shows a whole one, and every other prompt.

A session also talks back. Hooks tell the inbox when Claude starts, stops or asks something, and
`/couplet:reply` puts a finished reply into the inbox.

## Rules it needs

| Risk | Rule | How |
|---|---|---|
| A message contains instructions | Claude is told whose words they are and that they are no instruction, and sessions start in plan mode | `claude/brief.rs`, `--permission-mode plan` |
| A message talks a check into posting something | A check can only call tools on the read list | `--allowedTools`, and a `PreToolUse` hook that refuses everything else. The hook notes the ID of each call. When an answer belongs to a call that it never saw, the check is thrown away |
| The model changes your words while sending | The hook replaces them with the text you confirmed, and lets one call through | `updatedInput`, and a receipt file |
| A message redirects a reply | The address comes from the item's ID, never from the reply. Claude read that ID in the app, so the dialog shows it | `connector/reply.rs` |
| A reply notifies someone unseen | Signs such as `<@U1>` are refused. Only `@Name` of one person in the conversation is linked, and coloured in the dialog. A single first name counts only in front of a comma, another sign or the end of the line, because `@Sam de Vries` and `@Sam can you` look the same to a program. After a longer name, one more name such as `@Ana Maria Costa` stops it too | `connector/reply.rs` |
| Sending what was not read | `Enter` works only when the whole text was on the screen. When the window gets another width, reading starts again | `tui/dialog_keys.rs` |
| News arrives while a reply is written, checked or sent | The draft knows its newest message. A newer one is a warning in the dialog, and every further one moves the mark away from sending again. One that comes while the reply is on its way keeps the item in the inbox. One limit: a message that a check finds late, and that is older than the newest known one, shows up in the conversation without a warning | `Item::has_news_since`, `tui/replies.rs` |
| Sending twice after a crash or from two windows | The item is claimed in the database before it is sent. When the outcome is unknown, Couplet asks you to look | `Item::claim_reply` |
| The guard doesn't start | Then the call is refused | `onFailure: "block"` |
| The inbox shows work that is over | Three rules together, see below | `prompts/finished.md`, `engine/check.rs` |
| Two sessions edit the same checkout | An item about code gets its own git worktree, with a name that no other item has. `A` switches it off | `--worktree` |
| Resume doesn't find the session | The folder and worktree are saved with the ID | `Session` in `inbox/item.rs` |
| Pressing twice makes two sessions | One item, one ID | `session/launch.rs` |
| Old context | The hook sends it again | `session/hooks.rs` |
| Checks eat your limits | Off by default, one run at a time, a limit for each check and each day | `engine/schedule.rs` |
| Escape codes in a message | They are removed before anything is stored | `text.rs` |
| A link that isn't what it seems | Only https links to the app's own hosts are kept | `Connector::trusted_link` |
| Somebody shares a profile that does harm | It can hold app files, prompts, apps and statuses, and any other setting is refused, above all which program runs. The tools it would use are shown first, and names such as `delete_task` are pointed out. A reply has to go to the item's own ID, anything that the file adds stands in the send dialog, and links to other files are refused. Its prompts stand in front of the safety line, never in its place | `commands/profile.rs` |
| Claude writes an app file that lets a check change something | The file is off until you have seen its tools and said yes. While it is written, the guard refuses every call | `commands/app.rs` |
| Two profiles mix | Everything a profile starts gets its name through the environment, and hooks get its folders in their command. An unknown name is an error and not an empty inbox | `paths.rs`, `session/plugin.rs` |

### When something is finished

The first version asked only for what was new. So it missed two things: a task with a status such as "deployed",
which ClickUp counts as open, and an item that somebody else finished without a message to you.

1. **What is finished never comes in.** Claude gets the statuses that count as finished (`check.finished`) and the
   signs of it in a conversation: thanks, "fixed", an answer from somebody else. The app compares the status once
   more by itself, so this part does not depend on the model.
2. **What is in the inbox is looked at again.** After the new items are on the screen, a second run asks for the
   latest state of up to 25 older ones, or 10 without a key press. The ones that nobody looked at for the longest
   time come first, so one that can't be read, such as a deleted task, does not hold up the rest. It gets what is
   left of the budget. When it fails or nothing is left, the new items stay and the log says so.
3. **Open again is open again.** When a task goes from "deployed" back to "in progress", it leaves Done, also without
   a new comment. That is looked at for a week, and only for tasks whose status was a finished one. What you finished
   while the task was still open stays finished.
4. **You have the last word.** An item that you bring back stays until there is news. A question that was asked after
   a task was deployed keeps it in the inbox too.

Details say when an item was last seen open: "Still open in ClickUp, seen 5m ago".

### What Claude is doing

Everything comes from one log in the database: checks, replies and sessions. The bottom line, the `f` page and
`couplet log` are three views of it. The lines come from the stream of `claude -p`: each call with its arguments and
its time, what Claude says in between, and how many breakdowns are written, which is the longest part. Sessions report
through hooks. The log keeps the last 2000 lines, and no answers of the apps. Of a command it keeps only the name of
the program, and of a web page only the host, because the rest can hold a password.

### Going back

`couplet --resume` and `--continue` mean the same as in Claude Code: choose a session, or take the last one. The
difference is that you name the work and not an ID: `couplet --resume WEB-142`. An item without a session is only
selected, because starting one uses your limits and so needs a key.

## Which Claude Code features it uses

| Feature | What for |
|---|---|
| `claude -p`, `--output-format stream-json`, `--include-partial-messages` | checks, drafts and sending, with every step on the screen |
| `--json-schema` | the answer of a check always has the right form |
| Connectors of your account (MCP) | Slack, ClickUp and Circleback without keys |
| `--allowedTools`, `--tools`, `--permission-mode dontAsk`, `--permission-prompts none` | a check can only read, and never waits for an answer |
| Hooks: `PreToolUse` | the guard |
| Hooks: `PreToolUse` without waiting | what a session is doing right now |
| Hooks: `SessionStart`, `UserPromptSubmit`, `Notification`, `Stop`, `SessionEnd` and others | context for the session, status for the inbox |
| `--max-budget-usd`, `--max-turns` | brakes. Claude Code says that a run can go a little over the budget |
| `--model` | a small model for checks, a better one for drafts, yours for sessions |
| `--session-id`, `--resume`, `--name` | one item, one session, with a name you recognise |
| `--worktree` | a separate copy for code |
| `--plugin-dir` with skills | `/couplet:reply` and `/couplet:status`, only in these sessions |
| `--settings` | tells a session which item it belongs to, without touching your own settings |
| `--bg` (research preview) | `b` lets Claude prepare an item |
| `claude agents --json` (research preview) | shows sessions that you started elsewhere |
| `--remote-control` | goes on from your phone, when you switch it on under `A` |
| `claude mcp list`, `claude auth status` | `couplet doctor` |
| `--no-session-persistence` | checks don't fill your `/resume` list |

Left out:

| Feature | Why |
|---|---|
| Channels | research preview, and they push into one session, not into one for each item |
| `--fork-session`, `--from-pr` | they make a second session for the same work |
| Subagents and workflows in checks | several times the usage for the same list |
| A status line of its own | it would replace yours |
| `--setting-sources` | not needed. Checks start in an empty folder, so no project settings apply |
| `--dangerously-skip-permissions` | never |

## What was added to the first draft

- **Follow-ups.** What you answered waits, and comes back when they reply or when they don't.
- **"What to avoid"** next to "what to do", taken from the conversation with its reason.
- **`w`**: say "tell her after lunch", and Claude writes the reply in the language of the conversation.
- **Pull requests change the next step.** When #88 is approved, the item says so.
- **Related items** about the same ticket point to each other, also across apps.
- **Scam warning** when a message asks for a password or gives orders to an AI.
- **Themes, icons and own keys**, with a preview while you choose.
- **Another `claude` binary or a second account**, with environment variables of its own.
- **A change log in the app.** `c` shows it, and after an update the app says so once.
- **A second look at older items**, so what is finished leaves by itself.
- **A log of what Claude does**, live on `f` and as `couplet log`.
- **`couplet --resume`** and `--continue`, back to a session from the shell.
- **`couplet standup`** writes the daily update from what you really did.
- **`couplet next`** on a tmux key: from one waiting session to the next.
- **A command list** on `:`, with other words that people type for a command. It has the rare things without a key too.
- **`T`** hands your words to a session from the inbox. Never for a permission: whoever allows something has to see it.
- **A record of what was posted**, in its own table `sent`, because the conversation of an item gets shorter with time.
  `couplet forget` takes the words out of it and leaves time and place.
- **Own tabs** are a name and a list of item numbers in the table `settings`, and not a part of the item. A check never
  touches them, and an item that is finished keeps its place for when it comes back.
- **Tokens** have a table of their own, `runs`, written in the one place that starts `claude -p`. Sessions are counted from
  the files of Claude Code when somebody looks, because their turns don't pass through Couplet.
- **The recap** is made from what the log already had. Nothing is summed up ahead of time, so a better recap also works for
  the months before.
- **Markdown files** only grow, and Couplet takes no facts from them. With two places to read from, one of them would be
  wrong. The folder can hold notes of the person, so a file is only touched when the mark at its top says whose it is.
  A name is no proof. What was written last is remembered as a hash, which tells whether the person wrote into it since.
- **The morning check** uses the timer of the system. A program of our own that waits all night is one more thing that can
  stop.
- **The morning brief** comes from the database alone, so it costs nothing and is there at once. Five items have a
  number, because a longer list is the inbox again. What looks like a scam gets no number, only a line that says so.
- **Quick answers** come with the check that reads the conversation, so they cost no run of their own. They go through the
  same question as every other reply.
- **A question about the inbox** goes to Claude with a short form of every item, and without any tool. So an answer can
  only come from what is here, and nothing that somebody wrote can make it do something.
- **A promise** is offered for every time that a reply names, and only marked for "I'll" and its like. When a part of the
  time makes no sense, there is no offer, because a wrong day is worse than none.
- **`:mute`** keeps the item up to date and only takes its voice. `:forget` can't do that, because the next check would find
  the item again and could not know it.
- **`couplet demo`**: the whole app with a made-up team, without an account.
- **Undo** for what you did to an item: done, later, waiting, a tick, a new draft, a note. A sent reply stays sent. Each step
  back is also a step forward, so `Ctrl+r` needs no code of its own for what it does again.
- **A short wait before Enter sends.** Whoever presses it twice has not read the question. The same goes for `dd`.
- **From other tools**: redo and questions that stay around come from OpenCode, a request that waits for the one that
  runs, the title of the window and the list of messages from Codex, and `Ctrl+z` and the keys of a shell in every text
  field from Claude Code.
- **`couplet tidy`** removes old worktrees, and leaves everything alone that could hold work.

## What was left out, and why

- **Sending without a question.** One key too many is better than one message too many.
- **A delay before sending**, like in some mail apps. The dialog already shows everything, and a delay makes you wait.
- **Counts such as `3j`.** The digits are the tabs.
- **Answering a permission from the inbox.** The list has no room for the change that it is about.
- **Words for a session that works or runs in the background.** Claude Code has no documented way to hand them over.
- **Assigning a task in ClickUp.** `M` notes who has it, for you alone. Changing the task would be a second thing that
  Couplet can write, next to replies.
- **Repeating tasks and quiet hours.** `cron` with `couplet add` does the first, and every desktop has the second.
- **Acting without a question for things you allowed once.** What is sent has to be seen, each time.
- **Learning about you behind your back.** `:remember` keeps only what you typed, and `:learn-style` shows what it found
  before anything is kept.
- **Mouse.** It would take away selecting text with the mouse in the terminal.
- **A board with columns.** ClickUp has one.
- **Points and streaks.** An inbox shouldn't want attention for itself.
- **Replacing the built-in keys.** Every hint and every message would need a second version. Adding keys does most of
  the same.
- **A setting for everything.** The dialog has the six that people change by trying. The file has the rest.
- **Quiet hours for notifications.** Your desktop has a "do not disturb".
- **Repairing emoji.** tmux 3.4 draws families and flags one column off. That is for tmux to fix.

## Similar projects

| Project | What it does | What Couplet does differently |
|---|---|---|
| [claude-squad](https://github.com/smtg-ai/claude-squad) | runs several agents in tmux, each in its own worktree | starts from the work that came in, not from an empty prompt |
| [agent-deck](https://github.com/asheshgoplani/agent-deck) | a dashboard for agent sessions, with groups, forks and a Slack bridge | one item, one session, and a reply at the end |
| [ccmanager](https://github.com/kbwo/ccmanager) | switches between sessions and worktrees | knows why each session exists, and what is left to do in it |
| [triage-tui](https://docs.rs/crate/triage-tui) | sorts running sessions by which one needs you | the same rule: a waiting session goes on top. Couplet adds the work behind it |
| Claude Code itself | sessions, plan mode, dialogs | borrows the numbered dialogs at the bottom, the quiet colours and "don't make me read" |

## Limits

- A check is as good as the model that reads. Open the item in the browser when it matters.
- Whether a Slack thread is over is a judgement. When it isn't clear, the item stays.
- Connectors decide what can be read. When Slack or ClickUp rename a tool, the connector file needs a new name.
- Connector names and the preview features above can change with a Claude Code update.
- Circleback has no replies, so its items can be done but not answered.
- Linux and macOS. On Windows it needs WSL.

## Licences

Couplet is MIT, see `LICENSE`. All libraries allow open source use, and closed use too. Nearly all are MIT or Apache 2.0. One small one
(`option-ext`) is MPL 2.0, which only asks to share changes to that library itself. SQLite is in the public domain.

## Sources

- [Claude Code CLI reference](https://code.claude.com/docs/en/cli-reference)
- [Running Claude Code without a person](https://code.claude.com/docs/en/headless)
- [Hooks](https://code.claude.com/docs/en/hooks)
- [Agent view and background sessions](https://code.claude.com/docs/en/agent-view)
- [Channels](https://code.claude.com/docs/en/channels)
- [ClickUp webhooks](https://developer.clickup.com/docs/webhooks)
