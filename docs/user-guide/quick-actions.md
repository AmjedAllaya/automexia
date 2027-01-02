# Quick Actions and reviewed workflows

A **Quick Action** is a saved command that one key puts on your prompt. Nothing
runs on its own: you choose an action, the command appears on your prompt, and you
press Enter when it is what you want. A
**workflow** is an ordered list of up to 32 such commands that Automexia sends
one at a time after you approve it.

## Open Quick Actions

Press `Ctrl+Shift+O` (`Cmd+Shift+O` on macOS). You can also open the command
palette with `Ctrl+Shift+P` (`Cmd+Shift+P`) and choose **Quick Actions** under
**Tools**.

The list has your actions at the top, each with the command it types, the ones
you [use most](#what-comes-first) first, and the other choices below them: make a new one, add ready-made ones, edit or delete,
import and export, and help. Typing searches your actions and every choice: type any
words of the name, tags, description or command, in any order. `web restart` finds an
action that types `kubectl rollout restart deployment/web`. The arrows or Tab move the
highlight, and then:

| Key | What it does with the highlighted action |
| --- | --- |
| Enter, or a click | Puts its command on your prompt. Values are asked for first. |
| Right arrow, or a click on `›` | Opens its page: the command, insert, copy, edit, pin, turn off, duplicate, delete. |
| `Ctrl+E` (`Cmd+E`) | Edits it. Saving brings you back to the same place in the list. |
| `Ctrl+C` (`Cmd+C`) | Copies its command. |
| `Ctrl+P` (`Cmd+P`) | Pins it to the top of the list, or unpins it. |
| Escape, or the **ESC** badge | Goes back. |

Anything drawn as a button can be clicked, and the pointer turns into a hand over
it. Headings, explanations and command text are plain text: they are never
highlighted and do nothing when clicked. A `›` means the row opens another page.

A fresh installation shows no actions yet. The list explains what to do next,
and **How Quick Actions work** opens a short in-app guide with the same ideas as
this page.

## What comes first

Your pinned actions are at the top, in the order of their names, so they stay where
you expect them. Then come the actions you use most, and then the rest by name. What
you used lately counts for more than what you used long ago: after two weeks
without use, past uses count for half. A new action starts near the top.

When you search, the best match comes first: whole words before parts of words, and
the name before the command. Among actions that match about equally
well, the one you use more is first. A pin also shows in a search, as the picture in
front of the name.

Inserting and copying an action, and starting a workflow, count as using it. This is
kept in `usage.json` beside your saved actions, on your computer only: for each
action its identifier, how much and when it was last used, and whether it is pinned.
It never holds commands, the values you typed, folders or machine names. Actions
from a cloud context are not counted and cannot be pinned. Delete the file to start
again. Exporting your actions leaves it out.

## Try it in two minutes

1. Run a command you use often, such as `git status`.
2. Press `Ctrl+Shift+E` (`Cmd+Shift+E` on macOS). Automexia shows the command and
   suggests a name. Press Enter to save it, or type another name first. You are
   back at your prompt, and the footer says it was saved.
3. Open Quick Actions and press Enter on your action. The command appears on your
   prompt. Edit it if you like, then press Enter yourself.

Saving never runs anything. To save a command you have not run yet, press
`Ctrl/Cmd+N` in the action list, type it and press Enter.

## Save a command in two keys

There are four ways to start, and each leads to the same short page: the command,
a suggested name, and **Save**.

| Start | When to use it |
| --- | --- |
| `Ctrl+Shift+E` (`Cmd+Shift+E` on macOS) | You just ran it and will need it again. |
| **Save the last command**, first under **More** in the list | The same, when the list is open. It is also in **Last-command actions** and the command palette. |
| `Ctrl/Cmd+N` or **New Quick Action** | You want to type or paste the command. What you were searching for is filled in. |
| **Save this as a Quick Action**, last while you search | You looked for it and it is not there yet. What you typed is the command. |

The suggested name is the command itself, without a leading `sudo`. Start typing
to replace it. Under the name you can go back with **Change the command**, or open
**More options** for the shell, description, risk level and the other settings. The
page says so when the same command is already saved.

Saved actions are plain text on your computer. When a command seems to hold a
password or token, the page says so and offers **Change the command** first;
**Save it anyway** is a separate choice. The check can miss a secret, so read the
command.

The last command is the one that finished last in the pane you are in. Automexia
reads it from the terminal only when you ask. Some shells do not mark what you
type: Fish, and any shell without shell integration. A command of several lines
is not read either. The page then says why and lets you type or paste the command.

## Start from a ready-made action

Choose **Add ready-made actions** to see reviewed starter commands grouped by
tool, such as Git, Docker, Kubernetes, Helm, Terraform and the major cloud
command-line tools. Open a tool, then an action, to read the exact command, any
value it will ask you for (for example a branch name) and its risk level. Choose
**Add to my Quick Actions** to save your own copy.

Adding a starter never runs it and does not check whether the tool is installed.
If the tool is missing, your shell says so when you run the inserted command.
The pack's page then says **Added**, and also says if the action will not show in
the terminal you are in, because it is for another shell.
Starters you add behave like any other saved action: they appear in the list and
are marked **Ready-made** in **Edit or delete actions**. Opening one shows its
command, and lets you turn it on or off, **Delete…** it, or
**Duplicate to change it**, because the commands of a starter are reviewed and
fixed. An action you already added is marked **Added**.

The same starters are available outside the app: `automexia packs list`,
`automexia packs show <pack>` and `automexia packs enable <pack> <action>`.

## Instructions you use again

A Quick Action can keep the words you give an AI agent, so you do not type them
again. Save a command such as
`claude "Explain the last commit and what could break"`. Choosing it puts the
line on your prompt; change what you like and press Enter. For words that are
different every time, use a blank, such as `claude {task}`.

Ready-made sets of four (review my changes, explain this project, fix the
failing tests, test my changes) are in files you can import:

| Agent | File |
| --- | --- |
| Claude Code | [claude-code.toml](../examples/agent-tasks/claude-code.toml) |
| Codex | [codex.toml](../examples/agent-tasks/codex.toml) |
| Antigravity | [antigravity.toml](../examples/agent-tasks/antigravity.toml) |

Save the file you want, then in Quick Actions choose **Import and export**, then
**Import actions from a file**. Each file carries a checksum, so change the
words after importing: open the action in **Edit or delete actions**. A file
edited by hand is refused. Gemini CLI users with an organization licence or an
API key can import the Antigravity set and change the program from `agy` to
`gemini`.

## Risk levels

Risk is a label you set so Automexia knows how carefully to ask.

| Level | Meaning | What choosing it does |
| --- | --- | --- |
| Read-only | Only shows information | Puts it on your prompt |
| Changes things | Changes something | Puts it on your prompt |
| Can delete data | Can delete or overwrite data | Shows the exact command and asks twice |
| Needs admin | Needs elevated rights | Shows the exact command and asks twice |

## When the command is shown first

Your own ordinary actions go straight to your prompt, where you read them before
you press Enter. The exact command is shown on a page first, with **Insert into
terminal** and **Copy command**, when there is something to check:

- the action can delete data or needs admin rights, or opens a host marked as
  production. These also ask a second time;
- it was made from a cloud or cluster context, or comes from the folder you are in;
- its values were read from a [table row](#fill-an-action-from-a-table-row);
- a full-screen program such as an editor is open, because the text would be typed
  into that program. Copying is not held back by this.

New actions start as **Changes things**. The editor describes each level when you
change it. The actions file and `automexia packs` call these levels `read-only`,
`mutating`, `destructive` and `privileged`.

## Where an action appears

An action is saved for one shell and appears only in terminals that use that
shell, because the same text can mean different things in PowerShell, CMD, Bash,
Zsh and Fish. If you saved an action and cannot see it, check that the current
terminal uses the same shell. When actions exist only for other shells, the list
says how many and where they appear. **Edit or delete actions** always lists
every action, including disabled ones.

## Choose what to make

**New Quick Action** (`Ctrl/Cmd+N` inside the action list) opens on a field for the
command, because that is what most actions are. Type it, press Enter, and name it.
What you type decides what it is:

| You type | You get |
| --- | --- |
| `docker compose up -d \| tee log` | One line, inserted exactly as you wrote it, in this shell. |
| `git switch {branch}` | A command that asks for a branch each time, in every shell. |

Below the field, the page starts the other kinds:

| Choice | Use it for |
| --- | --- |
| The last command you ran | The command that just finished, without typing it again. |
| Several steps | A workflow: commands that run one after another after you approve. |
| A saved host | A shortcut to a host saved in the Connection Hub, optionally with one command to run there. See [SSH shortcuts](#ssh-shortcuts). |
| A ready-made action | The starter actions above. |

`Ctrl/Cmd+Shift+N` in the list starts a workflow at once.

## Make a command that asks for values

Press `Ctrl/Cmd+N` and write the command the way you would type it, with `{name}`
where a value goes:

```text
git switch {branch}
```

A blank is its own word, and its name uses lowercase letters, digits, `-` and
`_`. Use the same name twice to ask for it once. After you accept the command the
page says what it will ask for. Braces that are part of a command, such as
`stash@{0}`, are left alone; if `{name}` itself belongs to your command, choose
**Save it exactly as written**.

To change the wording of a question, choose **More options** and open, for
example, **Question for {branch}**. Editing the command later keeps the questions
for blanks that are still there.

When you use the action, one page asks for its values and shows the command as you
type them. Enter goes to the next value that is missing, and after the last one the
command is on your prompt:

| Key | What it does |
| --- | --- |
| Enter | Keep this value and go on; after the last one, put the command on your prompt |
| `Tab`, `Shift+Tab` | Go to the next or previous value, to change or skip one |
| Up, Down | Choose a suggested value, such as the default |
| Right | Put the suggested value in the field, to change it first |
| Esc | Go back to the list |

If the command is shown before it is used, Esc there returns to the values, which are
still filled in.

Each value is passed as one word. It is quoted for your shell where your shell needs
that, so a value such as `x; rm -rf y` stays text and cannot add a second command,
while an ordinary one reads as you would type it: `git switch main`.

Every word is passed exactly as written, so pipes, redirects, quotes, `$` and
backticks are not expanded next to a blank. Automexia says so instead of saving
something that would quietly do nothing; **Save it exactly as written** keeps such
a line without blanks. Names, descriptions and questions never run anything and
should not contain passwords or tokens.

A command with blanks is offered in every shell because it is quoted for the
shell that uses it. **Works in** limits it to the shell of the terminal where you
are creating it, and back again. The first word is a program name such as `git`,
not a path such as `./deploy`; Automexia says so instead of saving it.

If your shell cannot carry a value safely (for example a `%` in CMD), the page says
so and keeps what you typed, so you can correct it. A required value that is still
empty is asked for. An action that already exists with a word the
one-line form cannot hold, such as a word with a space, keeps the editor that
lists its arguments one by one.

## Preview before you save

**Preview** is a row in the editor. It shows, without running or saving
anything:

- whether the draft can be saved, and if not, the first thing to fix, in the same
  words **Save** would use;
- the exact command your shell would receive. For a command with blanks each
  blank gets an example value, `example-branch` for `{branch}` unless the blank has
  a default, and the command is quoted for the shell of the terminal you are in
  (or the first shell the action supports);
- **Try a value for {branch}**, to type another value and see how it is quoted.
  A value the shell cannot carry safely is explained rather than altered;
- for a workflow, its steps in order.

Long commands continue over several rows; a page that shows an exact command
always shows all of it, however long, and a reason an action
cannot be used is shown in full too. The preview does not look for the
program, so it works the same on a machine that does not have it.

## Change the details in the editor

**More options** on the page that asks for a name opens the editor with the command
filled in. So do **Edit** and **Duplicate** on a saved action. Description is
optional. The shell selector keeps PowerShell, CMD, Bash, Zsh and Fish commands
separate; the same text can have different meanings in different shells.

Open a field with Enter. `Ctrl/Cmd+A` selects its value, typing or paste replaces
it, Enter accepts it and Escape cancels that field edit. Paste works in the
fields and in the question for a value: a trailing line break is dropped and a tab
becomes a space, while text of several lines is not pasted, because a saved
command and a value are one line. `Ctrl/Cmd+S` saves the draft. Saving never runs
the command. Escape from the editor asks before discarding changes, and only
when something changed.

When a save is refused, the row to change is highlighted and the sentence says
what to fix.

Choose the saved action to use it. Its text goes to
the current terminal's input buffer; edit it or press Enter yourself. An action's
own page (Right arrow) has the same **Insert into terminal**, and **Copy
command**. Actions that can delete data or need admin rights
[are shown first](#when-the-command-is-shown-first) and require
another confirmation. Existing typed actions retain their exact arguments and shell
quoting; their public parameters are requested first. Secret parameters
remain unavailable in this interface.

Changes are saved to the existing `actions/actions.toml` store under the
configuration directory. The terminal does not write a separate action preference
database. If another window changes that store, the save fails without
overwriting it and says so in a few short lines. Your draft remains open: choose
**Duplicate** to preserve it as a separate action, or discard it and reopen the
saved version.

Automexia notices a change that another window or program makes to the file,
usually within a second. It looks for one twice a second rather than
continuously, so that an idle terminal can leave the processor asleep.

After you save an action that will not show in the list of the terminal you are in
(it is turned off, or it is for another shell), a page says so and why, with a way
back to the list and to **Edit or delete actions**.

The editor shows what the action is first (name and command, or its host or
steps), then **Save**, then **More options**: description, shell, table columns,
risk level, on or off, preview, duplicate and delete. A row that says **click to
change** moves to its next value each time you choose it.

## Edit or delete actions

**Edit or delete actions** is where you look after everything you have saved. It is
a list you can search, filter, and change one action or many at a time, and the
last change can be taken back.

**The list.** The first line says how much is saved, for example
`12 saved · 3 ready-made · 2 off`. Your own actions come first, then imported ones
and ready-made ones, each by name, in the same order every time. Each row says
whether the action is **Off** or **Ready-made**, its risk, and the shell it is
for, so you can see why one is missing from a terminal. Type to search by name.

**Filter the list** cycles through **All actions**, **Your actions**,
**Ready-made**, **Turned off** and **Other shells** (actions that are on but are
saved for a different shell than this terminal's). It appears when a filter would
hide something. A filter that holds nothing is skipped, and the filter is
remembered until you close Quick Actions. It only changes what the list shows;
nothing is changed or deleted by it.

**One action.** Choose an action to open its page. It shows the description, the
whole command (or every step of a workflow), why it is not offered in this
terminal if it is off or for another shell, and whether another action has the
same name. Under **Details** are its risk, the shells it works in, its source
(yours, imported, or which starter pack) and the table columns it fills. The page
offers:

- **Edit** for your own and imported actions. Saving or leaving the editor
  returns to this page.
- **Turn off** or **Turn on**, saved at once. A turned-off action is kept but is
  never offered.
- **Duplicate** (or **Duplicate to change it** for a starter or other action whose
  commands are fixed), which opens an editable copy as a draft.
- **Delete…**, which asks first on a page that starts on **Keep it**.

**Many at once.** **Change many at once…** appears when the filter shows more
than one action and acts on all of them: turn them all off or on (only those that
would change are counted) or **Delete all…**, which lists the first names and the
number of the rest before it asks. For example, choose the **Ready-made** filter
to turn every starter off.

**Undo.** After turning actions on or off or deleting them, an **Undo** row at the
top of the list and of the action's page takes the change back exactly, including
a deletion. Undo is kept until you leave the manager, edit an action, or make
another change; it is not saved. A change made in another window since then makes
Undo refuse and say so, and nothing is changed.

Every change is one all-or-nothing save to the same store as the editor, so a
change to many actions is never half done, and a change made from an out-of-date
view is refused instead of overwriting another window. Actions that follow a
workspace cannot be turned on or off here.

### If a saved action is missing

- The action is saved for another shell. Open **Edit or delete actions** and
  choose the **Other shells** filter, or open the action: its page names the shell.
  Switch to a terminal that uses it.
- The action is turned off. Choose the **Turned off** filter, open the action and
  choose **Turn on**.
- The search text does not match. Clear the search box.
- Another window saved a conflicting change. Your draft stays open; use
  **Duplicate** to keep it.

## Build a workflow

Choose **Several steps** under **New Quick Action**, or **New workflow**
(`Ctrl/Cmd+Shift+N` inside Quick Actions). Name it and
open **Step 1**. Each step has:

- **Command:** one command line, at most 4,096 bytes. The selected shell parses
  it normally. Automexia does not add quoting or substitute hidden values.
- **Shell:** the shell that will receive this step.
- **After this command:** successful completion, a new integrated shell, or
  pause after successful completion.
- **Timeout:** 1–3,600 seconds, measured while waiting for the completion condition.
- **Move earlier / Move later / Remove step:** edits the draft's order.

Use **Add step** for up to 32 steps. Give the workflow a risk classification
that describes its most consequential command. Do not put passwords, tokens,
private keys or other credentials in saved commands. Use your shell's normal
interactive authentication or a configured external credential reference.

Saving and opening a workflow never execute it. In its review, open any numbered
step to read the complete command in scrollable display fragments, including
text that does not fit the summary row. These fragments do not change the
stored command. Escape returns to review. **Run workflow** is the explicit
approval to submit the displayed steps automatically in the current terminal.
Destructive and privileged workflows require a second Run confirmation.

The first step needs an empty integrated prompt. After each command, Automexia
waits for the matching command's successful exit status and the next empty
prompt. A failed command, missing status, timeout, terminal reset, unexpected
shell change, keyboard input or pasted input pauses further steps. The
terminal's own replies to a program are not input. No command
is retried automatically. Stock CMD does not supply the verified command
identity/status required by automatic workflows; use ordinary insert-only
Quick Actions there. Missing or disabled integration also prevents automatic
submission.

For example, a local PowerShell workflow can run `git status --short`, then
`git diff --stat`, with **successful completion** for both. A shell-appropriate
workflow may change directory in one step and run a tool in the next; the
existing shell owns that directory change. Actions with a separate fixed-CWD
policy are shown as unavailable rather than silently ignoring that policy.

## SSH shortcuts

A shortcut turns a host you saved in the [Connection Hub](connection-hub-and-ssh.md)
into a Quick Action, so reaching it is a search and an Enter instead of typing
`ssh -l … -p …` again. Choose **New Quick Action**, then **A saved
host**.

1. **Pick a host.** The page lists the hosts saved in the Connection Hub:
   favorites first, then the rest by name. Production hosts and favorites are
   marked. **Ask me each time** keeps the choice for when you use the shortcut, so
   one shortcut can open any saved host.
2. **Optionally add a command on the host**, such as `sudo systemctl status nginx`.
   Leave it empty to just log in.
3. **Name it and Save.** A new shortcut is named after its host, such as
   *Connect to web-01*; change it if you like.

Using the shortcut works like any other action: search for it and press Enter. The
`ssh` command appears on your prompt, and nothing connects until
you press Enter in the terminal yourself. A shortcut that asks for its host lists
your saved hosts first. For a host the Connection Hub marks as production, the exact
command is shown with the host's name (*SSH · web-01*) and asks for a second
confirmation, exactly as for a destructive action.

**Hosts live in one place.** A shortcut keeps only which host it opens, never the
host's name, address, user, port, jump hosts or key. The command is prepared by the
Connection Hub each time you use the shortcut, with the same options as its own
**Insert command**. Rename a host, change its address or port, or move it behind a
jump host in the Connection Hub and every shortcut to it follows, and so do the
port forwards saved with the host: they come before the destination, the command
on the host after it. Quick Actions never adds, edits or removes a host; to change
one, use the Connection Hub.

- A command on the host is passed to `ssh` as **one quoted word** for the shell you
  are in, so nothing in it is expanded on your computer; the remote shell reads it
  as you wrote it. Keep it to one line, start it with the command's name (a
  command that begins with `-` is refused, because `ssh` would read it as one of its
  own options), and keep passwords and tokens out of it.
- If the host was removed from the Connection Hub, the list says *host no longer
  saved*, the page says so, and using the shortcut explains how to fix it: open the
  shortcut in **Edit or delete actions** and choose **Host** to pick another.
- Only hosts you **saved** in the Connection Hub are offered. Hosts read from an SSH
  configuration file exist only while the file is scanned, so a shortcut to one
  would stop working at the next start.
- A host that signs in through an external credential source has no command that
  can be shown, so its shortcut says so and points you to the Connection Hub.
- Shortcuts appear only in your own terminals. They are hidden while the terminal
  is inside a remote (SSH) session, because your saved hosts and keys are on this
  computer, not on the machine you are connected to.
- A shortcut inserts or copies; it cannot run, hold blanks, or name a folder.
- Export leaves out shortcuts that name a saved host, because the identifier means
  nothing on another computer; a shortcut that asks for its host travels. The
  export page says how many were left out.

## SSH and interactive transitions

An SSH step uses **Wait for a new integrated shell (SSH)**. Set the following
step's shell to the remote shell. Automexia's SSH integration must publish the
remote scope and an empty prompt; an ordinary unintegrated SSH session cannot
authorize subsequent steps. Passwords, host-key checks and MFA stay interactive
in the terminal. Entering authentication input pauses subsequent automation.
Once the new shell is ready, open **Workflow progress** and explicitly **Resume**.
Unknown shells and missing metadata remain paused; screen text is never used to
guess that login succeeded.

The same rule applies to switching users or entering another shell: a new shell
must be integrated before a later step can run there. Workflow metadata is a
sequencing aid, not proof of a server's identity. SSH owns host verification and
authentication. Automexia does not upload credentials or install a remote helper
as a side effect of running a workflow.

## Pause, resume and cancel

Open **Quick Actions → Workflow progress** to see the current step and status.
**Pause** prevents further submissions; a command already delivered to the shell
continues. **Resume** requires the original terminal and a safe integrated
prompt. A submitted command is not repeated. A failed command must be corrected
by cancelling the run and reviewing an edited workflow; Resume does not skip it.
**Cancel remaining steps** leaves any active command under ordinary shell
control. Use the shell's normal interrupt mechanism if it must also stop.

Changing tabs or panes pauses the run. Returning does not resume automatically.
Runs are tied to their original terminal identity and are never transferred to
a replacement pane. Closing the terminal or restarting Automexia does not resume
an old run, even when the workspace itself is recovered.

## Fill an action from a table row

A typed action can be written to apply to the rows of a table, such as `kubectl`
pods or `docker ps` output, and to take its values from the row you choose
instead of asking you to type them.

**In the editor.** Make a command with blanks, for example
`kubectl logs {pod}`, and open **Fill from a table**. It lists each blank, and
for each you type the name of the table column whose cell fills it (empty means
you are asked each time). **Also require columns** names further columns the
table must have, and **Stop offering on tables** clears the columns. Editing the
command later keeps the columns for blanks that are still there and drops the
rest. The row is offered only for a command you wrote or imported that inserts or
copies.

**In a file.** The same thing can be written as a `table_row` section in a
portable file and imported with `automexia actions import`:

```toml
[actions.table_row]
requires = ["Ready"]
bindings = [
  { placeholder = "pod", column = "NAME" },
  { placeholder = "namespace", column = "NAMESPACE" },
]
```

- **`bindings`** name the table column whose cell fills each placeholder. One
  column may fill several placeholders. A placeholder with no binding is asked
  for as usual.
- **`requires`** lists further columns the table must have, to tell tables apart
  that share the bound ones. Every bound column is required already.
- Names ignore case and extra spaces. A table that repeats a needed name does
  not match, because the action cannot tell which cell you mean. Column order
  and extra columns do not matter, so `-o wide` keeps working.
- A cell that says there is no value (empty, `-`, `--`, `<none>`, `<unknown>`,
  `<nil>`, `n/a`) fills nothing. You are asked for that value as usual, and an
  empty answer uses the placeholder's default; the marker is never inserted as
  if it were an argument.

To use one, enter [table mode](table-output.md#table-mode) (**Ctrl+Shift+X**,
**Cmd+Shift+X** on macOS), move to a row and press **X**, or press **Enter** and
choose **Quick Actions for this row**. The list shows only the actions that apply
to that table. Choosing
one fills in the row's cells, asks for anything the row did not supply, and
shows the exact command, because its values come from the screen: choose **Insert
into terminal** or **Copy command**. A table needs a
header for this, and an action list opened this way belongs to the pane the
table came from.

The action must be a typed action that you wrote or imported, and it can only
**insert** or **copy**. It cannot run, start a workflow, project an alias, use a
secret reference, or ship in a built-in pack. Each cell is quoted for the shell
like any value you type, and a cell the shell cannot carry safely (control or
direction characters, a `%` in CMD, or more than 4,096 bytes) stops the review
rather than being changed. A fixed set of limits applies: 32 bound columns, 32
required columns and 128 bytes per column name.

The example above is also saved as a test fixture,
`tests/fixtures/command-productivity/cp2-quick-actions/table-row-pod-logs.toml`.

## Portable files and compatibility

**Import and export** in the Quick Actions list moves your own actions between
computers or keeps a backup. Both work on files on the computer Automexia runs on.

- **Export my actions** asks where to save a new file. It suggests
  `automexia-quick-actions.toml` in the terminal's folder when that is a folder on
  this computer; you can type any path, and `~/` means your home folder. It never
  overwrites an existing file. Built-in and session actions, actions with a fixed
  working folder, and shortcuts to a saved SSH host (which only mean something on
  their own machine), are left out, and the result says how many.
- **Import actions from a file** asks for the file, then shows what is in it before
  anything changes: how many actions, which ones (by name, with their risk, up to
  six and then a count), and which of those would replace one you already have. **Import**
  saves them; if some already exist, the only way forward is the plainly named
  **Replace and import**, and the highlight starts on the safe row. If your actions
  change in another window between the preview and the import, the import is refused
  and you preview again. A changed, oversized, non-text, linked or otherwise
  malformed file is refused with a one-line reason.

Imported actions are saved, never run: read each one before you use it, as with
any other. Files and paths stay on this computer; nothing is uploaded.

The existing `automexia actions import` and `automexia actions export` commands
handle the same portable files and offer overwrite and machine-path options; use
their `--help` for preview/apply and revision options.

The action document remains schema 1. Workflows add a `workflow` template with
its own `version = 1`, explicit ordered steps, and `mode = "run-workflow"`.
Existing insert/copy documents keep their behavior. Unknown workflow versions
are rejected. Older builds cannot read workflow variants: export/back up the
actions first and remove workflow entries before downgrading. Run progress and
prompt receipts are temporary, content-free state; they are never persisted.

Table row actions add an optional `table_row` section to the same schema 1
document. Documents without it are written exactly as before. Older builds
reject a document that has one and keep their last good copy, so before a
downgrade export the actions and remove the `table_row` sections.

SSH shortcuts add an `ssh-host` template to the same schema 1 document. It has an
optional `host` (the Connection Hub's opaque identifier; absent means ask each time)
and an optional `remote_command`. Documents without one are written exactly as
before. Older builds reject a document that has one and keep their last good copy,
so before a downgrade export the actions, remove the shortcuts (delete them in
**Edit or delete actions**, or remove the `[actions.template]` sections whose
`kind = "ssh-host"`), and import the rest.
