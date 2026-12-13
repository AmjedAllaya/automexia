# ADR 0106: General output structure engine

Status: Implemented in source; real-window verification on Windows, WSL and
other platforms is reported separately.

## Context

Ordinary command output is dense, unmarked text. Automexia already colored
severities, Kubernetes rows, Debian package progress and inline tables, but each
recognizer was narrow, so `git`, `cargo`, `docker`, `npm`, build logs and
unknown tools still read as walls of text.

## Decision

Add one general, Automexia-owned engine that recognizes output *shapes*, not
commands, and recolors matching spans in the terminal grid.

1. **Shape rules, not command profiles.** Token shapes (versions, sizes,
   durations, paths, URLs, addresses, ids, counters), adjacency (subject beside
   version), line shapes (headings, `Label: value`, action lines, logs, diffs,
   diagnostics, prompts) and block context (headings over item lists, repeated
   actions). See [Output structure](../OUTPUT-STRUCTURE.md).
2. **Pure and bounded.** It lives in `automexia-ui-model`, is renderer
   independent, and is bounded per row, word, field and pass. Scratch is reused.
3. **Layered, not replacing.** Package-progress and severity/domain
   classification keep their rows. The engine fills only rows they leave plain.
4. **Presentation only.** Spans are byte ranges over the original row. Text,
   copy, search, scrollback and piped data are untouched. Only default-style
   cells are recolored; application colors, selection and search win.
5. **Theme-aware.** Roles map to the active `UiTheme` with contrast guards; bold
   emphasis accompanies color so meaning never rests on color alone.
6. **Opt-out.** `presentation.output-structure` and the
   `[presentation.structure]` group switches; `output-highlighting = false` is
   the master off switch. Alternate-screen and mouse-capturing programs are
   never touched.

## Addendum: credential prompts

Password, passphrase, PIN, code and username prompts are recognized from the
label the program printed (`credentials` in the engine) and styled with their
own roles. The engine is structurally unable to style or report anything after
the label, so a typed answer is never an input. The renderer may add one icon
glyph over an empty cell after the prompt, in the painted frame only
(`[presentation.structure] icons`). Detection by wording, not by terminal echo
state, is deliberate: the local PTY cannot see the echo state of a remote
session, so only the printed prompt works through `ssh`, containers, WSL and
ConPTY alike.

## Why not

* **Per-command rules** (grc-style) are never complete and never general.
* **Reformatting** (pretty-printing, folding, spacing rows, timelines) would
  change what users copy or break grid-to-row mapping.
* **User-defined regexes** need their own cost model and are left as a bounded
  follow-up.

## Cost

The pass runs with the existing visible-output classification: only on source
damage, over the visible rows, with no allocation in steady state. The
`output_structure` benchmark group measures a 50-row screen and the 1024-row
ceiling; hostile rows (thousands of numbers, oversized rows, control
characters) stay inside their budgets.

## Compatibility

Additive configuration keys with safe defaults and no schema bump. Settings UI
controls and per-role color overrides are a follow-up; they need a preferences
schema version and refreshed visual baselines.
