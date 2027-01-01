# ADR 0134: Offering to be the default terminal on every system

Status: Accepted.

## Context

[ADR 0133](0133-default-terminal.md) made Automexia the Windows default terminal
on request. People should be able to do the same on Linux and macOS, and should
be asked rather than have to find the setting. Nothing may change without their
answer, and removing Automexia must not leave a computer without a working
terminal. The systems differ: Windows and macOS each have one mechanism, while
Linux and BSD desktops each keep their own.

## Decision

1. **Ask, never take.** A card asks "Make Automexia your default terminal?" with
   **Set as default**, **Ask later** and **No thanks**. **Ask later** waits a
   week, **No thanks** ends the asking, and typing or clicking outside closes the
   card until another day at the earliest. Keys typed while it is open go to the
   terminal, and no letter answers it.
2. **Ask only when it can work and will not interrupt.** The system must have a
   setting Automexia can change, Automexia must be installed, and another
   terminal must be chosen. There is at most one question at a start, never over
   another card, after the person has typed, in the Quake window, in a window
   opened as administrator or for a handed-over program, or in a start made to
   run one program with `-e`.
3. **Remember before asking.** The answer is kept in `default-terminal` in the
   configuration folder, and showing the card is noted first. If that cannot be
   written, Automexia does not ask, so a question cannot return at every start.
4. **Keep a way back in plain sight.** Settings, the command palette and
   `automexia default-terminal` set and restore the choice. Before anything
   changes, the earlier values are kept. Restoring puts back only what is still
   Automexia's, so a terminal chosen since is left alone.
5. **Linux and BSD: the desktop's own settings and a launcher.** Automexia sets
   the GNOME, Cinnamon or MATE terminal key, the KDE Plasma terminal, the Xfce
   terminal helper, and `xdg-terminals.list` where `xdg-terminal-exec` exists, for
   the desktop that is running. It writes only the person's files. The desktop
   settings name a script, `automexia/default-terminal` in the data folder, that
   starts the installed Automexia, or else the earlier terminal, so that removing
   the package breaks nothing. Plasma opens a named service instead of the
   command, so its service key is cleared while Automexia is chosen. An older
   `xdg-terminal-exec`, as in Ubuntu 24.04, looks for listed entries in
   `xdg-terminals` in the data folder, so the script is offered there too. A
   failed change is undone. It is not offered to root, inside a Flatpak, for a
   copy that is not installed, or on a desktop without such a setting.
6. **macOS: the handler of programs and command scripts.** Automexia sets itself
   for `public.unix-executable` and `com.apple.terminal.shell-script`, which are
   what macOS opens a terminal for. The app declares both with the alternate
   rank, so installing it changes nothing. It must be an app in place, not one
   run from a disk image or a translocated copy. macOS asks the person to
   confirm each change in a window of its own, once for each of the two types,
   and keeps the earlier handler until they do. The call that asks for a change
   succeeds either way, so Automexia reads the handlers back, says what is left
   to do instead of saying it is done, and keeps the earlier values until
   neither type is its own.
7. **macOS: ask before running an opened file.** As the handler, Automexia
   receives files to run. A card names the file, says when it was downloaded, and
   starts on **Cancel**. No letter key runs it, and a name with hidden characters
   is not offered. The file runs in a new tab through the person's shell, with
   its path as an argument of its own, never as shell text.

## Alternatives

- **Change the system-wide default**, for example Debian's `x-terminal-emulator`.
  It needs administrator rights and changes other people's accounts.
- **Point desktop settings at the Automexia program.** A removed package would
  leave a setting that starts nothing.
- **A first-run setup step.** It would interrupt before the person knows whether
  they want Automexia, and once skipped would not return.
- **Run opened files without asking.** A downloaded script would run from a
  double-click without a word.

## Consequences

Window managers without `xdg-terminal-exec` keep their terminal in their own
configuration, and Automexia does not offer to change it. On Linux the
uninstaller restores the earlier choice first; removing the package any other
way leaves the launcher, which falls back to the earlier terminal. macOS drops a
removed app's choice itself and goes back to Terminal, so its uninstaller does
not ask to change it. Apps that open Terminal by name still open Terminal.

Unit tests cover each system's switch against fake settings tools and Launch
Services, and the launcher under a real `sh`. The paths through real desktops and
Finder are checked by hand (SESSION-07 and SESSION-08).
