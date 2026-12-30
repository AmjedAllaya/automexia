# Agent workspace

Automexia can follow the AI coding agents that run in your panes. It supports
Claude Code, Codex, Qwen Code and GitHub Copilot CLI (see
[which agents do what](#which-agents-do-what)). For each agent pane it shows
whether the agent is working, waiting for you, finished or failed. When an agent wants to run
something risky, you approve or deny it in one place instead of hunting for the
right pane. A rule file can answer common cases for you, and an append-only
audit log records what each agent ran.

Approvals appear as [cards inside the window](#approvals-in-the-window), and a
[board](#the-board) in a terminal pane (`automexia agent board`) lists every agent
pane in one place. The agents' own approval prompts keep working exactly as
before whenever Automexia is not involved.

## What it is and is not

- It is a guardrail and a record. Rules reduce the number of prompts and block
  mistakes. They are not a sandbox: a determined program can phrase a command
  in ways no rule anticipates. Keep the agent's own sandbox and permission
  modes as your real boundary.
- It only sees agents that report through hooks. An agent started in a mode that
  skips its permission system (for example, Claude Code's bypass mode) never
  asks, so there is nothing to approve and nothing for Automexia to block.
- It never edits an agent's settings unless you run `automexia agent setup` or
  `automexia agent hooks install`, and `hooks uninstall` removes exactly what
  they added.

## Turn it on

1. Turn the agent workspace extension on, then open a new pane. Panes that
   were already open keep their old environment. Do either of these:

   - Open the command palette, choose Extensions, and turn on Agent workspace.
   - Or add this to your Automexia configuration:

     ```toml
     [agents]
     enabled = true
     ```

   Your choice in Extensions wins over the file. Until you use that switch,
   the file decides, so a configuration written earlier keeps working.

2. Connect your agents. The quickest way is one guided command:

   ```text
   automexia agent setup
   ```

   It looks for the supported agents on your `PATH`, lists exactly what it
   would change (the hooks it would add to each agent's settings file, and a
   starter rule file if you have none), and asks before it writes anything.
   `--dry-run` only shows the list. `--yes` applies without asking, which is what
   a script needs, and `--no-rules` skips the rule file. Run it again at any
   time: it changes nothing that is already in place. For an agent that lives
   somewhere else, such as inside WSL, name it and its settings file:
   `automexia agent setup --agent claude-code --settings-file <FILE> --shell posix`.

   The same steps are available one at a time, which is what `setup` runs. This
   keeps a backup of the original settings file next to it
   (`<name>.automexia-backup`) and changes nothing else in it.

   ```text
   automexia agent hooks preview --agent claude-code
   automexia agent hooks install --agent claude-code
   automexia agent hooks install --agent codex
   automexia agent hooks install --agent qwen-code
   automexia agent hooks install --agent copilot
   ```

   Restart running sessions to load the hooks. Codex asks you to review new
   hooks before it runs them: start Codex and run `/hooks` to trust them.

3. Optionally write a starter rule file, check it, and edit it:

   ```text
   automexia agent rules init
   automexia agent rules check
   ```

4. Start your agent in any pane that Automexia opened after step 1.
   Approvals appear as cards in the window. To see every agent in one place, or
   to work from the keyboard of a pane, also open the board and leave it running:

   ```text
   automexia agent board
   ```

## Approvals in the window

While Automexia is open and the workspace is on, a request that needs your
answer appears as a card at the top right of the window. Nothing else has to
run. The card shows which agent asks, the folder it works in and what it wants:
the whole command with its line breaks, the plan, or the files. A high-risk
command and a plan carry a warning. Secrets are hidden as on the board.

- **Allow** or **Deny** answers the request. A card that has just appeared
  ignores clicks and `Enter` for a moment, so a press that was already on its
  way cannot answer it, and a button acts when you release it.
- **Show pane** takes you to the pane that asks, without answering.
- **Later** shrinks the cards to a small "1 approval waiting" button and keeps
  them waiting. A new request opens in full again.

Typing keeps going to the terminal until you ask for the card: press
`Ctrl+Shift+Y` (`Cmd+Shift+Y` on macOS) or choose **Answer a waiting approval**
in the command palette. The keyboard starts on **Later**. `Tab` and the arrow
keys choose a button, `Enter` presses it, `Page Up`, `Page Down`, `Up` and
`Down` scroll a long command, and `Escape` returns to the terminal. A screen
reader announces the card.

The rule file, the timeout and the audit log work exactly as with the board. A
request nobody answers in time goes back to the agent's own prompt. A command
longer than 16 KiB is cut and the card says so; check it in the agent's pane
before you answer. A window too small to show the command offers only the small
button, so make the window larger or answer in the agent's pane.

Only one place answers at a time. While `automexia agent board` runs, requests
appear there and not in the window; quitting the board brings the cards back. A
request that was already waiting in the window when the board started goes back
to the agent's own prompt. With several Automexia windows, a card appears in the
window that holds the asking pane.

To answer only on the board or in the agent, turn the cards off:

```toml
[agents]
cards = false
```

## Which agents do what

| Agent | Command | Approve and deny on cards | Waiting for you | Finished and failed | Earlier sessions and tokens |
|---|---|---|---|---|---|
| Claude Code | `claude-code` | Yes, plans too | Yes | Both | Yes |
| Codex | `codex` | Yes | For approvals only | Finished only | Yes |
| Qwen Code | `qwen-code` | Yes, plans too | Yes | Both | Not yet |
| GitHub Copilot CLI | `copilot` | Yes | Yes | Finished only | Not yet |

Checkpoints and deny rules work for all four.

- Your rule file uses Claude Code's tool names (`Bash`, `Edit`, `Write`,
  `Read`) for every agent. Qwen Code's own names are read as those.
- Copilot CLI asks Automexia before it looks at its own allow rules. A call you
  already allowed in Copilot can therefore still raise a card. Add an `allow`
  rule in Automexia for it, or set `default = "defer"` so that only your `ask`
  rules raise cards and Copilot handles the rest.
- Copilot keeps Automexia's hooks in a file of their own,
  `hooks/automexia.json` in `~/.copilot` or in the folder `COPILOT_HOME` names.
  Qwen Code's are added to `settings.json` in `~/.qwen` or in `QWEN_HOME`.

## The board

The board lists every agent pane with its state and how long ago it changed,
then the approvals that wait for you:

```text
Automexia agents · 2 panes · 1 waiting for you
────────────────────────────────────────────────────────────────────────
! waiting for you  Claude Code   1f2e9a-3        4s ago  /work/app
  working          Codex         1f2e9a-5       12s ago  /work/tools

Approvals waiting

  #7  elevated risk  ·  Claude Code · pane 1f2e9a-3 · Bash  (answers in 1m 53s)
      $ git push origin main
      in /work/app
      why: publishes commits
      rule: ask-publish
```

Type `a` to approve or `d` to deny the card that is waiting. When several wait,
add the number, for example `a 7`. Words after `d` are sent to the agent as the
reason, such as `d 7 add a test first`. Press Enter to refresh, `?` for help and
`q` to quit. A card that nobody answers expires after the timeout in your rule file,
and the agent then asks in its own prompt, so an unattended board never leaves
an agent stuck. Quitting the board with `q` hands any waiting question back to
the agent the same way.

`automexia agent status` prints the same view once, and `--json` prints it in a
machine-readable form.

### Plans

When Claude Code finishes planning and asks to start, the card shows its plan,
so you can fix the plan before any code is written:

```text
  #3  elevated risk  ·  Claude Code · pane 1f2e9a-3 · proposes a plan  (answers in 1m 53s)
      │ 1. Wrap fetch_price in three attempts.
      │ 2. Treat a 4xx answer as final.
      │ … 6 more line(s): v 3 shows all
      why: approving starts the work in this plan
```

`v` shows the whole plan and `v` goes back. `a` approves it, and
`d 3 keep the README for later` sends it back with that note, so the agent
revises it. The board does not redraw while you read, so your terminal's
scrolling stays where you put it. A plan is always shown to you: an allow rule,
even one for every tool, does not approve it, while a deny rule still blocks it.
Values assigned to secrets and passwords in addresses are hidden.

### Two agents on one file

When two panes' agents change the same file, the board says which file and who,
so you can stop one before its work overwrites the other's:

```text
! More than one agent is changing the same file:
    /home/me/shop/src/prices.py
      Claude Code 1f2e9a-3, Codex 1f2e9a-5
```

It follows the agents' file editing tools, from the start of each session until
it ends. Files that a shell command changes are not seen. To keep agents apart,
give each task [a worktree of its own](#one-worktree-per-agent-task).

### Being told when a card waits

You do not have to watch the board. When a card starts to wait, the board

- puts the number of waiting cards in the window title, such as
  `● 2 waiting · Automexia agents`, and resets it when none wait;
- rings the terminal bell (audible only if `bell.audio` is on); and
- asks for a desktop notification, such as "Claude Code asks to run Bash".

Automexia shows a requested notification only while its window is in the
background, and raises at most three in five seconds (Settings > Terminal >
Program notifications turns them off; see ADR 0111). A card is announced once.
For a plan it says that the agent proposes one. The notification names the agent
and the tool only, never the command, a path
or a directory, because it can appear on a locked screen. Start the board with
`--no-alerts` to silence all three, or when it writes to something other than a
terminal, in which case it already stays plain text.

A comfortable layout is the agent in one pane and the board in a narrow split
beside it: the board stays visible, and the title and notification cover the
moments you look away.

While requests are flowing the board looks for new ones every few milliseconds, and
it relaxes to twenty times a second two seconds after the last activity. A rule that
allows or denies a call is therefore answered in a few milliseconds during a burst of
tool calls and within about a twentieth of a second after a quiet period.

Text on a card comes from the agent, so Automexia strips control characters and
direction overrides before printing it, and it removes secrets such as tokens
and passwords from commands before they reach a card or the audit log.

## Rule file reference

The rule file is `agents/rules.toml` in your Automexia configuration directory.
`automexia agent rules path` prints its location. The board checks the file
every few seconds. If an edit is invalid, the board keeps the rules it had and
shows the error at its foot; run `automexia agent rules check` to see it.

```toml
version = 1                 # required; this build reads version 1
default = "ask"             # ask, defer or deny: used when no rule decides
approval-timeout-secs = 120 # 5 to 540
on-timeout = "defer"        # defer or deny

[[rule]]
id = "read-only-git"        # optional; shown on cards and in the audit log
action = "allow"            # allow, deny or ask
tool = "Bash"               # one pattern or a list; * and ? work
command = ["git status", "git diff"]

[[rule]]
action = "deny"
tool = ["Edit", "Write", "apply_patch"]
path = ["**/.ssh/**"]       # glob patterns on normalized paths
reason = "Credentials are off limits."
```

How rules combine:

- Precedence is deny, then ask, then allow, then `default`, whatever the order
  of the file.
- `deny` and `ask` command rules match their words wherever they appear in a
  command, including inside `bash -c`, `sudo`, `env` and similar wrappers.
- `allow` command rules must match the start of every part of a command joined
  by `;`, `&&`, `||` or `|`, and never apply to commands that use substitution
  (`$(...)`, backticks), redirection to files, here-documents, subshells or
  leading variable assignments. Those fall through to `ask`.
- A rule without `tool` applies to every tool. A rule with `tool` alone covers
  every use of that tool.
- Limits: 256 KiB per file, 512 rules, 64 entries per list.

## Audit log

Every request an agent makes, every decision and who made it (a rule, you, a
timeout) is appended to a log that chains records with SHA-256 hashes, so a
changed, removed or reordered record is detected:

```text
automexia agent audit verify
automexia agent audit path
automexia agent audit export --out evidence.jsonl
```

The log rotates at 32 MiB and keeps 16 files. A second board cannot write to
the same log: a board holds a lock on the empty `audit.jsonl.lock` file beside it,
so you can verify and export the log while a board runs.
`automexia agent audit path` prints where it lives: the XDG state
directory on Linux, the per-user application folder on Windows and macOS, or
`agents/audit` inside `AUTOMEXIA_CONFIG_HOME` when that is set. Verification detects accidental damage
and edits to part of the log. Someone who can rewrite every file consistently
can still do so, so keep the log somewhere only you can write if you need more.
Pass `--no-audit` to the board to run a session without one.

Starting the board does not re-read the whole log. A stopped board leaves a small
`audit.jsonl.checkpoint` file beside the log that says how far the log was verified. The
next start checks everything added since then and the last 256 KiB before that point, and
skips the older middle. A missing, outdated or unreadable checkpoint, a log that got
shorter, or a log with the same length but a different modification time is read in full,
exactly as before. An edit to an old record that keeps both the length and the time is the
one change a start does not look at, so run `automexia agent audit verify` when you need
the whole log checked; it always reads everything. Delete the checkpoint file at any time;
the next start rebuilds it.

## Export the audit log

`automexia agent audit export` hands the log to other tools. It checks the
whole chain first, writes nothing if the log was changed, and then writes the
records in order, oldest first, across the rotated files.

```text
automexia agent audit export --out evidence.jsonl
automexia agent audit export --format csv --since 2026-12-01 --decision deny
automexia agent audit export --agent codex --until 2026-12-08T00:00:00Z
```

- **JSON lines** (the default) are the log's own lines, byte for byte. The
  receiver can run `automexia agent audit verify --path evidence.jsonl` on them
  again, as long as the export has no filters.
- **CSV** has one flat row per record for a spreadsheet. A cell that begins with
  `=`, `+`, `-` or `@` gets a leading apostrophe so a spreadsheet does not run
  it as a formula; use JSON lines when you need the exact text.
- `--since` and `--until` take `YYYY-MM-DD`, a full time such as
  `2026-12-08T10:30:00+02:00`, or unix milliseconds as the log stores them.
  `--since` includes the time, `--until` does not.
- `--agent`, `--decision`, `--event` and `--pane` keep matching records. A
  filtered export is a selection, so it cannot be verified as a chain; the
  summary printed afterwards says so.
- Without `--out` the records go to standard output and the summary to the
  error stream, so `automexia agent audit export | gzip > log.gz` works. A file
  is written privately and never replaces an existing one without `--force`.
- `--no-verify` is for looking at a log that no longer verifies. The summary
  then says the log was not verified; do not treat that output as evidence.

## Check the setup with the doctor

When nothing seems to happen, run the doctor from a pane Automexia opened:

```text
automexia agent doctor
```

It reports, in words, whether the workspace is on, a board is running, the
folder hooks write to is usable, each agent is installed and connected, the
rule file is valid, a managed policy is trusted, the audit log verifies and Git
is available. Each finding is `ok`, `note`, `warning` or `FAILED`, and each
warning or failure says what to run. A machine without an agent, without Git or
with the workspace turned off gets notes, not failures. The command exits with
an error only when something is broken, so scripts can use it, and `--json`
prints the same report for tools.

## Send a failed command to an agent

A command failed in one pane and your agent works in another. Open
**Last-command actions** (`Ctrl+Shift+F8`, or from the command palette) and
choose **Send to agent**. Automexia pastes the command, its exit status, its
folder and the end of its output into the agent's prompt and switches to that
pane. Nothing is sent until you press Enter, so you can add what you want done.

It goes straight to the agent when exactly one other pane of the window has an
agent that reported itself through its hooks and is still running. Otherwise the
text is copied, for you to paste where you want it. The command needs shell
integration; see [Last-command actions](commands-and-shell.md#last-command-actions).

## Checkpoints

Before an agent works on a prompt, Automexia saves a copy of the project's files.
If the result is not what you wanted, you can look at what changed and put the
files back, including changes the agent made with shell commands.

```text
automexia agent checkpoint list             # newest first, with the prompt
automexia agent checkpoint show 2           # what restoring number 2 would do
automexia agent checkpoint restore 2 --yes  # do it
```

`restore` without `--yes` only shows the changes. Before it changes anything it
saves what is there now, so `automexia agent checkpoint restore 1 --yes` undoes
it. Use `--repo <DIR>` to work in another folder.

It is on whenever the agent workspace is, for every supported agent in panes
opened by Automexia, and needs no board. To turn it off, add
`checkpoints = false` under `[agents]` and open a new pane. An agent waits for
the copy before it starts, usually well under a second; after ten seconds it
goes on without one.

What a checkpoint holds, and what it does not:

- Every file Git tracks, and every new file that is not ignored.
- Not files your `.gitignore` excludes.
- Not new files that look like secrets (`.env`, private keys, credential files),
  new files over 10 MiB, or any new files when there are more than 5,000 of
  them or they pass 100 MiB together.
- Not the contents of submodules or of repositories inside the project.
- Not commits or what you have staged. Restoring changes files only, so a commit
  the agent made stays.
- A file that has changed since, but has no copy now (it became ignored, or Git
  was told to assume it unchanged), is left as it is and named.

Checkpoints are Git commits under `refs/automexia/checkpoints/` in the
repository, apart from your branches. Each worktree keeps its newest 50, and
those of a removed worktree go after 14 days. Nothing sends them anywhere by
default, but as with stashes, `git log --all` lists them
(`git log --exclude='refs/automexia/*' --all` does not) and
`git push --mirror` would send them. To delete them all:

```text
git for-each-ref --format="delete %(refname)" refs/automexia/ | git update-ref --stdin
```

For an agent running inside WSL, Automexia on Windows runs Git inside that
distribution, which therefore needs Git.

## Earlier sessions

Claude Code and Codex each keep a file for every session. Automexia reads these
two, also for sessions that ran outside Automexia:

```
automexia agent history
automexia agent history --here
automexia agent history 8d3030e0
```

The list shows the newest sessions of both agents with their first prompt, and
`--here` keeps those that worked in the current folder or below it. Give the
end of a session's id to see its task and plan, the files it changed, the
commands it ran and whether each worked, its last message, its tokens and the
command that continues it.

A session page shows what the session file records. Files that a command changed
on its own, such as by a formatter, are not listed for Claude Code.

## Token use and limits

```
automexia agent usage
```

This adds up the tokens in the sessions saved on this computer over the last 24
hours and 7 days, split into tokens read for the first time, read again from the
service's cache, and written. It is not a bill, and use on other computers or on
the web is not included.

Codex also saves the limits of your account, so the command shows how much of
each was used when a session last reported it. Claude Code does not save them;
type `/usage` in it.

Both commands only read, at the moment you ask: nothing is copied, stored or
sent. They work whether or not the agent workspace is on. The agents' folders
are `~/.claude` and `~/.codex`, or those named by `CLAUDE_CONFIG_DIR` and
`CODEX_HOME`. A session in another system, such as inside WSL, is read by
running the command there.

## Reusing instructions, and approving from your phone

Keep the instructions you give often as
[Quick Actions](quick-actions.md#instructions-you-use-again). To answer an
agent while you are away, see
[Approve from your phone](phone-approvals.md).

## One worktree per agent task

Two agents in one checkout overwrite each other. A Git worktree gives each task
its own folder and branch while sharing the repository's history:

```text
automexia agent worktree add fix-login          # new folder and branch automexia/fix-login
automexia agent worktree add try-it --base main  # start from a specific branch or commit
automexia agent worktree list --status           # which ones have uncommitted changes
automexia agent worktree remove fix-login        # refuses if there is unsaved work
```

The folder is `<repository>.worktrees/<name>` next to the repository, unless
you pass `--path`. Open a pane there and start the agent in it. Each result is a
branch you can review and merge like any other.

- Names use letters, digits, `.`, `_` and `-`, up to 48 characters, and cannot
  be a name Windows reserves. The branch prefix defaults to `automexia/`
  (`--branch-prefix` changes it); `list` shows only worktrees with that prefix
  unless you pass `--all`.
- `remove` keeps uncommitted work and unmerged commits. `--force` discards
  them; `--delete-branch` also deletes the branch. The main checkout is never
  removed.
- Git must be installed. Without it these commands say so; nothing else in
  Automexia depends on it.

## Managed policy for teams

A company can require rules that a person cannot loosen. An administrator signs
a rule file, deploys it to a folder only administrators can write, and Automexia
layers it over each person's own rules. The most restrictive answer wins: a
managed `deny` or `ask` cannot be overridden by a person's `allow`.

**For an administrator.** Make a key once, keep its secret file private, then
sign each version of the policy:

```text
automexia agent policy keygen --out-dir ./keys --name acme
automexia agent policy sign --policy company-rules.toml --key ./keys/acme.key --out-dir ./dist
```

`company-rules.toml` is an ordinary rule file; check it first with
`automexia agent rules check --path company-rules.toml`. `sign` writes
`policy.toml`, `manifest.json` and `trusted-keys.toml` into `./dist`. Copy those
three files to the managed folder on each machine (`automexia agent policy
path` prints it) with administrator-only write access. Add
`--user-allow-rules ignore` to make the signed policy the only source of `allow`
rules. To rotate keys, list both public keys in `trusted-keys.toml`, then
re-sign with the new key.

**For everyone.** Nothing to configure. The board reads the managed folder at
the start and whenever its files change, and its footer says what is in force.
`automexia agent policy verify` checks the folder the way the board does, and
`automexia agent doctor` includes it.

- If the folder has no policy, nothing changes.
- If it has one that cannot be verified (edited after signing, signed by a key
  this machine does not trust, a missing file), Automexia does not trust it and
  does not fall back to your rules as written: **every call asks**, and your
  deny rules still apply, until an administrator fixes it.
- A signature cannot protect a folder that you control. On Linux and macOS the
  board labels the policy "advisory" unless the folder and its files are owned
  by root and not writable by anyone else. On Windows permissions are not
  inspected; the folder must be writable only by administrators.
- A person with write access to the folder can also put back an older signed
  policy; there is no expiry. Rules are a guardrail, not a sandbox, signed or
  not.

## Windows and WSL

Hooks reach the board through files in the spool directory, not through a
network port, so an agent in WSL can talk to Automexia on Windows. Automexia
adds the spool path and the hook launcher to `WSLENV` so the paths convert.
Installing hooks for an agent inside WSL from the Windows side needs the file
path and shell named explicitly, for example from the WSL shell:

```text
"$AUTOMEXIA_CLI" agent hooks install --agent claude-code \
  --settings-file "$(wslpath -w ~/.claude/settings.json)" --shell posix
```

On Windows the hook uses the console launcher `amx.exe` when it is installed
beside Automexia, because the desktop program does not always keep the pipes
an agent gives it. The launcher answers the hook itself, so a hook does not
start the desktop program at all. If hooks seem to do nothing, set `AUTOMEXIA_AGENT_DEBUG=1`
in the agent's environment; the hook then explains on its error stream why it
stayed silent.

## What each agent reports

Claude Code reports session start and end, each prompt, tool calls, permission
requests, a finished or failed turn, an interrupted turn, and the notifications
that ask for you (a permission prompt, an idle prompt, a question from a tool).
Codex reports session start and end, each prompt, tool calls, permission
requests, a finished turn and an interrupted turn. Codex has no hook for a
failed turn or for a question, so a Codex pane shows `waiting for you` only for
approvals the board holds and never shows `failed`.

When you interrupt a turn the pane goes back to `idle`, and any card of that
turn is withdrawn: it disappears from the board and the agent is not left
waiting for an answer nobody will read. A card is withdrawn the same way when
a turn finishes, fails or the session ends.

Automexia sometimes starts to listen to more events. `automexia agent doctor`
names the hooks that are missing; run `automexia agent hooks install` again to
add them. It replaces Automexia's own entries and leaves yours alone. Codex asks
you to trust the changed hooks again.

## If something does not work

| Symptom | Check |
|---|---|
| Nothing seems connected | Run `automexia agent doctor` from a pane Automexia opened; it names what is missing and the command to fix it. |
| Every call asks, even ones your rules allow | A managed policy is present but cannot be trusted. `automexia agent policy verify` says why; ask your administrator to sign it again. |
| The board shows no panes | Is the agent workspace turned on (Extensions in the command palette, or `[agents] enabled = true`), and was the pane opened afterwards? Did `hooks install` run, and did you restart the agent (and trust the hooks in Codex)? |
| A pane stays `working` after you pressed Esc in the agent | The hooks were installed before interrupts were reported. Run `automexia agent doctor`, then `automexia agent hooks install` for that agent, and restart it. |
| An agent asks in its own prompt as before | That is the safe default: no window card or board was there to answer (Automexia closed, or `cards = false` with no board), the question timed out, or a rule said `defer`. |
| `another board is already running` | One board serves one machine. Close the other, or wait ten seconds if it stopped. |
| `the audit log ... cannot be opened` | The log failed verification or is in use. Move it aside, or start the board with `--no-audit`. |
| Every call is blocked when no board runs | `[agents] on-error = "deny"` is set. Use `"defer"` unless you want that. |

To remove everything: `automexia agent hooks uninstall --agent <agent>`, then
turn the agent workspace off in Extensions (or set `[agents] enabled = false`). Delete the audit log and rule file yourself if
you no longer want them.
