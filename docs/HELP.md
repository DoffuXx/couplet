# When something is wrong

| What you see | What helps |
|---|---|
| A connector is missing in `couplet doctor` | Sign in to Claude Code with your Claude account. Connectors are not loaded when `ANTHROPIC_API_KEY` is set |
| "check failed" or a red `!` at the top | `i` shows the reason for each app, `f` every step until then |
| Finished tasks stay in the inbox | `R` reads one again. When its status is a name of your team, add it to `check.finished` |
| `couplet next` or `couplet status` does nothing in tmux | tmux doesn't know your `PATH`. Write the whole path, such as `~/.cargo/bin/couplet` |
| A session opens in the wrong folder | `A` lets you choose again. Before the first session, add a `[[project]]` |
| Boxes in place of icons | Your terminal has no Nerd Font. `,` changes the icons to plain signs |
| Colours look off | tmux needs `set -g default-terminal "tmux-256color"` |
| `y` copies nothing in tmux | `set -g set-clipboard on` |
