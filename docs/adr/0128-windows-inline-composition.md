# ADR 0128: Automexia draws composing text itself on Windows

Status: Accepted

## Context

An input method for Japanese or Chinese builds a word over several keys before
any of it is typed. Windows can draw that unfinished text in a floating window
of its own, or the application can draw it where it will land.

The window code meant to hide the floating window but cleared the flag in the
wrong half of `WM_IME_SETCONTEXT`, so Windows kept drawing it over the terminal,
which was drawing the same text inline.

Hiding it is safe only if every field that accepts typing draws the composing
text. The command palette, the search bar and the table filter did not. The
search bar also dropped the finished word, because its composition was handled as
the terminal's and cancelled as soon as the bar was drawn.

## Decision

1. Clear `ISC_SHOWUICOMPOSITIONWINDOW` in `lparam`. The candidate list stays a
   system window.
2. The terminal, search bar, command palette, settings, SSH hub and table filter
   each draw the composing text after their own text, underlined or marked by
   their caret, and add only the finished text.
3. A new field that accepts typing must do the same before it ships.
4. Composing text is transient: bounded per field, without control characters,
   never sent to a program or kept in history.

## Alternatives

- **Keep the floating window for some fields.** Windows asks about it when the
  window gains focus, not per field, so switching it would tie the window code to
  what the application has open.
- **Leave the floating window everywhere.** The terminal would keep showing the
  text twice.

## Consequences

The candidate list is placed from the terminal cursor, or from the field in
settings. It is not yet placed under the search bar or the palette.

Automated tests cover the message change, the positions within composing text
and what each field shows. No automated run has a Japanese or Chinese input
method, so composition with a real one on a Windows desktop is not yet verified.
