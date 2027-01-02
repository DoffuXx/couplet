# Every day

![The inbox](images/inbox.png)

## Keys

| Key | What it does |
|---|---|
| `r` | Check your apps now |
| `a` | Open the Claude session of an item, or go back to it |
| `A` | The same, but choose first: folder, mode, a separate git worktree. Once a session exists, it stays in its folder |
| `b` | Let Claude prepare the item in the background |
| `s` | Look at the reply once more: the exact words, where they go, whom they mention. A number chooses, and only `Enter` there sends |
| `w` | Say roughly what you mean, and Claude writes the reply. `Tab` takes your own words as they are. `↓` picks one of the short answers that a check prepared, and `Enter` shows it before it is sent. When a reply names a time, such as "by noon", the dialog can remind you half an hour before |
| `e` | Edit the reply in `$EDITOR` |
| `B` | The morning brief: what needs you today, what comes back, and who has something of yours. It opens by itself the first time you are back on a day, and a number goes to the item |
| `d` `z` `m` | Done, later, their turn. The same key on a finished, later or waiting item brings it back. After `z`, type a time of your own, such as `17:30`, `3d`, `fri 14` or `15 jan` |
| `Q` | Ask Claude about your inbox: "what did I promise Aisha?" The answer names the items, and `1` `Enter` goes to the first. The next question can ask on. `Ctrl+p` `Ctrl+n` go through the earlier ones, and `Ctrl+y` copies the answer |
| `M` | Somebody else has it now. Name them, and when you want to ask again: `jonas fri`. Nobody is told. `w` then writes the reply for them, into the same conversation |
| `+` `-` | More or less urgent. Checks keep that until there is news |
| `n` | Add something yourself. With `@fri 14:00` or `@5pm` at the end, it goes away and comes back then |
| `Space` | Select items, so that `d`, `z`, `m`, `M` or `b` takes all of them. `V` selects the whole list, which is good after a search |
| `N` | Go to the next Claude session that waits for you, also to one that was prepared with `b` |
| `T` | Write to Claude about the item: the first thing it should do, or the next one. It knows the item already. A permission it asks for is only given in its session, where you see it |
| `S` | Use one of your Claude skills on the item. Type a part of its name and press `Enter`. `Tab` lets you add words first |
| `P` | See what Claude gets about the item, word for word. [What Claude gets](PROMPTS.md) explains it with diagrams |
| `F` | Put a task into a tab of your own, or make a new tab. [More about them](#tabs-of-your-own) |
| `<` `>` | Move a task up or down, in a tab of your own |
| `#` | Sort the inbox by what the items are about, or by how soon they matter. Couplet remembers it |
| `.` `O` | Only what is new since you were away. Oldest first, or newest first again |
| `x` | Tick the next step |
| `Enter` | Open the details. There `j` `k` choose a step, and `Enter`, `Space` or `x` ticks it or takes the tick back |
| `I` | Apps and prompts: turn apps on or off, add one, change what Claude is told |
| `E` | Every prompt in full, and `Enter` changes one. `Ctrl+o` in the fields for `Q`, `w` and `:remember` changes the prompt behind them |
| `U` | How many tokens Claude used, by day and by what for |
| `u` `Ctrl+r` | Undo, and do it again |
| `f` | Follow what Claude is doing: every search, how long it took, and what came of it |
| `/` | A new search through everything, also what is done |
| `,` | Settings: theme, icons, where sessions open |
| `c` | What changed in Couplet |
| `:` | Find a command by its words, such as `:theme`, and run it. `Ctrl+p` does the same. Some have no key: `:topic`, `:remember`, `:learn-style`, `:mute`, `:standup`, `:recap`, `:sent`, `:messages` (what was said at the bottom), `:privacy` and `:forget` |
| `?` | All keys, and what the marks mean |

**Vim keys** work everywhere: `j` `k` `gg` `G` in lists, `h` `l` between the list and the details, `Ctrl+d` `Ctrl+u`
`Ctrl+f` `Ctrl+b` for pages of the list or the details, `{` `}` from section to section, `H` `L` or `gT` `gt` from tab to tab, and `J` `K` to scroll the
details while you stay in the list. In the search and other text fields, `Ctrl+n` and `Ctrl+p` move through the list.
Replies open in your own editor, so there you have all of Vim. `Ctrl+z` goes to your shell, and `fg` comes back.

The title of the window says how many items need you, so you see it from another window. Over SSH, the bell rings where a
notification would not reach you.

Before a reply leaves, you see where it goes and whom it mentions:

![The question before a reply is sent](images/send.png)

While Claude works, `f` opens the log and keeps up with it. `r` stops the check.

![What Claude is doing](images/activity.png)

## Tabs of your own

The inbox sorts itself. For a release, a client or "after lunch", make a tab and keep your own order in it.

![A tab of your own, with two tasks in it](images/tabs.png)

- `F` asks where the task goes: into the inbox, into a tab, or into a new one. With several selected, all of them go.
  Typing starts the name of a new one.
- In the same place, `→` on a tab changes it: rename it, move it, or remove it, which puts its tasks back into the
  inbox. `u` takes back any of this.
- A tab can fill itself: `→`, then words such as `WEB-, #bike-shop`. Every open task with one of them goes into it, and
  new ones follow. What you put elsewhere stays there.
- `6` to `9` go to your tabs. There is room for four.
- In your tab, `<` and `>` move a task up and down. Nothing else changes that order, so an urgent task doesn't jump to the
  top there. The number next to the tab is red when something in it can't wait.
- At the end of the month, `couplet recap --tab "Bike shop"` tells what you did for that client.
- A tab keeps clients apart in one inbox. When they have other apps, other accounts or other prompts, take a
  [profile](PROFILES.md) for each instead.
- A task that is done, put away or waits for somebody leaves the tab, and comes back to the same place.

## What happens by itself

- While a check looks at a task again, the task has a colour of its own and says "checking". The details say when that was
  last done.

- Items about the same thing stand together under one heading, also when one is a Slack thread and the other a task. A
  check names the topic, it stays the same from then on, and `:topic` changes it.
- Every person and every topic gets a colour the first time it shows up. It is saved with your inbox, so it stays.
  `[colors]` in the settings chooses another one.
- What is finished stays out of the inbox, and leaves it. Each check also looks again at older items: is the task
  deployed, did somebody say thanks? The item moves to **Done** with the reason. When that was wrong, `d` on it
  brings it back, and it stays until there is news.
- What you answered waits under **Waiting**, sorted by who has it, the longest wait first. It comes back when they
  reply, or after three days without one.
- Something you finished comes back when there is news about it. `:mute` is for what should never come back.
- A session tells the inbox what Claude is doing, such as "Edits header.css", and when it is ready or asks you
  something. Items where Claude asks you are on top.
- When a pull request is approved, fails or is merged, the next step changes with it.
- News about an item reaches its session with your next message, so Claude does not work with old information.
- In a session, `/couplet:reply` puts the reply into your inbox, and `/couplet:status` says what is left.

## Outside the inbox

| Command | What it does |
|---|---|
| `couplet --resume` | Opens the inbox at your sessions, with the last one selected |
| `couplet --resume WEB-142` | Goes straight back to the session of that item. Words of its title work too |
| `couplet --continue` | Goes straight back to the session you used last |
| `couplet log` | What Claude did for the inbox. With `-f` it goes on while a check runs |
| `couplet add Call the printer` | Adds a note. `couplet add "Call the printer @fri 14:00"` reminds you then |
| `couplet log --sent` | Every reply that was posted: when, where and the exact words |
| `couplet ask what did I promise Aisha` | The same as `Q`, with the answer in the shell |
| `couplet brief` | The morning brief, the same as `B`. Good for the end of a `.bashrc` |
| `couplet morning` | One check, and then the brief in the shell and as a notification |
| `couplet schedule 08:30` | Does that every day at this time, or `couplet schedule 08:30 weekdays`. Without a time it says what is set and what the last one found, and `off` ends it |
| `couplet recap` | This month on one page of Markdown. `couplet recap last` is the month before, and `couplet recap 2026-12` any other one |
| `couplet usage` | The tokens of the last 14 days. `--days 30` goes back further |
| `couplet standup` | One bullet for each item with its status: what is done, next and waiting. `--days 0` is only today, `--links` makes each title a link |
| `couplet next` | Goes to the next session that waits for you, also to one that was prepared with `b` |
| `couplet status` | Counts for a status line, such as `◆1 ●2 !2 5`: Claude asks, Claude is ready, urgent, and the rest that needs you |
| `couplet forget WEB-142` | Deletes an item with its messages, its log and its Markdown file, after a question. `--all jonas` takes everything that has the word. Of replies that were posted, time and place stay |
| `couplet export FOLDER` | Writes each task as a Markdown file, also what is finished |
| `couplet prompt WEB-142` | What Claude gets about that item, the same as `P` |
| `couplet done WEB-142` | The same as `d`, `couplet prepare WEB-142` as `b`, and `couplet tell WEB-142 "run the tests"` as `T` |
| `couplet list --json` | Everything, for scripts |
| `couplet check` | One check, the same as `r` |
| `couplet changelog` | What changed in each version |
| `couplet tidy` | Lists the worktrees of finished items and asks before it removes them. It keeps those with changes, commits on no branch, ignored files such as `.env`, or an open session |
| `couplet watch` | Automatic checks and notifications while the inbox is closed |

[`contrib/tmux.conf`](https://github.com/DoffuXx/couplet/blob/main/contrib/tmux.conf) has a key that opens the inbox on top of any window, a key for
`couplet next` and the status line. [`contrib/couplet.service`](https://github.com/DoffuXx/couplet/blob/main/contrib/couplet.service) runs `couplet watch` with
systemd.

### Complete with `Tab`

Homebrew sets this up. Otherwise add the line of your shell to its settings file. It completes commands, flags and the
names of your profiles:

```bash
source <(COMPLETE=bash couplet)     # ~/.bashrc
source <(COMPLETE=zsh couplet)      # ~/.zshrc, after compinit
COMPLETE=fish couplet | source      # ~/.config/fish/config.fish
```

## Every morning, without a key press

```bash
couplet schedule 08:30
```

Your system starts `couplet morning` at that time: one check, and a notification with what needs you. It is a timer of
systemd on Linux and of launchd on macOS, so no part of Couplet keeps running in between. A computer that was asleep does
it when it wakes up. `couplet schedule 08:30 weekdays` leaves out the weekend. With a [profile](PROFILES.md),
`couplet -p NAME schedule 08:30` is a timer of its own.

```console
$ couplet schedule
Every day at 08:30, it checks by the timer of this computer
Last time, today 08:30: 2 items need you. Finished elsewhere: WEB-131
```

`i` in the inbox says the same, and `couplet schedule off` ends it. After a check that failed, the brief starts with the
reason, so an old list never looks like a quiet morning.

Where neither of them runs, the command says which line to put into cron. When `claude` or `couplet` moves to another
folder, run it once more, because the timer remembers where they are.

## Checks during the day

They are off until you turn them on, because every check uses your Claude limits. In the settings file, remove the
`#` in front of these lines, then start Couplet again:

```toml
[check]
every = "30m"
during = "08:00-19:00"
max_per_day = 20
```

A **webhook** can make this quicker. ClickUp or Circleback calls an address when something happens, and Couplet
starts a check. The call works like a doorbell: nothing in it is read, so nobody can put words into your inbox with
it.

```toml
[webhook]
listen = "127.0.0.1:8787"
secret = "…"          # openssl rand -hex 24
min_gap = "10m"       # not more often than this
```

The app calls `POST https://<your tunnel>/<secret>`. Couplet only listens on your own machine, so a call from the
internet needs a tunnel such as `cloudflared` or `tailscale funnel`. Enter that address where the app keeps its
webhooks: in Circleback under **Automations**, in ClickUp under **Automations** with the action "Call webhook". That
is more work than a timer, so start with the timer.
