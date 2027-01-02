# ADR 0141: Typing into every pane of a tab

Status: Accepted.

## Context

People who look after several servers open them side by side and then type the same
command in each. Terminals such as iTerm2, Terminator, Konsole and tmux can send the
keyboard to several panes at once. It saves a lot of typing, and it is also a well
known way to run something where it was not meant to run: the mode is easy to forget,
and keys meant for an editor become commands at the prompt next to it.

## Decision

1. **One switch per tab.** It belongs to the tab's layout, not to single panes, so a
   pane added later takes part without another step. It needs at least two panes,
   goes off by itself when one is left, and is never saved: a reopened tab and a new
   start type into one pane.
2. **The focused pane stays the source.** It gets its keys as before. The same key
   then goes to the others, encoded again for each: one pane may hold a plain prompt
   and the next a program that asked for another keyboard protocol. Nothing of the
   focused pane's output is read or copied.
3. **Only typing is repeated:** pressed and released keys, text from an input method,
   pastes and inserted Quick Actions. The mouse, scrolling, focus reports, answers a
   terminal gives to its program, text meant for one named pane, and the steps of an
   approved workflow are not.
4. **Typing stays with the same kind of screen.** When the focused pane shows a
   full-screen program, only panes that show one too take part, and the other way
   round. Panes in Vi mode and panes whose program has ended are left out. While a
   pane is zoomed it is typed into alone, since the others cannot be seen.
5. **It is always visible.** Every pane that takes part has an outline in the warning
   colour, and its footer starts with how many panes are typed into. A pane that is
   left out says so. Assistive technology is told the same. The footer text is not
   one of the parts that can be turned off.
6. **A paste is checked once,** for the pane where it was made. The copies carry the
   same text, never the receipt of a review or of a workflow step.
7. **The key has three modifiers** and works in full-screen programs, so it is hard to
   press by accident and always there to turn the mode off.

## Consequences

- With the switch off, a key costs one check of a flag. With it on, a key costs one
  lock and one encoding per pane, without waiting for any program to read it.
- A shell may complete the same word differently in each pane. Automexia shows each
  result and does not compare them.
- Several tabs at once are not covered. That needs its own way to show what cannot be
  seen.
- Nothing is added to the configuration or to saved sessions.
