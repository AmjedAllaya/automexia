# Output structure engine

Automexia colors ordinary command output by *shape*, not by command. This page
is the rule reference for contributors. The user-facing description is
[Readable output](user-guide/readable-output.md); the decision record is
[ADR 0106](adr/0106-general-output-structure-engine.md).

## Ownership and eligibility

Per logical (soft-wrap-joined) row the classification pass applies, in order:

1. **Package-progress recognizer** (`operational_progress`) keeps its exact
   established colors and switches.
2. **Severity/domain classifier** (errors, warnings, Kubernetes rows). Any row it
   classifies keeps its row-wide treatment.
3. **Structure engine** (this page) only for rows neither of the above claimed.

The engine runs only when the pane is output-eligible (not on the alternate
screen, not mouse-captured), never on prompt or editable-input rows (a prompt
is a hard boundary for block context), and never on a row whose text is
incomplete (clipped first fragment, over the 32 KiB row ceiling or the 64 Ki
cell budget). It returns byte ranges tagged with a `FieldRole`; the terminal
text is never rewritten.

## Layers

The engine lives in `automexia-ui-model/src/output_structure*`. It is pure and
renderer-independent. Layers run in this order, and the first match wins:

| Layer | Module | Recognizes |
|---|---|---|
| Eligibility | `lexer` | Rows over budget or with control characters are opaque. Tabs are whitespace. |
| Lexing | `lexer` | Whitespace words, quoted spans kept whole (`'…'`, `"…"`, `` `…` ``), wrapping punctuation trimmed. At most 192 words per row. |
| Token shapes | `shapes` | URL, path (`rooted`, `relative`, Windows, UNC, `:line:col`), flag, network (IPv4/6, CIDR, MAC, `host:port`), timestamp (ISO, syslog, `date`, access-log, git), size, duration, percent, counter (`3/8`), identifier (hash, UUID, pointer), number and zero, version, architecture. |
| Adjacency | `lines` | A word beside a version is the *subject* (`tar (1.35)`, `lodash@4`, `name==1.2`, `tool-1.0.2`, optionally past an architecture). `key=value` yields a label. |
| Credential prompts | `credentials` | A short, request-shaped label that asks for a secret, a code or an account name (`[sudo] password for alice:`, `Enter passphrase for key '…':`, `Verification code:`, `Username for '…':`). See [Credential prompts](#credential-prompts). |
| Line shapes | `lines` | Rule lines, unified diffs, confirmation prompts (including `(yes/no/[fingerprint])`), diagnostic locators/gutters/carets, list markers, heading markers (`#`, `==>`, `=== x ===`, `[section]`), `Label: value` facts, leading status verb, log lines (timestamp + level). |
| Block context | `output_structure` | A trailing-colon row followed by deeper indentation is a heading and its plain tokens are items; an underlined title is a heading; three or more consecutive rows of one shape share a leading action word. |

Every layer is bounded: 32 KiB per row, 192 words, 64 fields per row, 1024 rows
per pass. Scratch buffers are reused across frames, so a steady-state pass
allocates nothing.

## Roles and their look

Roles are semantic; `StructureInk` (terminal crate) maps them to the active
`UiTheme`, contrast-guarded against the terminal background (`4.55:1`, quiet
roles `3.6:1`). The `[presentation.structure]` switches group roles:

| Group | Roles | Bold with `emphasis` |
|---|---|---|
| `headings` | heading, label, item, marker, phase, subject, detail, prompt, muted, credential, identity | heading, phase, prompt, credential |
| `values` | version, counter, number, zero (`dim-zero`), size, duration, percent, timestamp, path, url, network, identifier, quoted, flag | none |
| `status` | success, warning, error, info, debug | success, warning, error |
| `diffs` | added, removed, hunk | none |

Only default-style cells are recolored; ANSI colors, dim, inverse, hidden,
hyperlinks, selection and search matches all take precedence.

## Credential prompts

A program that needs a secret prints a label (`[sudo] password for alice:`) and
waits. The rule recognizes the *label*, never the command: a credential word
(`password`, `passphrase`, `PIN`, `token`, `secret`, `API key`, a verification,
authentication or MFA code, `username`, `login`) in a short phrase that is worded
as a request, or a capitalized `Password:`. It refuses phrases that report
rather than ask (`password changed:`, `password policy:`, `using password:`,
`passwd: password updated`, `Tokens: 512`, `--password <PASSWORD>`).

What is styled: the credential word (`Credential`, or `Identity` for an account
name, bold), the program's own `[sudo]` tag (muted), and the account or path the
prompt is for (`alice`, a quoted path or URL, through the ordinary token rules).

**Typed secrets are never touched.** The label ends at the first colon after the
program's own tag, and the engine reports no field that reaches past it. A
program that hides the answer prints nothing there; one that echoes it prints the
answer after the label, and whatever it looks like (a number, a URL, a path) it
stays plain text. The engine keeps no text, logs none and returns only byte
ranges of the label, so the answer is not an input to anything it does. This is
property-tested for every label shape against arbitrary answers.

The recognizer works on what is printed, so it behaves the same through `ssh`,
containers, WSL and ConPTY, where the local terminal cannot see whether the
remote side turned echo off.

**Icon.** A prompt that is waiting (nothing after the label) or plainly worded as
a request also gets one icon: a lock for a secret, a shield for a code, a person
for a username. It is drawn in the frame the renderer paints, in an empty cell
three columns after the last printed character, with the label's ink. It is never
written to the terminal grid, so copy, search and scrollback are unchanged. It is
skipped when the cell is not empty (a program painted there, or the row is too
narrow) and when `[presentation.structure] icons = false` or `headings = false`.
A printed fact such as `Password: hunter2` is styled on its label only and gets no
icon.

## Adding or changing a rule

1. Put a fictional, representative screen in
   `automexia-ui-model/tests/fixtures/output_structure/<name>.txt` (no real
   hosts, users or paths).
2. Change the rule in `shapes.rs` (a token) or `lines.rs` (a line shape).
3. Add an explicit assertion to `tests/output_structure_rules.rs` for the shape
   and, if prose could be mistaken for it, a negative in `prose.txt`.
4. Run `AUTOMEXIA_UPDATE_GOLDEN=1 cargo test -p automexia-ui-model --test
   output_structure_corpus` and review the `.golden` diff row by row.
5. Run the property tests and the `output_structure` benchmark group in
   `apps/automexia-terminal/benches/automexia_services.rs`.

Prefer a rule that is wrong *quietly* (leaves text plain) over one that is
wrong loudly: a missed color costs nothing, a wrong one erodes trust.

## Research that shaped the rules

Adopted from tools people already like:

* **Rich's `ReprHighlighter`** and **bat/delta**: ordered, token-shape
  recognizers mapped to semantic style names through a theme; word-level
  precision rather than whole-line paint.
* **lnav** and **hl**: level words by case and position, timestamps muted,
  `key=value` (logfmt) labels.
* **clig.dev**: color with intention, never alone (pair with weight or symbol),
  important information last, plain when not a terminal.
* **Cargo / Homebrew / pnpm / Terraform**: a status verb column, `==>` headings,
  status glyphs.
* **rustc / miette diagnostics**: `-->` locators, numbered gutters, caret runs,
  `error[E…]` and `help:`/`note:` labels.
* **Warp blocks, WezTerm and OSC 133 semantic zones**: prompt and output
  boundaries limit what a pass may read.
* **NO_COLOR and the monospace TUI color guidance**: semantic roles, contrast
  checks, graceful monochrome.

Rejected, with reasons:

* Per-command profiles (grc/rgrc): break on any tool not listed.
* Reformatting or pretty-printing (JSON reflow, histograms, timelines):
  would change the text users copy.
* Collapsible groups and folding (GitHub Actions `::group::`): needs grid
  folding and breaks copy fidelity.
* Inserting spacing rows: changes row mapping, scrollback and selection.
* User-defined regex rules: unbounded cost and a ReDoS surface; a possible
  bounded follow-up.

## Verification

* `automexia-ui-model/tests/output_structure_corpus.rs`: 16 reviewed corpora,
  prose negatives, padding invariance.
* `automexia-ui-model/tests/output_structure_rules.rs`: rule-level behavior and
  past regressions.
* `automexia-ui-model/tests/output_structure_properties.rs`: well-formedness,
  determinism, reuse, padding, control characters, budgets.
* `apps/automexia-terminal/src/grid_structure_tests.rs` and
  `renderer/output_snapshot_tests.rs`: soft-wrap projection at every width,
  ownership order, selection precedence, switches and damage, alternate screen.
* `credential_*` rules in `output_structure_rules.rs` and the answer-never-styled
  property in `output_structure_properties.rs`; `a_credential_*` and
  `an_echoed_answer_*` in `grid_structure_tests.rs`: icon placement, switches,
  soft wrap, occupied cells, and the snapshot owner's repaint behavior.
* `output_structure` group in `automexia_services.rs`: engine cost per screen.
* `preview` test in `grid_structure_tests.rs`: renders the corpus screens through
  the production classification, background, glyph and CPU raster paths with the
  engine off and on in a dark and a light built-in theme, and asserts that no
  glyph moves; the only addition is a credential prompt's icon. Set
  `AUTOMEXIA_OUTPUT_PREVIEW_DIR` to an existing directory to
  write side-by-side before/after PNGs for review.
