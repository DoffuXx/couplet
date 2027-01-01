<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/banner-dark.svg">
  <img src="docs/images/banner-light.svg" alt="Couplet" width="320">
</picture>

An inbox in your terminal for work that needs you.

Couplet reads the work apps that your own Claude account is connected to. Slack, ClickUp, GitHub,
Jira, Linear, Gmail and Circleback are built in, and Claude [adds any other one](docs/CONNECTORS.md). Each thread, task or action item becomes one item: why it needs you,
what to do, what to avoid, and a reply you can send. Press `a`, and the item opens as its own Claude Code session in tmux.
It keeps that session for good.

There are no API keys. Everything goes through the `claude` binary you already use.

![A minute with the demo: the brief, a quick answer, tabs of your own, a Claude session, usage, a month, and a check](docs/images/demo.gif)

## Get it

With [Homebrew](https://brew.sh), on macOS or Linux:

```bash
brew tap doffuxx/couplet https://github.com/DoffuXx/couplet
brew install couplet
```

Or without it. The [first page](docs/START.md) also says how to build it with Rust.

```bash
curl -fL "https://github.com/DoffuXx/couplet/releases/latest/download/couplet-$(uname -s)-$(uname -m).tar.gz" | tar xz
sudo mv couplet /usr/local/bin/
```

## Try it

```bash
couplet demo
```

The demo is the real app with a made-up team. It reads nothing, sends nothing and uses none of your Claude limits.

## Set it up

You need Claude Code 2.1.295 or newer, and a work app connected to Claude.

```bash
couplet           # asks which apps to read and what to tell Claude, then opens the inbox
```

`r` reads your apps, `couplet schedule 08:30` does it every morning, `?` shows all keys, and `couplet doctor` says what is missing.

## Documentation

It is also a website: **<https://doffuxx.github.io/couplet/>**

| Page | What is in it |
|---|---|
| [Get started](docs/START.md) | The demo, the setup, the first check, and what a check costs |
| [Every day](docs/DAILY.md) | All keys and commands, and checks without a key press |
| [Look back](docs/LOOKBACK.md) | Your month on one page, the tokens that Claude used, and a Markdown file for each task |
| [Settings](docs/SETTINGS.md) | Themes, keys of your own, statuses, another Claude account |
| [Profiles](docs/PROFILES.md) | A setup for each kind of work, and how to share one |
| [Add an app](docs/CONNECTORS.md) | The built-in apps, and whatever else Claude is connected to |
| [Tell Claude about you](docs/ABOUT.md) | How you work and write, and prompts of your own |
| [What Claude gets](docs/PROMPTS.md) | Every prompt, word for word, with diagrams |
| [Safety](docs/SAFETY.md) | What Couplet can and can't do |
| [Help](docs/HELP.md) | When something is wrong |
| [Design](docs/DESIGN.md) | Why it is built this way |

[CONTRIBUTING.md](CONTRIBUTING.md) is a map of the source.

## Licence

[MIT](LICENSE)
