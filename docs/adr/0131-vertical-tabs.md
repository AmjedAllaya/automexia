# ADR 0131: Vertical tabs with the panes that report

Status: Accepted. Extends [ADR 0127](0127-program-status-osc-7501.md) and
[ADR 0130](0130-alerts-for-panes-nobody-is-looking-at.md).

## Context

A tab's marker says that something in it needs attention, not which pane or
why. With several agents running, people want one list of them.

## Decision

1. **An opt-in setting**, `navigation.vertical-tabs`, off by default. Tabs across
   the top stay as they are.
2. **The header stays.** Window controls, the new-tab and command buttons and the
   drag area keep their places. Only the tabs move, to a 232 pixel list on the
   left.
3. **One list, not a second board.** A tab is one row. Below it are only the panes
   and local tabs that have something to tell, with the same words and markers as
   elsewhere. It reads nothing new and runs nothing.
4. **Narrow windows keep tabs on top.** Below 640 logical pixels the list would
   take too much of the terminal, so it is not shown.
5. **The terminal is resized, not covered.** The list is part of the window's left
   margin, so programs see their true width.

## Alternatives

- **Replace the header with a full-height list.** Rejected: it moves the window
  controls and drag area on every platform for little gain.
- **A separate agent panel.** Rejected: the agent workspace already has a board,
  and a panel would repeat the tabs.

## Consequences

Turning the setting on or off, or crossing the width limit, changes the number of
columns, so programs redraw as on any window resize. Reordering tabs by dragging
is not offered in the list; the keyboard actions remain.
