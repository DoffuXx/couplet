# Add an app

An app is one TOML file. It names a connector (an MCP server) that Claude Code can already use, the tools that may
read with it, and what counts as work. No Rust is needed.

These apps have a file already, and `couplet init` or `I` in the inbox turns them on and off:

| App | Connect it with | Replies |
|---|---|---|
| Slack, ClickUp | [claude.ai](https://claude.ai/customize/connectors) | from Couplet |
| Jira | [claude.ai](https://claude.ai/customize/connectors), as Atlassian | from Couplet. In a service project, a customer can see them |
| GitHub | `claude mcp add`, see [its server](https://github.com/github/github-mcp-server) | from Couplet |
| Linear, Circleback, Gmail | [claude.ai](https://claude.ai/customize/connectors) | in the browser (`o`) |

For any other app, Claude can write the file:

```bash
claude mcp list          # what Claude is connected to
couplet app asana        # Claude looks at the tools of Asana, calls none, and writes connectors/asana.toml
```

You see which tools may read and which one may post before anything is turned on. The first check shows whether it finds
the right things, and `I`, then `e`, changes the file.

The rest of this page is for writing the file by hand, and for changing what Claude wrote. Claude gets this page too.

## 1. Connect it to Claude Code

Add it at [claude.ai/customize/connectors](https://claude.ai/customize/connectors), or with `claude mcp add
--scope user`. Then look up its exact name:

```console
$ claude mcp list
claude.ai Asana: https://… - ✓ Connected
```

The part before the colon is what `server` needs. When somebody else has the same app under another name, such as
`asana` or `plugin:work:asana`, Couplet finds it.

## 2. Write the file

Save it as `connectors/asana.toml` next to your settings file. On Linux that is
`~/.config/couplet/connectors/asana.toml`. A file with the name of a built-in connector replaces that one.

```toml
label = "Linear"
tag = "LI"                       # two letters for the list
icon = "\U000f0516"              # or one sign of a Nerd Font, from nerdfonts.com/cheat-sheet
color = "yellow"                 # red, green, yellow, blue, purple, aqua, orange, gray
server = "claude.ai Asana"
hosts = ["linear.app"]           # links to other places are dropped

# A check can call these tools and no others.
read = ["list_issues", "get_issue", "list_comments"]

instructions = """
Call list_issues with assignee "me", updated since the start time. Read the comments of every issue \
that is new or changed.

One item is one issue.
- id: the issue ID.
- reference: the identifier such as ENG-42.
- place: the team name.
- people: everyone in the comments, with their user ID.
"""

# Optional: how to see whether older items are still open.
recheck = """
Call get_issue for each item.
"""
```

The tool names above are an example. Use the ones the server really has: ask Claude Code "which tools does the
Linear server have?".

## 3. Allow replies, if you want

```toml
[reply]
tool = "create_comment"
arguments = { issueId = "{id}", body = "{text}" }
```

| Setting | Meaning |
|---|---|
| `tool` | The one tool that posts a reply |
| `arguments` | What it gets. `{id}` is the item's `id`, `{text}` is the reply |
| `mention` | How the app writes a mention, with `{name}` and `{id}`. Without it, `@Name` stays plain text |
| `reserved` | Signs that the app reads as an order, such as its own form of a mention. A reply can't contain them |
| `direct` | The start of an ID that belongs to a direct conversation. Anywhere else the dialog warns when a reply isn't in a thread |
| `id_parts` | Splits an `id` like `C1/17.5` at the slashes and names the parts, so that `arguments` can use them |
| `numbers` | Arguments that have to be a number and not text, such as `["issue_number"]` |
| `only_known_mentions` | `true` when every `@name` reaches somebody, as on GitHub. A name that nobody in the conversation has is then refused |
| `broadcasts` | Words that notify many people. The send dialog warns about them |

An issue on GitHub needs three parts and a number. The built-in file does it like this, with an `id` like
`owner/repo/12`:

```toml
[reply]
tool = "add_issue_comment"
id_parts = ["owner", "repo", "number"]
numbers = ["issue_number"]
arguments = { owner = "{owner}", repo = "{repo}", issue_number = "{number}", body = "{text}" }
```

`{thread?}` with a question mark leaves the argument out when that part is missing.

The address of a reply always comes from the item's own `id`, never from the words of the reply. So
`arguments` has to hold `{id}`, or every part of `id_parts`. Any other value, such as `notify_all = true`, is shown in the
send dialog each time.

## 4. Turn it on

Press `I`, mark it and press `Enter`. Or change the `sources` line that your settings file has under `[check]`:

```toml
sources = ["clickup", "slack", "circleback", "linear"]
```

`couplet doctor` says whether the server answers. Then press `r`.

## Tools that can both read and write

Some servers have one tool for everything. Limit its arguments, and the guard refuses every other call:

```toml
read = [
    "get_task",
    { tool = "execute", only = { operator = ["list", "get"] } },
]
```

## Writing good instructions

- Name the tools and arguments of the first call. It saves the model a round of guessing, and that saves limits.
- Say what one item is, and which value never changes. That value is its `id`.
- Say what to skip: bots, joins, reactions.
- In `recheck`, prefer one call that answers for many items. Without it, Claude reads each item by its `id`.
- When something is finished is the same for every app, so it is not part of this file. See `prompts/finished.md`.
- Press `f` during a check. It shows every call with its arguments, so you see what the instructions led to.

## Add items from a script

Anything that can print JSON can add items too:

```bash
echo '{"source": "ci", "id": "main", "title": "Build is red", "urgency": "now"}' | couplet add --json
```

`title` is required. `id`, `source`, `reference`, `place`, `from`, `why`, `text`, `url`, `urgency` (`now`, `today` or
`later`), `at` and `steps` are optional. The same `source` and `id` update the item instead of adding a second one.
An item you finished comes back when `text` is new or `at` is later than before, so give a script that reports the
same thing again an `at`, such as `"2026-01-31T14:00:00Z"`.
