# Go to a named place

```text
amx cd
amx cd desktop
amx cd Docs/projects
amx cd --print downloads
```

`amx cd <place>` changes the current directory of your shell to a named folder,
so you can type `desktop` or `home` instead of a full path. With no argument it
lists the places and where each one points right now. A place can be followed by
a subfolder: `amx cd documents/reports`. The command never creates a folder,
runs a file, or remembers where you have been.

## Places

| Name | Folder |
|---|---|
| `home` | Your home directory |
| `desktop`, `documents`, `downloads`, `pictures`, `music`, `videos` | The platform's own answer for each folder |
| `winhome` | Inside Windows-backed WSL only: your Windows profile folder |

Names are not case sensitive, and a unique prefix works: `desk` is `desktop`,
`mus` is `music`. A prefix that fits more than one place, such as `d`, lists the
candidates and changes nothing. `docs`, `pics` and `dl` are short forms of
`documents`, `pictures` and `downloads`.

Automexia asks the system at the moment you run the command, so nothing is
assumed about your machine:

- **Windows** asks its known-folder service. A Desktop or Documents folder that
  OneDrive or an administrator moved is found where it really is.
- **Linux and BSD** read the user-directories file of the desktop
  (`user-dirs.dirs` in the configuration directory), so localized names such as
  a Desktop called `Bureau` work. Without that file, the conventional folder in
  your home is used when it exists.
- **macOS** uses the standard folders in your home.
- **Windows-backed WSL** keeps `home` as the distribution's home. The other
  folders are your Windows folders, reached through the drive mount
  (`/mnt/<drive>`, the default location, as for the Git badge). A Windows folder
  on a network share has no drive, so it is not offered. `winhome` is the Windows
  profile folder. Distributions rarely have their own Desktop or Documents, so
  `desktop` means the Windows one; use `cd ~/Desktop` for a Linux folder.

A place whose folder does not exist is shown as `(not found)` in the list and
refused by `amx cd`. Nothing is created.

## Shells

The session-local `amx` function in Bash, Zsh, Fish and PowerShell enters the
folder for you. Only a shell can change its own directory, so the function asks
the helper with `amx cd --print <place>` and then runs the shell's own `cd` (or
`Set-Location`) on the answer. If the helper refuses, you stay where you were
and the shell's exit status is nonzero.

Command Prompt cannot do this inside `amx` itself: a Command Prompt macro hands
the rest of the line to the program once, and keeping that exact behavior for
`amx google` matters more than a shorter spelling. Command Prompt therefore has
its own macro, `amxcd`, which does the same thing:

```text
amxcd desktop
amxcd docs\projects
```

`amxcd` is defined for the session when the integration loads. An existing
`amxcd` macro or program keeps precedence, and `AUTOMEXIA_AMX=0` turns it off
together with `amx`. `amxcd` with no place reports that a place is needed; `amx cd`
lists the places. Command Prompt reads the folder through the console code page,
which the Automexia launcher sets to UTF-8; in a Command Prompt started some
other way, a folder name with accents can come out garbled.

`amx cd --print <place>` prints the folder and never changes anything. Use it in
scripts, in a shell without the function, or in a Command Prompt that was not
started by Automexia, where this one line does the same as `amxcd`:

```text
for /f "delims=" %i in ('amx cd --print desktop') do cd /d "%i"
```

Set `AUTOMEXIA_AMX=0` before the integration loads to disable the helper
function. An existing `amx` alias or function keeps precedence. The command is
also available as `automexia cd` outside an integrated session.

## Limits and safety

- A query is at most 4,096 UTF-8 bytes and may not contain control characters or
  bidirectional formatting characters. A subfolder may not contain `..`, and a
  query that starts with a separator is not a place.
- `/` and `\` both separate a subfolder. A Linux folder whose name contains a
  backslash is reached with the shell's own `cd`.
- On Windows, subfolder names that Windows would treat as devices or streams are
  refused.
- Errors never repeat what you typed.
- There is no history, cache, database, file or background work. Each run reads
  the platform's folder answers once, so the cost is one short process when you
  use it and nothing at startup or at the prompt.
- Folder lookups on a slow or offline network location can wait on the system,
  as other path commands do.

## Not a learned jump

`amx cd` knows fixed names, not the places you visit most. Tools such as
[zoxide](https://github.com/ajeetdsouza/zoxide) keep working beside it and answer
a different question (`proj` takes you to your most used matching folder). A
learned jump that is part of Automexia is possible later; it would be opt-in
because it stores folder names.

See the [CLI reference](../CLI-REFERENCE.md#go-to-a-place),
[shell integration](../SHELL-INTEGRATION.md) and
[ADR 0108](../adr/0108-named-places-for-directory-changes.md).
