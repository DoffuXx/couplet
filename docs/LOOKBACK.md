# Look back

What you finished, what it took, and what happened to one task. All of it comes from what Couplet wrote down on your
machine, and none of it asks Claude.

## Your month

`:recap` in the inbox, or `couplet recap` in the shell. `h` and `l` go to another month, and `y` copies the page as
Markdown. `o` makes it a page for your manager or a client: without your own notes, and without what is about Claude.

![A month: numbers, finished tasks by topic, and who needed you](images/recap.png)

```bash
couplet recap                          # this month
couplet recap last > december.md       # the month before
couplet recap 2026-11
couplet recap last --tab "Bike shop"   # only what is in this tab of yours, for an invoice
couplet recap last --for-others        # the page for a manager or a client
```

It counts what came in, was finished, answered and merged, and lists the finished tasks: by [tab](DAILY.md#tabs-of-your-own)
when they are in one of yours, else by topic. Then come those that you worked on and that are still open, and those that
you handed to somebody else with `M`. `Tab` on the page shows one of your tabs alone.

- **closed in its app** means that the task got a finished status there. By whom, the app doesn't say.
- **Finished by others** is what was only good to know.
- **Your own notes** have a part of their own. `couplet standup` never tells about them.

It goes back to the day you started with Couplet. Only how many tasks came in is counted since version 0.5.

## What Claude used

`U` in the inbox, or `couplet usage`. Each colour and shade is something that Claude did for you.

![Tokens by day, and by what they were for](images/usage.png)

- **Checks, replies and questions** are counted since version 0.5. A check can be two runs: one for what is new, and one
  for older items. What a check used before you stopped it, nobody knows, so it is missing.
- **Setup** is when Claude looked at how you write, or wrote the file of a new app.
- **Sessions** are read from the files that Claude Code keeps, so those of before are in there too. After `/clear`, only
  the newest conversation of a task counts. Sessions that you start without Couplet are not in there.
- **New tokens** are what Claude read for the first time, and what it wrote. What it reads again from its cache costs
  about a tenth and stands below.
- The dollars are Claude Code's own estimate. On a subscription they are not a bill.

## A file for each task

Off at first. `,` and then **Markdown files** turns it on, or a line in the settings file:

```toml
markdown = "~/couplet"
```

Each task gets a file such as `0012-web-142-sticky-header.md`. It starts with what the task is, and grows with
everything that happens:

```markdown
---
couplet: 3fa9c0d1e2b3a4f5
---

# WEB-142 Sticky header covers the mobile menu

## 2027-01-01 09:03 · Sam Rivera wrote

> @you the menu opens behind the header on my phone. Can you fix it before the demo?

## 2027-01-01 11:20 · Pull request #88 approved

## 2027-01-01 11:42 · You wrote

> It's on staging.

## 2027-01-01 11:42 · Waits for Sam Rivera
```

- Messages have the time at which they were written. Everything else has the time at which Couplet saw it.
- Write into them, rename them, or move them into folders below this one. Couplet knows its files by the line `couplet:`
  at the top, and adds to the end. So the folder can be your Obsidian vault: a note without that line is never touched.
- A file that you delete starts again with the next thing that happens.
- A new file can only be read by you. Mind where the folder is: a synced one takes what others wrote to you along.
- `:forget` and `couplet forget` name the file before they delete it, and say when you wrote into it. `k`, or
  `--keep-files`, keeps it. A copy outside this folder is yours to delete.
- Turning the files off leaves those that are there. When one can't be written, the inbox says so.

## What is kept, and for how long

| What | Where | Until |
|---|---|---|
| Tasks with their conversation, steps and state | `inbox.db` | you `:forget` them |
| When each one came in, was finished, answered or merged | `inbox.db` | the same |
| The exact words of every reply that you sent | `inbox.db` | `:forget` deletes the words, and keeps time and place |
| Every check, and the tokens of every run | `inbox.db` | you delete the file |
| What Claude did, step by step (`f`) | `inbox.db` | newer lines push out the oldest |
| The whole story of a task | Markdown files, when they are on | you delete or `:forget` them |

To forget everything about a topic or a person: search for it, `V` selects all of it, and `:forget` asks once.
`couplet forget --all jonas` does the same.

`couplet doctor` says where `inbox.db` is. A copy of that folder is a backup.

## When you leave

`couplet export ~/old-tasks` writes a Markdown file for each task, also for those that were finished before you turned the
files on. `couplet list --json` has the same for a program.
