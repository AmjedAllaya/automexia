# ADR 0117: Command spacing

Status: accepted. Native desktop evidence is platform-specific and reported
separately.

## Decision

People can add blank lines around commands: above each prompt
(`between-commands`), under the information bar (`below-information-bar`) and
above the completion time and result (`above-timestamp`). Each takes 0 to 4
whole lines and defaults to 0, so the default layout does not change. The values
live in `[presentation.spacing]`, with sparse overrides from Customizations →
Terminal Appearance → Background & Spacing.

The lines exist only in the display map that already makes room for a wrapped
information bar. The terminal grid, PTY bytes, shell size, selection, copied
text and scrollback are unchanged, and nothing is added to shell integration.
Command boundaries come from OSC 133 prompt marks. A shell that reserves no
information line gets the space between commands before its prompt row. Output
without marks is left alone.

When the completion time shares the information bar's line, the space between
commands and the space above the time are the same gap, and the larger one
applies.

Storing the choices needs preferences schema 18: a version-17 file that carries
them is rejected, every older schema rejects them as well, a version-17 snapshot
imports into 18 without being rewritten, and an invalid version-17 snapshot
blocks publication like any other predecessor.

## Alternatives rejected

- **Printing blank lines from the shell integrations.** It would fill scrollback
  and copied text, differ between five shells and only affect new commands.
- **Fractions of a line or pixels.** Every renderer backend places grid rows on
  one cell height, and pointer, selection and image mapping rely on it.
  `line-height` already scales the lines themselves.
- **One spacing value.** The three places are independent, and a single value
  could not loosen the space between commands without also loosening each
  prompt.

## Rollback

An application that reads version 17 ignores the version-18 snapshot and keeps
using the unchanged version-17 files. It does not accept a `config.toml` that
contains `[presentation.spacing]`, as with any newer presentation key, so remove
that table before going back.
