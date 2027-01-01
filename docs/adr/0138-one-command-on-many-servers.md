# ADR 0138: One command on many servers

Status: Accepted.

## Context

`amx connect web-01 uptime` runs one command on one saved server (ADR 0135).
People who look after several machines run the same command on each of them, one
after the other, or write a loop that stops at the first question and mixes what
the servers say. Tools for this exist, but each keeps its own list of hosts.

## Decision

1. **A list stands where a name stands.** `web-01,web-02` names servers, and
   `tag:web` or `@web` stands for every saved server with that tag. They can be
   mixed in one list. `@web` is what similar tools use; PowerShell reads it as its
   own syntax and drops it, so `tag:web` passes through every shell. It is one
   argument, so everything after it is the command, as with one server.
2. **A list never guesses.** Each name is written in full; the start of a name is
   an error that says what it fits. An unknown tag is an error that lists the tags
   in use. Anything else goes to OpenSSH as typed. All of it is checked before the
   first client starts. One command runs on at most 256 servers.
3. **Production asks once for the whole list**, and refuses when nobody can
   answer. `--yes` answers it in a script.
4. **Each server gets its own system OpenSSH client**, started by the person's
   command with an exact argument list: no shell on this side and no managed
   launch, whose gate is unchanged. Clients run in batch mode without input and
   without forwards, because two questions at one prompt cannot be told apart. A
   server that needs a password or has a new host key fails with a word on how to
   settle it. Host keys are still checked as always.
5. **Bounds.** 16 clients run at once, up to 64 with `--parallel`. Connecting
   takes at most 15 seconds and a dead link ends within a minute. A command that
   works for hours is left alone. Stopping the run, or a reader that goes away,
   ends every client.
6. **Output is read by people and by tools.** Each line carries its server's name
   and appears as it arrives; errors go to the error stream. With `--group` each
   different output is shown once, under the names of all servers that gave it.
   Lines are cut into pieces of 16 KiB, and at most 256 KiB for each server is
   kept for a group.
7. **Servers cannot write over each other.** Control characters, escape sequences
   and marks that reorder text are removed, so no server can move the cursor,
   change the window or pass off a line as another server's.
8. **The result is one sentence and one status:** 0 when the command succeeded
   everywhere, otherwise 1 with the servers it failed on. `--stop-on-failure`
   starts no further server after the first failure, which with `--parallel 1`
   makes a rolling change.
9. **A run on a list does not count as opening its servers**, so the recent list
   keeps the order the person made.

## Consequences

- No file format changes, no new dependency and no new background work. Nothing
  runs unless the person starts it.
- Full-screen programs and commands that ask something need one server, or panes
  side by side.
- A saved server whose name has the form of a list opens by its full name.

## Alternatives

- *A `--tag` option.* The command after it would be read as more options, so
  `--tag web df -h` would print help.
- *Patterns such as `web-*`.* Shells expand or refuse them before the command sees
  them.
- *Output only at the end.* A slow server would hide the fast ones, and a long
  command would look stuck.
- *Ask for a password once and send it to every server.* Automexia does not handle
  passwords.
