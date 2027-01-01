# Remote connections

Automexia supports ordinary command-line remote work through the system
OpenSSH client and other tools run in the user's real shell.

## Use system OpenSSH

Type normal commands such as `ssh`, `scp`, and `sftp` in a pane. The shell
owns parsing and expansion. OpenSSH owns configuration, host keys, credentials,
agents, authentication, proxy behavior, and the network connection.

Automexia owns only the terminal session: input/output, paste without Enter,
resize, selection, search, tabs, panes, exit reporting, and cleanup.

In Bash, Zsh and Fish panes, typed `ssh` runs through a small shell function
that keeps the remote terminal usable: it starts OpenSSH with a portable `TERM`
instead of Automexia's own terminal type and offers color and program
information with `SendEnv`. Arguments, streams, prompts and exit status are
OpenSSH's own. Use `command ssh` for the bare client, or set `AUTOMEXIA_SSH=0`
to turn the function off. See [Shell integration](../SHELL-INTEGRATION.md#typed-ssh).

For hosts you use often, `AUTOMEXIA_SSH_TERMINFO=1` (or `automexia +ssh
--terminfo`) goes further and installs Automexia's terminal definition into the
remote account's own `~/.terminfo` once, over a separate connection with no
terminal, forwarding or local command, so remote programs see the real terminal
type. It is off by default, needs `sh` and `tic` on the host, and falls back to
the portable type when anything fails. `automexia +ssh-cache` lists or forgets
the hosts it remembers.

Other tools that start a shell elsewhere, such as container shells, can pass the
pane's terminal type on in the same way. See
[Troubleshooting](../TROUBLESHOOTING.md#a-container-another-account-or-another-tool-reports-an-unknown-terminal-type)
for a one-command fix and an optional setting that makes every pane use a
portable type.

## Save and open servers by name

`amx connect add web-01 deploy@web.example.com` saves a server and
`amx connect web-01` opens it. See
[Save and open servers from the prompt](../user-guide/connection-hub-and-ssh.md#save-and-open-servers-from-the-prompt).
`amx connect web-01,web-02 uptime` and `amx connect tag:web uptime` run one command
on several servers. See
[Run one command on several servers](../user-guide/connection-hub-and-ssh.md#run-one-command-on-several-servers).

## Explicit local inventory

Where the public build exposes local OpenSSH inventory, it reads only files the
user explicitly selects and reviews. Reads are bounded and link/replacement
safe. Only public metadata is retained, and opening or searching inventory does
not connect, authenticate, or read credentials.

A failed refresh keeps the last-known-good public view. Revoking a file removes
its records from the next accepted snapshot without modifying the source file.

## Safety

Use authorized hosts only. Tests and examples use fictional names and a
disposable loopback fixture. Never publish real hostnames, account IDs, keys,
tokens, configuration, or remote output.

## WSL

WSL shells are ordinary terminal sessions. The distribution and shell own their
configuration and tools. Automexia forwards input, resize, output, and exit
state and keeps route/session ownership isolated.

## Failure and cleanup

Native OpenSSH diagnostics remain authoritative. Closing the pane cleans up the
owned local client process and PTY. Optional inventory or shell-integration
failure leaves manual system OpenSSH available.

Unreleased managed connectivity, provider products, and commercial services are
private and are not described here.

## Assurance evidence anchor compatibility

These headings preserve source-owned feature-matrix references after the
public documentation consolidation. They do not expand shipped behavior,
reintroduce private plans, or replace the current status stated above.

### Internal Connection Library Boundary

This compatibility anchor retains traceability to the current public
source, test, and evidence owner. Detailed future or commercial planning
remains private, and unavailable native evidence remains an explicit gate.
