# ADR 0127: Programs report their status with OSC 7501

Status: Accepted.

## Context

People run several AI coding agents at once and lose track of which pane waits
for them. Reading an agent's screen or process tree to guess its state breaks
with every release of the agent. The
[program status protocol](https://www.superlogical.com/rex/docs/build/program-status)
(OSC 7501) lets the program say it, and Claude Code 2.1.295 and later sends it
to any terminal that answers the support query.

## Decision

1. **The terminal engine owns the records.** `rio-vt` parses the sequence,
   answers the query and keeps at most 64 records per terminal. A report that
   breaks a size or format limit of the specification is discarded whole.
2. **Records end when they stop being true.** A new shell prompt (OSC 133 `A`)
   or the end of the pane's process drops working and waiting records. Finished
   and failed records stay until the user has looked at the pane and runs
   another command. A full reset clears everything.
3. **The host is told once per change.** At most one change event per terminal
   is in flight, so a program that reports in a loop cannot fill the event queue.
4. **Text is untrusted.** The app removes characters that could hide or reorder
   text before drawing it, and does not log or save it. The only bytes written
   back to the program are the fixed answer to the query.
5. **The app only shows.** A status never types into a pane, moves focus or runs
   anything. It is separate from the
   [agent workspace](../user-guide/agent-workspace.md), which gets its state from
   agent hooks and can answer approvals.

## Alternatives

- **Guess from the process name or screen text.** Rejected: fragile, specific to
  each agent, and it cannot tell waiting from working.
- **Require the agent workspace hooks.** Rejected: it needs setup, edits the
  agent's settings and covers only agents with a hook adapter.
- **Use notifications (OSC 9 and 777) alone.** Rejected: they are one-off events
  and do not say when the program is working again.

## Consequences

The specification is at revision 0.4 and may change; unknown keys are ignored
and unknown states are discarded, so newer senders degrade to no status. Nothing
is stored, so removing the feature needs no migration. Multiplexers that do not
pass the sequence on show no status.
