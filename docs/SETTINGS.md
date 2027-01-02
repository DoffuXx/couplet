# Settings

[`contrib/config.toml`](https://github.com/DoffuXx/couplet/blob/main/contrib/config.toml) explains every setting and shows its default. On Linux your own file is
`~/.config/couplet/config.toml`, and `couplet doctor` names it on any system. A typing mistake is reported, not
ignored. `,` and then `e` opens the file in your editor, and Couplet uses it as soon as you close that.

The most useful one tells Couplet where work lives:

```toml
[[project]]
name = "shop"
path = "~/code/shop"
match = ["WEB-", "#shop"]
```

## Themes and icons

`,` opens the settings. A theme shows while you choose it, `Enter` keeps it and `Esc` goes back.

![Six of the eleven themes](images/themes.png)

- **Themes:** Gruvbox dark and light, Catppuccin Mocha and Latte, Tokyo Night, Rosé Pine, Kanagawa, Everforest,
  Nord, Dracula, and the colours of your terminal. At first it is Gruvbox, dark or light like your terminal. A theme of
  your own is a small file, see [below](#a-theme-of-your-own).
- **Icons:** from a Nerd Font, or plain signs and letters for every other font.
- **Background:** the one of the theme, or the one of your terminal, which can be transparent.

### A theme of your own

Copy a file from [`themes/`](https://github.com/DoffuXx/couplet/tree/main/themes) to `~/.config/couplet/themes/mine.toml`, change its colours, and choose it with `,`.
A file with the name of a built-in theme replaces that one.

## Keys of your own

An own key is one more key for something the app does. The built-in ones stay.

```toml
[keys]
"ctrl+n" = "down"
"D" = "done"
"f5" = "check"
```

A key is a sign, `ctrl+` with a letter, or `f1` to `f12`. The names:
`session`, `session-options`, `prepare`, `next-session`, `tell`, `skill`, `prompt`, `topic`, `by-topic`, `tick`, `untick`, `read-again`, `send`, `edit`, `write`, `copy`, `done`,
`later`, `their-turn`, `hand-over`, `more-urgent`, `less-urgent`, `move-up`, `move-down`, `mark`, `mark-all`, `undo`, `redo`, `mute`, `forget`, `down`, `up`, `first`, `last`, `next-section`, `previous-section`, `open`,
`back`, `other-side`, `scroll-down`, `scroll-up`, `page-down`, `page-up`, `previous-tab`, `next-tab`, `inbox`,
`waiting`, `put-away`, `finished`, `sessions`, `own-tab-1`, `own-tab-2`, `own-tab-3`, `own-tab-4`, `tabs`, `search`, `news`, `order`, `related`, `check`, `note`, `browser`, `pull-request`,
`copy-link`, `activity`, `sources`, `settings`, `apps`, `prompts`, `change-log`, `ask`, `brief`, `remember`, `learn-style`, `standup`, `recap`, `usage`, `sent`,
`privacy`, `commands`, `messages`, `suspend`, `redraw`, `help`, `quit`.

## When a task is finished

Every team has its own names for it. Couplet knows the usual ones, such as `done`, `deployed` and `rejected`. When
yours are others, name all of them:

```toml
[check]
finished = ["done", "deployed", "rejected", "in production"]
```

## Another Claude binary, or a second account

```toml
[claude]
command = "claude2"                      # a program on your PATH, or a whole path

[claude.env]
CLAUDE_CONFIG_DIR = "~/.claude-work"     # any environment variable, for this binary only
```

An alias of your shell is not a program. When `claude2` is one, take `command = "claude"` and write what the alias sets
into `[claude.env]`. `couplet doctor` says which binary is used and whether it is signed in.

For two inboxes, one per account, make a [profile](PROFILES.md) for each.
