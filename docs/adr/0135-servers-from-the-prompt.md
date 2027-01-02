# ADR 0135: Opening and saving servers from the prompt

Status: Accepted.

## Context

Reaching a server took either the full `ssh` command, or the Connection Hub: open
it, find the host, insert its command, press Enter. Saving one meant taking an
address apart into four fields. People who work with many servers keep short
names for them and expect one line at the prompt to do both.

The Hub's own launch stays behind its activation gate (ADR 0022). ADR 0086
already separates an `ssh` command the person runs themselves (`automexia +ssh`)
from that gate.

## Decision

1. **One command, `automexia connect`** (`amx connect`). A name opens a saved
   server, `add` saves one, `list` and `remove` manage them. Without a name it
   offers the list.
2. **The person starts it, so it starts OpenSSH.** It runs the system client as
   the pane's own foreground program through the same code as `automexia +ssh`.
   OpenSSH owns configuration, host keys and sign-in. It does not use the managed
   launch, does not change its gate, and gives the application no new way to
   start a connection by itself: the picker, panes and Quick Actions still only
   place text at a prompt.
3. **One store.** Saved servers are the Connection Hub's library. Both save
   through the same step, so a server saved by one can be edited in the other.
   The Hub prepares the arguments for both, so they reach the same machine in the
   same way, with the same protective options.
4. **A name is matched in a fixed order:** the full name; the start of one name;
   the start of a word in one name. Text with `@`, `.`, `:` or `/` is an address
   and only ever matches a full name. A short name says which server it became.
   When it stands for a server tagged `production`, it asks first, or refuses
   when nobody can answer.
5. **Anything not saved goes to OpenSSH as typed**, without added options, so a
   host from the person's own configuration keeps its jump host, key and every
   other setting. Automexia does not read that configuration for this.
6. **A whole `ssh` command can be saved.** User, port and forwards are kept.
   Options that decide where the connection goes (a jump host, a proxy, another
   configuration file) are refused, because a copy without them would reach
   another machine. Options that only change the session are left out and named.
   A key file is left out with a word on how to set it; its path is not printed.
   [ADR 0139](0139-jump-hosts-and-key-files.md) keeps jump hosts and a key file.
7. **Last use is recorded when the person opens a server.** It is a time in the
   existing private metadata file. It orders the list and the Hub's Recent filter.
   A failure to write it never delays or stops a connection.
8. **The application reads the files again when the Hub or the SSH picker
   opens**, on the inventory worker, and only publishes a change of revision. An
   unreadable file keeps the last good list.

## Consequences

- No file format changes. Older versions read everything this writes.
- A server that signs in through a saved credential source cannot be opened this
  way yet. The command says so and does not use another identity.
- Five words (`add`, `help`, `list`, `open`, `remove`) cannot name a new server
  from the command line. `connect open NAME` opens one saved under such a name.
- Scripts get `list --json` and `list --names`. The JSON carries
  `schema_version`.
- Tab after `amx connect` completes in Bash, Zsh, Fish and PowerShell. The shells
  ask the command itself, with an option that help does not list, so one set of
  rules decides what fits. It only reads, and its answers are only text.

## Alternatives

- *Read `~/.ssh/config` to list its hosts too.* The Hub reads configuration files
  only after the person chooses them. Passing unknown names through already opens
  those hosts. ([ADR 0142](0142-hosts-of-the-ssh-settings.md) lists them now.)
- *Keep servers in a new file the command owns.* Two lists would drift apart.
- *Write `Host` blocks into the OpenSSH configuration.* Automexia does not edit
  the person's own configuration.
- *Guess the best match.* The wrong server is worse than one more keystroke.
