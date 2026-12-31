# Profiles

A profile is a whole setup of its own: apps, prompts, settings, inbox and sessions. One for work and one for a side
project, or one for each client. Without a name, everything is as before.

```bash
couplet profile new support     # makes one, and asks for its apps and prompts
couplet -p support              # opens it. Every command takes -p
couplet profile                 # lists them
```

The name stands next to the logo. For a second Claude account, put `CLAUDE_CONFIG_DIR` into the settings of that
profile, see [Settings](SETTINGS.md#another-claude-binary-or-a-second-account).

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
