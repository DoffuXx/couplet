# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

Couplet is a Rust terminal inbox (ratatui) that reads Slack, ClickUp, Circleback and Gmail through the connectors of the
user's Claude account, by running the `claude` binary. It holds no API keys and has no API clients. Each item opens
as its own Claude Code session in tmux. Linux and macOS only; Rust 1.91+.

## Commands

```bash
cargo build --release
cargo run -- demo                          # the real app with a made-up team, no account, no usage
cargo run -- doctor                        # what is missing; uses no model
cargo clippy --all-targets                 # has to be silent (pedantic lints are on)
cargo fmt
cargo test                                 # unit tests, and tests/demo.rs
cargo test merge::                         # unit tests of one module
cargo test --test demo finishing_can_be_undone   # one end-to-end test
```

- `tests/demo.rs` drives `couplet demo` in a private tmux server and reads the screen. Without tmux these tests
  print "skipped" and pass, so a green run there proves nothing.
- `COUPLET_HOME=<dir>` puts config and database in one folder. Set it when trying changes by hand, so the real inbox
  stays untouched.

## Architecture

Dependencies point downwards: `tui`/`commands` → `engine`, `session`, `claude`, `connector` → `inbox`. `inbox` knows
nothing about the others. `workspace.rs` bundles settings, database and `claude` into the one value passed around.
[CONTRIBUTING.md](CONTRIBUTING.md) has the full source map, [docs/DESIGN.md](docs/DESIGN.md) the reasons.

Two different ways of running `claude`:

- `claude/`: runs that answer and end (`claude -p`): checks, re-checks, drafts, sending.
- `session/`: interactive sessions a person works in. They report back through hooks, which call `couplet hook`
  (`session/hooks.rs`); `plugin/` adds `/couplet:reply` and `/couplet:status`.

A check: `engine/schedule.rs` or a key → `claude/check.rs` builds one prompt for all connectors →
`claude/guard.rs` (a `PreToolUse` hook) allows only listed tools → the answer fits `prompts/check.schema.json` →
`claude/answer.rs` cleans it → `inbox/merge.rs` decides what is new → `claude/recheck.rs` and `engine/check.rs`
close finished older items → `tui/` hears of it through a channel.

In `tui/`, keys, the engine and jobs change `app::App`; `tui/view/` only draws.

`demo/` (code in `src/demo/`, data in `demo/*.json`) replaces only `claude` and `gh`. Checks, guard, sending and
hooks run the real code, so a change in the `claude` protocol needs the stand-in (`src/demo/claude.rs`) updated too.

## Safety rules that must hold

- Only `claude/send.rs` can post, and only the exact text a person confirmed.
- A check only reads. A connector's `read` list is the whole allowance.
- Text from outside goes through `text::sanitize` or `text::single_line` before it is stored.
- Something that uses Claude limits needs a key press or a setting that turned it on.
- A reply's address comes from the item ID, never from the reply text. Links are kept only if https and on the
  connector's `hosts`.

## Conventions

- Drawing changes only sizes and scroll positions. Keys never draw.
- Signs on screen come from `tui/icons.rs` (each with a plain twin), colours from `tui/theme.rs`.
- Connectors and themes are data: a new app is one TOML file ([docs/CONNECTORS.md](docs/CONNECTORS.md)).
- User-visible changes go into `CHANGELOG.md` in the user's words; the app shows that file.
- Comments say why, names say what. Demo data, tests and pictures are all made up.

## Files compiled into the binary

A file in the user's `connectors/`, `themes/` or `prompts/` folder replaces the built-in one (`claude/prompts.rs`
adds a fixed safety line after any prompt).

`connectors/`, `themes/`, `prompts/`, `plugin/`, `demo/*.json`, `CHANGELOG.md` and `contrib/config.toml` are embedded
with `include_str!`, so rebuild after editing them. A new built-in connector or theme also needs an entry in the list
in `connector/mod.rs` or `tui/theme.rs`.

- `contrib/config.toml` is the file `couplet init` writes: a new setting goes there with its default.
- Tests read the docs: every key action name must appear in `docs/SETTINGS.md` (`tui/keys.rs`), and the first two TOML
  blocks of `docs/CONNECTORS.md` must parse as a connector.
