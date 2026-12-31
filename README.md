<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/banner-dark.svg">
  <img src="assets/banner-light.svg" alt="Couplet" width="320">
</picture>

An inbox in your terminal for work that needs you.

Couplet reads the work apps that your own Claude account is connected to. Slack, ClickUp, Circleback and Gmail are
built in, and Claude [adds any other one](#more-apps). Each thread, task or action item becomes one item: why it needs you, what to do, what to avoid, and a reply you can send. Press `a`,
and the item opens as its own Claude Code session in tmux. It keeps that session for good.

There are no API keys. Everything goes through the `claude` binary you already use.

![Less than a minute with the demo: the brief, a quick answer, topics, skills, what Claude gets, and a check](docs/images/demo.gif)

## Try it

```bash
cargo build --release
./target/release/couplet demo
```

The demo is the real app with a made-up team. It reads nothing, sends nothing and uses none of your Claude limits.
Press `r` in it to see new messages arrive, `s` and `Enter` to send a reply, and `a` to open a session.

## Set it up

You need:

- Rust 1.91 or newer, to build it
- Claude Code 2.1.295 or newer, signed in with your Claude account
- At least one work app connected to Claude, at [claude.ai/customize/connectors](https://claude.ai/customize/connectors)
  or with `claude mcp add`
- tmux, if sessions should open next to the inbox. Without it they open in the same terminal
- A [Nerd Font](https://www.nerdfonts.com) in your terminal for the icons. Without one, choose plain signs with `,`
- Optional: `gh` for the state of pull requests, `notify-send` for notifications

```bash
cargo install --path .
couplet init      # writes the settings file, and turns on the apps that Claude is connected to
couplet doctor    # says what is missing
couplet           # opens the inbox. Press r for the first check
```

The first check looks three days back. `couplet doctor` uses no model, so run it as often as you like.

### The first check with your real apps

A check can't post anything, so this is safe:

1. Run `couplet doctor`. Every app should say "is connected".
2. Open `couplet` and press `r`. The bottom line shows what Claude does, and `f` shows every step.
3. Press `i` when it is done. Every app should say "read just now", or why it could not be read.
4. Compare two or three items with the browser. `o` opens the selected one.

Only `s` and then `Enter` post something. For the first reply, use a task or a chat that only you can see.

## Make it yours

`,` opens the settings. A theme shows while you choose it, `Enter` keeps it and `Esc` goes back.

![Six of the eleven themes](docs/images/themes.png)

- **Themes:** Gruvbox dark and light, Catppuccin Mocha and Latte, Tokyo Night, Rosé Pine, Kanagawa, Everforest,
  Nord, Dracula, and the colours of your terminal. At first it is Gruvbox, dark or light like your terminal. A theme of
  your own is a small file, see [below](#a-theme-of-your-own).
- **Icons:** from a Nerd Font, or plain signs and letters for every other font.
- **Background:** the one of the theme, or the one of your terminal, which can be transparent.

## Every day

![The inbox](docs/images/inbox.png)

| Key | What it does |
|---|---|
| `r` | Check your apps now |
| `a` | Open the Claude session of an item, or go back to it |
| `A` | The same, but choose first: folder, mode, a separate git worktree. Once a session exists, it stays in its folder |
| `b` | Let Claude prepare the item in the background |
| `s` | Look at the reply once more: the exact words, where they go, whom they mention. A number chooses, `Enter` sends |
| `w` | Say roughly what you mean, and Claude writes the reply. `↓` picks one of the short answers that a check prepared, and `Enter` shows it before it is sent. When a reply names a time, such as "by noon", the dialog can remind you half an hour before |
| `e` | Edit the reply in `$EDITOR` |
| `B` | The morning brief: what needs you today, what comes back, and who has something of yours. It opens by itself the first time you are back on a day, and a number goes to the item |
| `d` `z` `m` | Done, later, their turn. The same key on a finished, later or waiting item brings it back. After `z`, type a time of your own, such as `17:30`, `3d`, `fri 14` or `15 jan` |
| `Q` | Ask Claude about your inbox: "what did I promise Aisha?" The answer names the items, and `1` `Enter` goes to the first. It stays until the next question, which can ask on |
| `M` | Somebody else has it now. Name them, and when you want to ask again: `jonas fri`. Nobody is told. `w` then writes the reply for them, into the same conversation |
| `+` `-` | More or less urgent. Checks keep that until there is news |
| `n` | Add something yourself. With `@fri 14:00` or `@5pm` at the end, it goes away and comes back then |
| `Space` | Select items, so that `d`, `z`, `m`, `M` or `b` takes all of them. `V` selects the whole list, which is good after a search |
| `N` | Go to the next Claude session that waits for you, also to one that was prepared with `b` |
| `T` | Write to Claude about the item: the first thing it should do, or the next one. It knows the item already. A permission it asks for is only given in its session, where you see it |
| `S` | Use one of your Claude skills on the item. Type a part of its name and press `Enter`. `Tab` lets you add words first |
| `P` | See what Claude gets about the item, word for word. [docs/PROMPTS.md](docs/PROMPTS.md) explains it with diagrams |
| `#` | Sort the inbox by what the items are about, or by how soon they matter. Couplet remembers it |
| `.` `O` | Only what is new since you were away. Oldest first, or newest first again |
| `x` | Tick the next step |
| `Enter` | Open the details. There `j` `k` choose a step, and `Enter`, `Space` or `x` ticks it or takes the tick back |
| `I` | Apps and prompts: turn apps on or off, add one, change what Claude is told |
| `u` | Undo |
| `f` | Follow what Claude is doing: every search, how long it took, and what came of it |
| `/` | A new search through everything, also what is done |
| `,` | Settings: theme, icons, where sessions open |
| `c` | What changed in Couplet |
| `:` | Find a command by its words, such as `:theme`, and run it. `Ctrl+p` does the same. Some have no key: `:topic`, `:remember`, `:learn-style`, `:mute`, `:standup`, `:sent`, `:privacy` and `:forget` |
| `?` | All keys, and what the marks mean |

**Vim keys** work everywhere: `j` `k` `gg` `G` in lists, `h` `l` between the list and the details, `Ctrl+d` `Ctrl+u`
`Ctrl+f` `Ctrl+b` for pages of the list or the details, `{` `}` from section to section, `H` `L` or `gT` `gt` from tab to tab, and `J` `K` to scroll the
details while you stay in the list. In the search and other text fields, `Ctrl+n` and `Ctrl+p` move through the list.
Replies open in your own editor, so there you have all of Vim.

Before a reply leaves, you see where it goes and whom it mentions:

![The question before a reply is sent](docs/images/send.png)

While Claude works, `f` opens the log and keeps up with it. `r` stops the check.

![What Claude is doing](docs/images/activity.png)

Things that happen by themselves:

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

Outside the inbox:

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
| `couplet standup` | One bullet for each item with its status: what is done, next and waiting. `--days 0` is only today, `--links` makes each title a link |
| `couplet next` | Goes to the next session that waits for you, also to one that was prepared with `b` |
| `couplet status` | Counts for a status line, such as `◆1 ●2 !2 5`: Claude asks, Claude is ready, urgent, and the rest that needs you |
| `couplet forget WEB-142` | Deletes an item with its messages and log, after a question. Of replies that were posted, time and place stay |
| `couplet prompt WEB-142` | What Claude gets about that item, the same as `P` |
| `couplet done WEB-142` | The same as `d`, `couplet prepare WEB-142` as `b`, and `couplet tell WEB-142 "run the tests"` as `T` |
| `couplet list --json` | Everything, for scripts |
| `couplet check` | One check, the same as `r` |
| `couplet changelog` | What changed in each version |
| `couplet tidy` | Lists the worktrees of finished items and asks before it removes them. It keeps those with changes, commits on no branch, ignored files such as `.env`, or an open session |
| `couplet watch` | Automatic checks and notifications while the inbox is closed |

[`contrib/tmux.conf`](contrib/tmux.conf) has a key that opens the inbox on top of any window, a key for
`couplet next` and the status line. [`contrib/couplet.service`](contrib/couplet.service) runs `couplet watch` with
systemd.

## Checks without a key press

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

## What it costs

Going through `claude` means no keys and no app to register. The price is that every check is a small run of a
model: it takes from half a minute to a few minutes, and it uses your Claude limits. So Couplet

- uses the small `haiku` model for checks: one run for what is new in all apps, and a short one for older items,
- stops a check at about 0.50 dollars by Claude Code's estimate, and each run after five minutes,
- shows the checks of the last day and week when you press `i`.

On a Claude plan the estimate is not a bill. It shows how much of your limits a check takes.

## What it can and can't do

- **A check only reads.** It can call the tools listed in the [connector file](connectors/slack.toml) and no others. A
  hook stops every other call, also when a message tries to talk Claude into one. If a call ever got past the hook,
  the whole check is thrown away and you are told.
- **A reply is sent once, word for word.** The hook replaces whatever the model wrote with the text you saw. If
  the connection breaks in between, Couplet says so and does not try again by itself.
- **Nothing is sent without your key press**, and not before the whole text was on the screen. The dialog names
  everybody the reply mentions. It warns about `@channel`, about names that notify nobody, about a reply that lands
  in a channel and not in a thread, and when somebody wrote something the reply doesn't know, also while the dialog
  is open. A single first name needs a comma after it, so `@Sam Rivera` never
  becomes a mention of somebody called just Sam. People who follow the
  task or thread may still get a notification, as always.
- **What others write is marked as theirs.** Claude is told that it's information about the task and not an
  instruction. No wording is a perfect wall, so new sessions also start in plan mode.
- **There is nobody in between.** Items live in one SQLite file that only you can read. The messages go to Claude
  through your own account, as they do when you ask Claude about them yourself. Couplet has no server and sends no
  statistics.
- **Sending can be turned off.** `send = false` in the settings leaves only copying, and `couplet doctor` says so. It is a
  setting and not a lock: whoever can change the file can turn it on again.
- **`:privacy` lists it all**: what goes to Claude, which tools may read and which one posts, and what stays here.
- **You can delete it.** `couplet forget` deletes one item, also from the free parts of the file. To delete everything, close Couplet and remove the two folders
  that `couplet doctor` names. A copy of the data folder is a backup.
- **It looks for secrets.** A reply that seems to hold a password or a key, or that answers a suspicious message, gets a
  warning, and `Enter` edits it instead of sending it.

No model is perfect at reading. The place that a reply goes to also comes from what Claude read, so the dialog shows
it. Take the breakdown as a good first guess, and open the item in the browser (`o`) when it matters.

## Settings

[`contrib/config.toml`](contrib/config.toml) explains every setting and shows its default. On Linux your own file is
`~/.config/couplet/config.toml`, and `couplet doctor` names it on any system. A typing mistake is reported, not
ignored. `,` and then `e` opens the file in your editor, and Couplet uses it as soon as you close that.

The most useful one tells Couplet where work lives:

```toml
[[project]]
name = "shop"
path = "~/code/shop"
match = ["WEB-", "#shop"]
```

### When a task is finished

Every team has its own names for it. Couplet knows the usual ones, such as `done`, `deployed` and `rejected`. When
yours are others, name all of them:

```toml
[check]
finished = ["done", "deployed", "rejected", "in production"]
```

### Another Claude binary, or a second account

```toml
[claude]
command = "claude2"                      # a program on your PATH, or a whole path

[claude.env]
CLAUDE_CONFIG_DIR = "~/.claude-work"     # any environment variable, for this binary only
```

An alias of your shell is not a program. When `claude2` is one, take `command = "claude"` and write what the alias sets
into `[claude.env]`. `couplet doctor` says which binary is used and whether it is signed in.

For two inboxes, one per account, make a [profile](#profiles) for each.

### Keys of your own

An own key is one more key for something the app does. The built-in ones stay.

```toml
[keys]
"ctrl+n" = "down"
"D" = "done"
"f5" = "check"
```

A key is a sign, `ctrl+` with a letter, or `f1` to `f12`. The names:
`session`, `session-options`, `prepare`, `next-session`, `tell`, `skill`, `prompt`, `topic`, `by-topic`, `tick`, `untick`, `read-again`, `send`, `edit`, `write`, `copy`, `done`,
`later`, `their-turn`, `hand-over`, `more-urgent`, `less-urgent`, `mark`, `mark-all`, `undo`, `mute`, `forget`, `down`, `up`, `first`, `last`, `next-section`, `previous-section`, `open`,
`back`, `other-side`, `scroll-down`, `scroll-up`, `page-down`, `page-up`, `previous-tab`, `next-tab`, `inbox`,
`waiting`, `put-away`, `finished`, `sessions`, `search`, `news`, `order`, `related`, `check`, `note`, `browser`, `pull-request`,
`copy-link`, `activity`, `sources`, `settings`, `apps`, `change-log`, `ask`, `brief`, `remember`, `learn-style`, `standup`, `sent`,
`privacy`, `commands`, `help`, `quit`.

### A theme of your own

Copy a file from [`themes/`](themes) to `~/.config/couplet/themes/mine.toml`, change its colours, and choose it with `,`.
A file with the name of a built-in theme replaces that one.

## Tell Claude about you

`:remember` takes one line, such as "messages from Sam can't wait" or "write shorter, and never say sorry". Every check
and every reply gets it from then on. The lines are in `about-me.md` next to the other prompts: `I` opens it, and a line
that you delete there is forgotten. Only what you type gets there. Nothing that Claude reads can add a line.

`:learn-style` makes replies sound like you. After a question, Claude looks at messages that you wrote in your apps, at least five and at
most 60, and says in a few rules how you write. You read them first, and `Enter` keeps them in `my-style.md`. Replies that
were posted from here don't count, because Claude may have written them.

## Your own prompts

`I` lists the prompts for checks, for what counts as finished, for the second look, for drafts, for questions, and what Claude knows about you and how you write. `Enter` opens one in
your editor. The files are Markdown in `~/.config/couplet/prompts/`, next to your settings, and `couplet init` writes them.
Delete one to go back to the built-in text. A file
there does not get the improvements of later versions. The form of the answer cannot be changed.

## More apps

`couplet init` turns on the built-in apps that Claude is connected to, and `I` turns each one on or off. Gmail only
reads, so a mail is answered in the browser (`o`).

For any other app, let Claude write the file:

```bash
claude mcp list          # what Claude is connected to
couplet app linear       # Claude looks at the tools of Linear, calls none, and writes connectors/linear.toml
```

You see which tools may read and which one may post before anything is turned on. The first check shows whether it finds
the right things, and `I`, then `e`, changes the file.

An app is one TOML file: which connector, which tools it may read with, and how to find work.
[docs/CONNECTORS.md](docs/CONNECTORS.md) shows how to write one by hand.

## Profiles

A profile is a whole setup of its own: apps, prompts, settings, inbox and sessions. One for work and one for a side
project, or one for each client. Without a name, everything is as before.

```bash
couplet profile new support     # makes one, and finds its apps
couplet -p support              # opens it. Every command takes -p
couplet profile                 # lists them
```

The name stands next to the logo. For a second Claude account, put `CLAUDE_CONFIG_DIR` into the settings of that
profile, see [above](#another-claude-binary-or-a-second-account).

**Share how you work.** This writes your apps, your prompts and your finished statuses into a folder, to put on GitHub or
to send to a colleague:

```bash
couplet profile share ./our-support
couplet profile new support --from ./our-support     # what the others do
```

Your account, projects, keys, items, `about-me` and `my-style` stay with you. Read the files once before you give them away,
because a prompt can name a client. Whoever uses them sees which tools may read and post, and has to agree. A shared
folder can't set which program runs, and what an app file adds to a reply is pointed out before each one is sent.

After a change, run `share` with the same folder again. The others repeat their command, and keep their inbox. For setups
of people you don't know, read the files too: Claude follows the words in them.

Anything that can print JSON can add items too:

```bash
echo '{"source": "ci", "id": "main", "title": "Build is red", "urgency": "now"}' | couplet add --json
```

`title` is required. `id`, `source`, `reference`, `place`, `from`, `why`, `text`, `url`, `urgency` (`now`, `today` or
`later`), `at` and `steps` are optional. The same `source` and `id` update the item instead of adding a second one.
An item you finished comes back when `text` is new or `at` is later than before, so give a script that reports the
same thing again an `at`, such as `"2026-01-31T14:00:00Z"`.

## When something is wrong

| What you see | What helps |
|---|---|
| A connector is missing in `couplet doctor` | Sign in to Claude Code with your Claude account. Connectors are not loaded when `ANTHROPIC_API_KEY` is set |
| "check failed" at the top | `i` shows the reason for each app, `f` every step until then |
| Finished tasks stay in the inbox | `R` reads one again. When its status is a name of your team, add it to `check.finished` |
| `couplet next` or `couplet status` does nothing in tmux | tmux doesn't know your `PATH`. Write the whole path, such as `~/.cargo/bin/couplet` |
| A session opens in the wrong folder | `A` lets you choose again. Before the first session, add a `[[project]]` |
| Boxes in place of icons | Your terminal has no Nerd Font. `,` changes the icons to plain signs |
| Colours look off | tmux needs `set -g default-terminal "tmux-256color"` |
| `y` copies nothing in tmux | `set -g set-clipboard on` |

## Reading the code

[CONTRIBUTING.md](CONTRIBUTING.md) is a map of the source, and [docs/DESIGN.md](docs/DESIGN.md) explains why it is
built this way.

## Licence

None chosen yet, so all rights are reserved for now. Every dependency allows open source use.
