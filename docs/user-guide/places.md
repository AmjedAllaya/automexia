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
runs a file, or remembers where you have been. You can add names of your own in
[Your own places](#your-own-places).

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

## Your own places

Name the folders you use most in `amx.toml`, the preferences file that also holds
the `amx edit` setting. It sits beside `config.toml` in your Automexia
configuration directory. You create and edit it yourself; Automexia never writes
it.

```toml
version = 1

[places]
work = "~/src/work"
notes = "~/Documents/notes"
shared = "D:\\Shared"
```

Then `amx cd work`, `amx cd notes/ideas` and `amx cd wo` work like the built-in
places, and `amx cd` lists them under "Your places". The file is read each time
you run `amx cd`, so a change applies to the next command without a new session.

| Rule | Detail |
|---|---|
| Name | Up to 32 letters, digits, `-` or `_`, starting with a letter. Not case sensitive: `Work` and `work` are one name, so defining both is refused. |
| Folder | `~`, `~/subfolder`, or an absolute path. `~` is your home as the asking shell sees it. |
| Not expanded | Variables such as `$HOME` or `%USERPROFILE%` are not expanded, and a relative path is refused. Write `~/...` for your home. |
| Not followed | `..` is refused, and so is control or bidirectional text. A folder name is data and never a command. |
| Size | At most 64 places, in a file of at most 16 KiB. |
| Replaces a built-in | `desktop = "~/Projects"` makes `desktop` (and `desk`) go there. The short forms follow the place they stand for: `docs` goes to your `documents`. |

In a Windows-backed WSL session the file is the Windows `amx.toml`: `~` is
the distribution's home there, a path such as `/srv/data` is a folder in the
distribution, and a drive path such as `D:\Notes` opens through the drive mount
(`/mnt/d`). A definition with no folder in the current session, such as a drive
path in a Linux shell or `~` without a home directory, is listed as `(not
available on this system)`. A folder that does not exist is `(not found)`.

The file is strict, as for `amx edit`. A wrong version, an unknown key, an
invalid name or folder, or a place that is not text makes the whole file unusable
for places, instead of leaving a different set than you wrote. Built-in places
keep working. `amx cd` then says your own places are not loaded, an unknown name
says why, and a successful answer is followed by one line on the error stream.
Fix or remove the file to bring them back. A build from before this feature
refuses an `amx.toml` that has a `[places]` table when `amx edit` reads it, so
remove the table before going back to such a build.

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
- There is no history, cache, database or background work, and Automexia writes
  no file. Each run reads the platform's folder answers and, if it exists, your
  `amx.toml` once, so the cost is one short process when you use it and nothing
  at startup or at the prompt.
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
[ADR 0112](../adr/0112-named-places-for-directory-changes.md).
