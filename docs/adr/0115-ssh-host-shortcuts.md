# ADR 0115: SSH shortcuts on Quick Actions

- Status: Accepted and implemented: the schema, validation, expansion, the host
  directory, the editor, the review and the manager page.
- Scope: A Quick Action that opens a host saved in the Connection Hub, and how it
  reads that host

## Decision

A Quick Action may use an `ssh-host` template. It names a host saved in the
Connection Hub (the SSH manager) by the Hub's own opaque identifier, and may carry
one command to run there. Using it reviews and inserts, or copies, one `ssh`
command exactly like any other Quick Action.

```toml
[actions.template]
kind = "ssh-host"
host = "saved-profile-3f9a6c0be0a1d5c4"   # absent: ask which host each time
remote_command = "sudo systemctl status nginx"   # absent: just log in
```

The template adds no new way to connect, and no second place for hosts:

- **The Hub owns hosts.** A shortcut stores an identifier and a command, never a
  host name, address, user, port, jump host, identity or key. The command that
  opens the host is prepared by the Hub at the moment of use, through the same
  `prepare_direct_openssh` preparation behind the Hub's own **Insert command**, so
  the two cannot disagree about how a host is reached. A change made in the Hub
  reaches every shortcut without touching any of them.
- **Quick Actions only reads.** The host directory (`SshHosts`) lists saved hosts,
  finds one, and prepares its command. It adds, changes and removes nothing, opens
  no connection and does no I/O: it reads the in-memory catalog the Hub already
  holds, so it is safe on the interface thread. The only edit in Hub code is a
  read accessor for its runtime handle.
- **Saved hosts only.** Hosts read from an SSH configuration file exist only while
  the file is scanned, so a shortcut to one would break at the next start. Only
  saved and imported profiles are offered and resolved.
- **Insert or copy, never run.** Execution must be `insert` or `copy`. Nothing adds
  Enter (ADR 0015). The review shows the whole exact command and names the host.
- **The user's own text.** Only `user` and `imported` provenance, in the
  global-user or shell-user scope, may use the template. Built-in packs, provider
  actions, workspace tasks and session actions may not, so content that a
  repository or a remote can publish cannot reach a person's hosts.
- **Nothing else to expand.** A shortcut has no blanks, alias, table row or fixed
  folder. `expand_for_shell` refuses it with a typed error; only `expand_ssh_host`,
  which is given the Hub's prepared command, builds one.
- **One quoted word.** The command on the host is appended to the Hub's command as
  one word quoted for the local shell (the existing `quote_argument` rules, so CMD
  refuses what it cannot quote and PowerShell refuses typographic quotes). The
  local shell therefore expands nothing in it, and the remote shell reads it as
  written. Control, line-break and bidirectional characters are refused when the
  shortcut is saved and again when it is used. The Hub's command must start with
  `ssh ` and hold no control character, or nothing is built.
- **Never an ssh option.** `ssh` keeps parsing options after the destination, so a
  command on the host that begins with `-` (for example `-oProxyCommand=...`) would
  be one of ssh's own options and run on this computer, and quoting cannot prevent
  it because `ssh` sees the argument after the shell has removed the quotes. A
  command that starts with `-` is therefore refused when the shortcut is saved,
  imported or loaded and again when the command is built. A leading blank or a dash
  anywhere else is an ordinary command.
- **Production asks twice.** A host the Hub marks as production adds the same
  second confirmation as a destructive action, whatever the shortcut's own risk.
- **Re-read before insert.** The reviewed command and production mark are kept; if
  the host changed or went away between the review and the press, the review is
  shown again with the new command, or with why there is none, so the command
  inserted is always the command read.
- **Missing is a state, not an error.** A shortcut whose host was removed stays in
  the list, says *host no longer saved*, and explains how to pick another. A Hub
  that has not finished loading is reported as not loaded yet, never as removed.
  A host that signs in through an external credential source has no command to
  show and says so.
- **Local only.** Shortcuts are hidden while the terminal is inside a remote
  integrated session: the saved hosts and their keys are on this computer.
- **Bounded.** The host chooser lists at most 100 hosts (favorites first) and says
  how many were left out; the host identifier is 1–128 plain characters; the
  command on the host is one line within the existing string bound; the expanded
  command is within the existing expansion bound.

## Where it is edited

The editor offers **Connect to a saved host** on the new-action page. It opens a
chooser fed by the host directory, then a Host row (change it any time), a
Command-on-the-host row and the usual name, risk and shell rows. The manager page
shows the host's name, *Asked each time*, or *No longer saved*. Neither page can
add or edit a host; when none is saved, they say where to save one.

## Why not the alternatives

- *Copy the host into the action.* Two places for the same host drift apart and
  put an address and a login into a file people share. The Hub already owns them.
- *Let Quick Actions add hosts.* A second editor for the same records is the
  confusion this avoids.
- *A `typed-argv` action with `ssh` and a host argument.* It would store the
  address, and a changed address in the Hub would not reach it.
- *Store the Hub's command.* It would freeze options that the Hub updates for
  security and compatibility.
- *Run the connection.* Connecting needs host-key and credential prompts the
  person must see; the Hub's own launch is behind its activation gate. Inserting
  the command without Enter keeps the person in control.

## Compatibility and rollback

The document stays schema 1, as ADR 0091 and ADR 0110 did. The new template is a
new variant and its keys are optional and skipped when absent, so a document
without a shortcut is written byte for byte as before and every existing document
loads unchanged. Unknown keys inside the template are refused, not ignored.

An older build rejects a document that holds the new template (schema 1 documents
refuse unknown variants) and keeps its last known good copy. To downgrade, export
the actions, remove the SSH shortcuts, and import the rest. Export leaves out
shortcuts that name a saved host (the identifier means nothing on another
computer) unless machine-specific actions are requested; shortcuts that ask for
their host travel. The identifier format is owned by the Hub; if the Hub changes
it, shortcuts report *no longer saved* and are re-picked in the editor, and no data
is lost.
