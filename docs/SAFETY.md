# What it can and can't do

- **A check only reads.** It can call the tools listed in the [connector file](https://github.com/DoffuXx/couplet/blob/main/connectors/slack.toml) and no others. A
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
- **You can delete it.** `couplet forget` deletes one item, and with `--all` everything that has some words, so that nothing of it is left in the database either. To delete everything, close Couplet and remove the two folders
  that `couplet doctor` names. A copy of the data folder is a backup. [Markdown files](LOOKBACK.md#a-file-for-each-task)
  are off at first. When you turn them on, they are in the folder you chose, and `couplet forget` deletes them too.
- **It looks for secrets.** A reply that seems to hold a password or a key, or that answers a suspicious message, gets a
  warning, and `Enter` edits it instead of sending it.

No model is perfect at reading. The place that a reply goes to also comes from what Claude read, so the dialog shows
it. Take the breakdown as a good first guess, and open the item in the browser (`o`) when it matters.
