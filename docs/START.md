# Get started

## Try it without an account

```bash
couplet demo      # or, in a copy of the repository: cargo run --release -- demo
```

The demo is the real app with a made-up team. It reads nothing, sends nothing and uses none of your Claude limits.
Press `r` in it to see new messages arrive, `s` and `Enter` to send a reply, and `a` to open a session.

## Set it up

You need:

- Linux or macOS
- Claude Code 2.1.295 or newer, signed in with your Claude account
- At least one work app connected to Claude, at [claude.ai/customize/connectors](https://claude.ai/customize/connectors)
  or with `claude mcp add`
- tmux, if sessions should open next to the inbox. Without it they open in the same terminal
- A [Nerd Font](https://www.nerdfonts.com) in your terminal for the icons. Without one, choose plain signs with `,`
- Optional: `gh` for the state of pull requests, `notify-send` for notifications

With [Homebrew](https://brew.sh), on macOS or Linux:

```bash
brew tap doffuxx/couplet https://github.com/DoffuXx/couplet
brew install couplet
```

Or [download it](https://github.com/DoffuXx/couplet/releases/latest) for your computer:

```bash
curl -fL "https://github.com/DoffuXx/couplet/releases/latest/download/couplet-$(uname -s)-$(uname -m).tar.gz" | tar xz
sudo mv couplet /usr/local/bin/
```

Or build it with Rust 1.91 or newer, in a copy of the repository: `cargo install --path .`

```bash
couplet           # asks two questions on the first start, then opens the inbox. Press r for the first check
couplet doctor    # says what is missing
```

The two questions are:

1. **Which apps should Couplet read?** The ones that Claude is connected to are marked already. `?` and a number shows the
   tools that an app may read with, and the one that may post. For an app that Couplet doesn't know, Claude writes the file.
2. **What should Claude be told?** Keep the [built-in prompts](ABOUT.md#your-own-prompts), or open one in your editor.

`Enter` keeps what is suggested. `couplet init` asks both again, whenever you like.

The first check looks three days back. `couplet doctor` uses no model, so run it as often as you like.

## The first check with your real apps

A check can't post anything, so this is safe:

1. Run `couplet doctor`. Every app should say "is connected".
2. Open `couplet` and press `r`. The bottom line shows what Claude does, and `f` shows every step.
3. Press `i` when it is done. Every app should say "read just now", or why it could not be read.
4. Compare two or three items with the browser. `o` opens the selected one.

Only `s` and then `Enter` post something. For the first reply, use a task or a chat that only you can see.

## What it costs

Going through `claude` means no keys and no app to register. The price is that every check is a small run of a
model: it takes from half a minute to a few minutes, and it uses your Claude limits. So Couplet

- uses the small `haiku` model for checks: one run for what is new in all apps, and a short one for older items,
- stops a check at about 0.50 dollars by Claude Code's estimate, and each run after five minutes,
- shows the checks of the last day and week when you press `i`.

On a Claude plan the estimate is not a bill. It shows how much of your limits a check takes.
