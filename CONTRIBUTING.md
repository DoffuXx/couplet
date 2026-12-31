# Working on Couplet

```bash
cargo run -- demo          # the real app with a made-up team
cargo test                 # tests/demo.rs plays the demo in tmux
cargo clippy --all-targets # has to be silent
cargo fmt
```

Set `COUPLET_HOME=/tmp/somewhere` to work with an inbox of your own that you can throw away.

## The map

```text
connectors/    one TOML file per app: what may be read, and how a reply is posted
themes/        one TOML file per theme
prompts/       what Claude is asked, and the form of its answer
plugin/        what every session gets: the hooks' home and two skills
demo/          the made-up team

src/
  tui/         state and keys. tui/view/ only draws
  commands/    everything besides the inbox itself
  demo/        stand-ins for `claude` and `gh`
  engine/      what happens in the background: checks, timers, doorbell, pull requests, notifications
  session/     sessions a person works in: launching, hooks, tmux
  claude/      runs that answer and end: checks, drafts, sending, the guard, and what they are doing
  connector/   reads the files in connectors/ and builds replies
  inbox/       items, how news is merged into them, the database, and the log of what Claude does

  workspace.rs settings, database and `claude` in one value that everything else gets
  config.rs, paths.rs, process.rs, clock.rs, text.rs, error.rs
               small helpers that know nothing about items or screens
```

Each folder starts with a comment that says what it is for. Dependencies point down this list from `tui` and
`commands` to `inbox`, which knows nothing about the others.

## A check, step by step

1. `engine/schedule.rs` says that a check is due, or a person presses `r`.
2. `claude/check.rs` builds one prompt for all connectors, and `claude/reading.rs` starts `claude -p` with it.
   `engine/recorder.rs` writes down every step.
3. `claude/guard.rs` runs before every tool call and allows only the listed ones.
4. The answer has to fit `prompts/check.schema.json`. `claude/answer.rs` cleans it: links, names, lengths.
5. `inbox/merge.rs` decides what is new, what is news and what comes back.
6. `claude/recheck.rs` asks for the state of older items, and `engine/check.rs` closes the ones that are finished.
7. `tui/` hears about it through a channel and draws.

## House rules

- Text from outside goes through `text::sanitize` or `text::single_line` before it is stored. A message must not be
  able to move the cursor.
- Only `claude/send.rs` can post, and only what a person confirmed.
- Something that uses Claude limits needs a key press or a setting that turned it on.
- Drawing changes nothing but sizes and scroll positions. Keys never draw.
- Comments say why. Names say what.
- A sign on the screen comes from `tui/icons.rs`, where it has a plain twin. A colour comes from `tui/theme.rs`.
- What people notice goes into `CHANGELOG.md`, in their words. The app shows it.
- Everything in `demo/`, tests and pictures is made up.

## Tests and releases on GitHub

`.github/workflows/test.yml` runs the format, the lints and all tests on Linux and macOS, for every pull request.

`.github/workflows/release.yml` makes a release out of a tag. The tag has to be the version in `Cargo.toml` and in
`Formula/couplet.rb`, and its section in `CHANGELOG.md` becomes the text of the release:

```bash
git switch main && git pull
git tag v0.4.0 && git push origin v0.4.0
```
