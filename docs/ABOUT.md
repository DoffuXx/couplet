# Tell Claude about you

`:remember` takes one line, such as "messages from Sam can't wait" or "write shorter, and never say sorry". Every check
and every reply gets it from then on. The lines are in `about-me.md` next to the other prompts: `I` opens it, and a line
that you delete there is forgotten. Only what you type gets there. Nothing that Claude reads can add a line.

`:learn-style` makes replies sound like you. After a question, Claude looks at messages that you wrote in your apps, at least five and at
most 60, and says in a few rules how you write. You read them first, and `Enter` keeps them in `my-style.md`. Replies that
were posted from here don't count, because Claude may have written them.

## Your own prompts

`couplet init` and `I` list the prompts. Choose one, and it opens in your editor. The [page about prompts](PROMPTS.md) says
which run gets what.

| Prompt | What it is for |
|---|---|
| `check` | What counts as work, and how to break it down |
| `finished` | When something is over |
| `recheck` | The second look at older items |
| `draft` | How a reply is written from your rough words |
| `about-me` | Who you are, and what can't wait |
| `my-style` | How you write |
| `ask` | How questions about the inbox are answered |
| `session` | The first message of a session |

Your files are Markdown in `~/.config/couplet/prompts/`, next to your settings. One that you changed doesn't get the
improvements of later versions, so change only what you need. Empty or delete it to go back to the built-in text. The form
of the answer can't be changed.
