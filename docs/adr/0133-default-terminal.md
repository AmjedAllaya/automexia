# ADR 0133: Automexia as the Windows default terminal

Status: Accepted.

## Context

Windows 11, and Windows 10 22H2 since its May 2023 update, can pass each new
console program to a chosen terminal instead of opening its own console window.
Windows Settings lists only packaged terminals, so people who use Automexia saw
their scripts, installers and shortcuts open somewhere else.

The hand-over has two parts. The inbox console host starts a "delegation console"
class, which takes the console server over. That host then starts a "delegation
terminal" class and gives it the handles of a session whose program already runs.
Both classes are named per user under `HKCU\Console\%%Startup`.

## Decision

1. **Opt in only.** Nothing changes until the person chooses **Set as Default
   Terminal** in the command palette or runs `automexia default-terminal enable`.
   `disable`, or **Restore Previous Default Terminal**, puts back exactly what
   was chosen before. A terminal chosen since in Windows Settings is left alone.
2. **Use Windows Terminal's console host.** The delegation console is the class
   of an installed Windows Terminal 1.22 or later (the release edition first,
   then Preview). Automexia registers one class of its own, per user, for the
   terminal side. It registers no console host and no interface for the system.
3. **Take a session only once it is shown.** Windows starts Automexia with
   `-Embedding`. The call that carries the session returns success only after the
   first tab has taken it. If Automexia cannot start, or takes longer than twenty
   seconds, the call fails and the console host shows the program in its own
   window, so no program is lost.
4. **Show it like any session.** The bundled ConPTY library packs the handles
   into an ordinary pseudoconsole. Resizing, input, exit and closing then work as
   for sessions that Automexia starts, with one difference: the pane closes
   when the program ends even if it failed, as in the Windows console, so a
   failing background program leaves no window behind. The window comes to the
   front. Its tab is named by the program's own title, not by the configured
   shell, and a split or new tab starts the configured shell.
5. **The window stays apart.** It restores and records no session, checks for no
   updates, registers no system-wide hotkey and keeps no WSL distribution warm.
   New tabs in it run the configured shell and start in the home folder.
6. **Carry calls with a copy of Windows Terminal's proxy.** What a package
   registers is for its own processes, and Windows refuses to load its library
   into any other program. Unless the proxy is registered for everyone,
   Automexia copies the installed library into `state\handoff` in its own data
   folder and loads it for the handoff process only. Before every load the copy
   must have exactly the installed file's bytes, and it stays closed to writers
   while it loads. An update of Windows Terminal gets a new copy and the old one
   is deleted.

## Alternatives

- **Ship a proxy with Automexia.** It would have to be built or downloaded and
  signed with each release, and could stop matching the installed console host.
- **Ship and register our own console host and proxy.** This would work without
  Windows Terminal, but registers system interfaces for the user that other
  terminals also use, and adds a second console host to keep current. It can be
  added later if people without Windows Terminal need this.
- **Write the choice without receiving sessions**, for example by pointing the
  delegation at a small launcher. There is no supported way to move a running
  console program into a new pseudoconsole.

## Consequences

Windows Terminal must be installed. It is on Windows 11 unless removed; Windows
10 users install it from the Microsoft Store. It is never opened by this
feature. Programs that run as administrator ignore per-user classes, so Windows
keeps showing them in its console window. Windows Settings shows "Let Windows
decide" while Automexia is chosen. Removing Automexia without disabling this
first leaves a choice that names a missing program; Windows then falls back to
its console window, and choosing another terminal in Settings clears it.

The hosted Windows check tests the choice against a scratch registry key, the
copy and loading of the proxy of the runner's installed Windows Terminal, the
call that receives a session, and a real handed-over session with the bundled
console. The whole path through Windows Terminal is checked by hand (SESSION-06).
