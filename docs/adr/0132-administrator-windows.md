# ADR 0132: Administrator windows

Status: Accepted.

## Context

People need a shell with administrator rights now and then. On Windows they
started Automexia again with "Run as administrator", which also started a second
copy of everything Automexia does for the session.

Windows does not let a window that is not elevated host an elevated program
safely: any program of the same person could type into it. Windows Terminal
opens a second, elevated window for this reason.

## Decision

1. **"Open as Administrator"** is a command on Windows, and the key binding action
   `OpenAsAdministrator`. It has no default key. It asks User Account Control to
   start a second Automexia window. In a window that already has administrator
   rights it opens an ordinary new tab.
2. **What it starts.** The shell of the selected pane, with the same
   arguments. It starts in the configured starting
   folder, or else the home folder. The folder that a program reported is never
   used: terminal output is not trusted, and an elevated shell may run a file it
   finds in its folder.
3. **How it is passed.** Program, arguments and folder go as separate values
   joined to their options (`--shell-program=`, `--shell-arg=`), so no value can
   be read as an option. No command string is built for a shell.
4. **The window says so.** Its title starts with "Administrator:" and its tabs
   with "Admin:", because Automexia draws its own title bar.
5. **It stays apart.** It restores and records no session, checks for no updates,
   registers no system-wide hotkey and keeps no WSL distribution warm. The
   ordinary windows keep doing those things, and nothing elevated installs an
   update.

"Administrator window" means a process whose rights were raised through User
Account Control. Where User Account Control is off, all of the person's programs
have the same rights, so windows are not marked and nothing is held back.

## Alternatives

- **An elevated tab inside the ordinary window**, through an elevated helper that
  owns the pseudoconsole. Rejected: any unelevated program that can type into the
  window would then control an administrator shell.
- **Elevating the whole application.** Rejected: every shell would have more
  rights than asked for.

## Consequences

The elevated window is a separate process, so its tabs cannot be moved to an
ordinary window. It reads the same configuration, which the person's ordinary
programs can change, as with any terminal that runs as administrator. A named
profile's own environment variables, theme and starting folder are not carried
over; its program and arguments are.
