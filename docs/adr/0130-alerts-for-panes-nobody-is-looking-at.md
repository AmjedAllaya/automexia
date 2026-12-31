# ADR 0130: Alerts for panes nobody is looking at

Status: Accepted. Extends [ADR 0111](0111-output-desktop-notifications.md) and
[ADR 0127](0127-program-status-osc-7501.md).

## Context

People start a long command or an agent and look elsewhere. Automexia receives
the shell marks that time a command, the bell and program status reports, but
only played a sound.

## Decision

1. **One rule for "not looking".** A pane is in front of the user when its
   window has focus and the pane is the focused one. Anything else can be marked,
   and focusing the pane clears the mark.
2. **The window marks, the desktop is told only from the background.** A tab or
   pane marker appears for a long command and a bell. A desktop notification is
   sent only while the whole window is unfocused, as ADR 0111 requires, and each
   program report at most once.
3. **Two switches.** What programs send (status reports, the bell's attention
   request) follows `notifications.from-output`. A long command follows
   `notifications.command-finished`, because Automexia raises it from its own
   shell integration, with `command-finished-after-seconds` (default 30).
4. **No private text.** A command's notification holds its duration and exit
   code, never the command. A program's notification holds the program name and
   the message the program chose for the user, cleaned as other shown text is.
5. **Bounded events.** The engine reports only commands of at least a second, so
   output that imitates shell marks cannot flood the app, and the notifier's rate
   limit still applies.

## Alternatives

- **Notify for every command.** Rejected: quick commands would bury the ones
  worth coming back for.
- **Leave it to each shell's plugins.** Rejected: it needs setup per shell and
  machine, and cannot mark a tab.

## Consequences

New settings default to on. Nothing is stored, so turning them off or removing
the feature needs no migration.
