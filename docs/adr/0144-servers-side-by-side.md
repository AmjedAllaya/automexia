# ADR 0144: Servers side by side from the SSH picker

Status: Accepted. Builds on [ADR 0141](0141-type-into-every-pane.md).

## Context

Looking after several servers means a pane for each. By hand that is a split, the
picker, a name and Enter, once for every server. Other terminals open a group of
hosts in one step and send the keyboard to all of them. In Automexia the reviewed
launch of connections is off, and the picker starts nothing: it puts a command at
a prompt, where the person presses Enter.

## Decision

1. **Servers are marked in the list that is already there.** `Shift` with an arrow
   marks one and moves on, `Ctrl/Cmd+A` marks the list, and a click with a modifier
   marks one too. Plain keys keep typing into the search field. Marks stay while the
   search changes, and go when the picker closes.
2. **Enter opens one new tab with a pane for each.** The panes are equal, and come as
   close to a full terminal as the window allows. When they would be too small to
   use, nothing opens and the picker says why. Twelve is the most, which also bounds
   the shells that start.
3. **Nothing is run.** Each command is prepared by the same checks as for one server
   and put at the prompt of its own pane by the same insertion. It waits for the
   person's Enter. The gate of the reviewed launch is not touched.
4. **A command waits for its pane's prompt.** Shells with Automexia's integration say
   when it is there. Another shell is taken to be at its prompt when it began a line
   and then wrote nothing for a second. After half a minute the pane is left alone.
   A full-screen program never gets the text, and neither does a pane in which the
   person typed first.
5. **Then the tab types into every pane,** so one Enter starts them all. It does so
   only when every command got to its prompt and nobody has typed yet.
6. **Not with production.** With a server tagged for production among them, typing
   stays in one pane, and each command needs its own Enter.

## Consequences

- All marked servers open or none: one that cannot be prepared stops the opening, and
  the picker names the reason. When the system gives no more shells, the first pane
  names the servers that were left out.
- While panes wait, the window looks again four times a second. Afterwards nothing is
  left running.
- An address that is not saved has no identity to mark. It can be saved with one key.
- After the connections have started, what is typed goes to all of them, a password
  too. The panes say so, and one key brings typing back to one pane.

## Alternatives

- *Start `ssh` as the program of each pane.* That is the reviewed launch, which is off
  until it has passed its own review.
- *Press Enter for the person.* The same, by another way.
- *A command that opens panes from the prompt.* A program in a pane cannot open panes
  in its window without a new way to control the window.
