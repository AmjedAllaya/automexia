# Agent workspace

Automexia can follow the AI coding agents that run in your panes. It supports
Claude Code and Codex. For each agent pane it shows whether the agent is
working, waiting for you, finished or failed. When an agent wants to run
something risky, you approve or deny it in one place instead of hunting for the
right pane. A rule file can answer common cases for you, and an append-only
audit log records what each agent ran.

This is the first version. It runs in a terminal pane (`automexia agent board`)
and does not draw cards inside the window yet. The agents' own approval prompts
keep working exactly as before whenever Automexia is not involved.

## What it is and is not

- It is a guardrail and a record. Rules reduce the number of prompts and block
  mistakes. They are not a sandbox: a determined program can phrase a command
  in ways no rule anticipates. Keep the agent's own sandbox and permission
  modes as your real boundary.
- It only sees agents that report through hooks. An agent started in a mode that
  skips its permission system (for example, Claude Code's bypass mode) never
  asks, so there is nothing to approve and nothing for Automexia to block.
- It never edits an agent's settings unless you run `automexia agent hooks
  install`, and `uninstall` removes exactly what `install` added.

## Turn it on

1. Add this to your Automexia configuration, then open a new pane. Panes that
   were already open keep their old environment.

   ```toml
   [agents]
   enabled = true
   ```

2. Connect each agent. This keeps a backup of the original settings file next
   to it (`<name>.automexia-backup`) and changes nothing else in it.

   ```text
   automexia agent hooks preview --agent claude-code
   automexia agent hooks install --agent claude-code
   automexia agent hooks install --agent codex
   ```

   Restart running Claude Code sessions to load the hooks. Codex asks you to
   review new hooks before it runs them: start Codex and run `/hooks` to trust
   them.

3. Optionally write a starter rule file, check it, and edit it:

   ```text
   automexia agent rules init
   automexia agent rules check
   ```

4. Open the board in a pane of its own and leave it running:

   ```text
   automexia agent board
   ```

5. Start Claude Code or Codex in any pane that Automexia opened after step 1.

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
add the number, for example `a 7`. Press Enter to refresh, `?` for help and `q`
to quit. A card that nobody answers expires after the timeout in your rule file,
and the agent then asks in its own prompt, so an unattended board never leaves
an agent stuck. Quitting the board with `q` hands any waiting question back to
the agent the same way.

`automexia agent status` prints the same view once, and `--json` prints it in a
machine-readable form.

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
```

The log rotates at 32 MiB and keeps 16 files. A second board cannot write to
the same log. `automexia agent audit path` prints where it lives: the XDG state
directory on Linux, the per-user application folder on Windows and macOS, or
`agents/audit` inside `AUTOMEXIA_CONFIG_HOME` when that is set. Verification detects accidental damage
and edits to part of the log. Someone who can rewrite every file consistently
can still do so, so keep the log somewhere only you can write if you need more.
Pass `--no-audit` to the board to run a session without one.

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
an agent gives it. If hooks seem to do nothing, set `AUTOMEXIA_AGENT_DEBUG=1`
in the agent's environment; the hook then explains on its error stream why it
stayed silent.

## If something does not work

| Symptom | Check |
|---|---|
| The board shows no panes | Is `[agents] enabled = true` set, and was the pane opened afterwards? Did `hooks install` run, and did you restart the agent (and trust the hooks in Codex)? |
| An agent asks in its own prompt as before | That is the safe default: the board is not running, the question timed out, or a rule said `defer`. |
| `another board is already running` | One board serves one machine. Close the other, or wait ten seconds if it stopped. |
| `the audit log ... cannot be opened` | The log failed verification or is in use. Move it aside, or start the board with `--no-audit`. |
| Every call is blocked when no board runs | `[agents] on-error = "deny"` is set. Use `"defer"` unless you want that. |

To remove everything: `automexia agent hooks uninstall --agent <agent>`, then
set `[agents] enabled = false`. Delete the audit log and rule file yourself if
you no longer want them.
