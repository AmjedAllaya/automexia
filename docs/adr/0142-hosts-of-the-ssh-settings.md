# ADR 0142: The prompt lists the hosts of your SSH settings

Status: Accepted. Changes one alternative that
[ADR 0135](0135-servers-from-the-prompt.md) rejected: reading `~/.ssh/config`
to list its hosts.

## Context

Most people who open servers from a terminal already have a `~/.ssh/config`.
`amx connect NAME` passed such a name to `ssh`, but `amx connect` showed an empty
list, short names did not work, and a tag given to one of these hosts in the
Connection Hub could not be used at the prompt. Saving each host again would make
a second copy that goes out of date.

ADR 0135 kept the Hub's rule, which reads a configuration file only after the
person chooses it. That rule is for a window that reads files by itself and
watches them. At the prompt the person runs a command whose only purpose is to
start `ssh`, and `ssh` reads the same file.

## Decision

1. **The list has both.** `amx connect`, its short names, lists and tags cover the
   saved servers and the hosts of `~/.ssh/config`. Hosts of the settings are
   marked, in the JSON by `"source": "ssh-settings"`. `list --saved` leaves them
   out.
2. **Nothing is copied.** Such a host is opened as `ssh NAME`, with none of the
   options a saved server gets, so its proxy, keys, agent and forwards apply as
   the person set them.
3. **A saved server wins** over a host with the same name, because typing that
   name already opened the saved one.
4. **The reader is the Hub's.** It evaluates nothing, starts nothing, has the same
   limits, and stays inside the folder that holds the file. It runs when the
   command does and keeps nothing. A full name of a saved server skips it.
5. **It never stops the command.** If the settings cannot be read, or include
   files from elsewhere, `list` says what is missing. `ssh` still gets the name.
6. **Only the settings `ssh` will use are read.** In a WSL pane `ssh` runs inside
   the distribution, and the settings of Windows would be the wrong ones, so only
   saved servers are listed there.

The Connection Hub and the SSH picker still read only files the person chose.

## Consequences

- A short name can now stand for a host of the settings. As with saved servers,
  the command says which one it opened, and a list takes full names only.
- When a host was last opened, and a tag or favorite from the Hub, are kept under
  the same identifier the Hub uses for it.
- A name that a shell or `ssh` would read in another way is not listed. It still
  opens when it is typed.

## Alternatives

- *Import the hosts into the saved servers.* A copy goes out of date, and a saved
  server ignores a proxy command and agent forwarding on purpose, so some hosts
  would stop working under their own name.
- *Ask `ssh -G` for every host.* It can run commands from `Match exec` lines, and
  it is one process for each host.
