# Quick Actions and reviewed workflows

A **Quick Action** is a saved command you review before it reaches your
terminal. Nothing runs on its own: you choose an action, read the exact
command, and then insert it on your prompt (you press Enter) or copy it. A
**workflow** is an ordered list of up to 32 such commands that Automexia sends
one at a time after you approve it.

## Open Quick Actions

Press `Ctrl+Shift+O` (`Cmd+Shift+O` on macOS). You can also open the command
palette with `Ctrl+Shift+P` (`Cmd+Shift+P`) and choose **Quick Actions** under
**Tools**. Use the arrows or Tab to choose a row, Enter to open it, and Escape
to go back. Typing searches actions and management commands. All rows also
support pointer activation.

A fresh installation shows no actions yet. The list explains what to do next,
and **How Quick Actions work** opens a short in-app guide with the same ideas as
this page.

## Try it in two minutes

1. Open Quick Actions and choose **New Quick Action**.
2. Open **Name** and type a name. Open **Command** and type a command for your
   shell. Leave **Risk level** as it is unless the command only reads
   information.
3. Choose **Save** (`Ctrl/Cmd+S`). Saving never runs the command.
4. Back in the list, choose your action. Read the exact command, then choose
   **Insert without Enter**. The command appears on your prompt. Edit it if you
   like, then press Enter yourself.

## Start from a ready-made action

Choose **Browse starter actions** to see reviewed, ready-made commands grouped by
tool, such as Git, Docker, Kubernetes, Helm, Terraform and the major cloud
command-line tools. Open a tool, then an action, to read the exact command, any
value it will ask you for (for example a branch name) and its risk level. Choose
**Add to my Quick Actions** to save your own copy.

Adding a starter never runs it and does not check whether the tool is installed.
If the tool is missing, your shell says so when you run the inserted command.
Starters you add behave like any other saved action: they appear in the list,
can be disabled or deleted from **Manage saved actions**, and are copied before
editing. An action you already added is marked **Added**.

The same starters are available outside the app: `automexia packs list`,
`automexia packs show <pack>` and `automexia packs enable <pack> <action>`.

## Risk levels

Risk is a label you set so Automexia knows how carefully to ask.

| Level | Meaning | Extra confirmation |
| --- | --- | --- |
| Read-only | Only shows information | No |
| Mutating | Changes something; review before Enter | No |
| Destructive | Can delete or overwrite data | Yes, a second confirmation |
| Privileged | Needs elevated rights | Yes, a second confirmation |

New actions start as **Mutating**. The editor describes each level when you
change it.

## Where an action appears

An action is saved for one shell and appears only in terminals that use that
shell, because the same text can mean different things in PowerShell, CMD, Bash,
Zsh and Fish. If you saved an action and cannot see it, check that the current
terminal uses the same shell. When actions exist only for other shells, the list
says how many and where they appear. **Manage saved actions** always lists every
action, including disabled ones.

## Save a command

Choose **New Quick Action** (`Ctrl/Cmd+N` inside the action list). Enter a name,
the command text and its shell. Description is optional. The shell selector
keeps PowerShell, CMD, Bash, Zsh and Fish commands separate; the same text can
have different meanings in different shells.

Open a field with Enter. `Ctrl/Cmd+A` selects its value, typing or paste replaces
it, Enter accepts it and Escape cancels that field edit. `Ctrl/Cmd+S` saves the
draft. Saving never runs the command. Escape from the editor asks before
discarding changes.

Choose the saved action to review it. **Insert without Enter** puts its text in
the current terminal's input buffer; edit it or press Enter yourself. **Copy**
copies the reviewed command. Destructive and privileged actions require another
confirmation. Existing typed actions retain their exact arguments and shell
quoting; their public parameters are requested before review. Secret parameters
remain unavailable in this interface.

**Manage saved actions** provides editing, duplication, enable/disable and
confirmed deletion. Built-in actions are copied before editing. Changes are
saved to the existing `actions/actions.toml` store under the configuration
directory. The terminal does not write a separate action preference database.
If another window changes that store, the save fails without overwriting it.
Your draft remains open: choose **Duplicate** to preserve it as a separate
action, or discard it and reopen the saved version.

### If a saved action is missing

- The action is saved for another shell. Open **Manage saved actions** to see its
  shell, or switch to a terminal that uses it.
- The action is disabled. Turn **Enabled** on in its editor.
- The search text does not match. Clear the search box.
- Another window saved a conflicting change. Your draft stays open; use
  **Duplicate** to keep it.

## Build a workflow

Choose **New workflow** (`Ctrl/Cmd+Shift+N` inside Quick Actions). Name it and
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
shell change, keyboard input or pasted input pauses further steps. No command
is retried automatically. Stock CMD does not supply the verified command
identity/status required by automatic workflows; use ordinary insert-only
Quick Actions there. Missing or disabled integration also prevents automatic
submission.

For example, a local PowerShell workflow can run `git status --short`, then
`git diff --stat`, with **successful completion** for both. A shell-appropriate
workflow may change directory in one step and run a tool in the next; the
existing shell owns that directory change. Actions with a separate fixed-CWD
policy are shown as unavailable rather than silently ignoring that policy.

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
instead of asking you to type them. Add a `table_row` section to the action in
a portable file and import it with `automexia actions import`:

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

To use one, open the [focused table viewer](table-output.md) (**Ctrl+Shift+P →
Tools → View Table Output**), move to a row and press **Enter**, or choose **Row
actions**. The list shows only the actions that apply to that table. Choosing
one fills in the row's cells, asks for anything the row did not supply, and
opens the usual review: **Insert without Enter** or **Copy**. A table needs a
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

The existing `automexia actions import` and `automexia actions export` commands
handle portable files; use their `--help` for preview/apply and revision options.
Import does not run an action. Review any imported command before Run.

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
