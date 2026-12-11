# ADR 0110: Table row actions on Quick Actions

- Status: Accepted and implemented: the schema, validation, matching and
  expansion, and offering these actions from the table viewer.
- Scope: An optional `table_row` binding on a Quick Action, and how the table
  viewer offers it

## Decision

A Quick Action may carry an optional `table_row` binding. It scopes the action
to tables whose header has certain columns, and names the column whose cell
fills each placeholder. The action then offers itself for a row of such a table
with the placeholders already filled, and the user reviews and inserts it
exactly like any other Quick Action.

```toml
[actions.table_row]
requires = ["Ready"]            # extra header names that must exist
bindings = [
  { placeholder = "pod", column = "NAME" },
  { placeholder = "namespace", column = "NAMESPACE" },
]
```

The binding adds no new way to run anything. It reuses the existing owners:

- **One store, one schema.** The binding is one more field of the existing
  `QuickAction`. There is no second action file, index, editor or review.
- **Typed arguments only.** A bound action must use a `typed-argv` template, so
  every cell goes through `expand_for_shell`, which quotes each value for the
  target shell (PowerShell, Bash, Zsh, Fish or CMD) and refuses control and
  direction characters, over-long values and values the shell cannot carry. A
  raw insert template has no placeholders and cannot be bound.
- **Insert or copy, never run.** Execution must be `insert` or `copy`. Exact
  launch and workflows are refused. Nothing adds Enter (ADR 0015); running a
  workflow still needs its own explicit consent (ADR 0091).
- **The user's own text.** Only `user` and `imported` provenance may carry the
  binding. Built-in packs, provider actions and workspace tasks may not, so
  content that a repository or a remote can publish cannot gain a way to read
  the screen.
- **Public values.** Secret-reference placeholders cannot be bound. A table
  cell is screen text, never a credential.
- **No aliases.** An action with a binding cannot project a shell alias.

## Matching

Names compare without case and without surrounding or repeated whitespace. An
action matches a header when every bound and every required column appears
exactly once. A header that repeats a needed name does not match, because the
action cannot tell which cell its author meant. `requires` separates tables that
share the bound columns, such as pods and services that both have NAME.

The header is matched by names, not by position or by its full text. Adding
`-o wide` or `-A`, which add columns, keeps the action working; renaming a
needed column stops it, visibly, by not offering the action.

A cell that says "no value" the way command-line tools print it (empty, `-`,
`--`, `<none>`, `<unknown>`, `<nil>`, `n/a`) binds nothing, so the placeholder
uses its default or its prompt, and a required placeholder without a value
fails review. A marker is never inserted as an argument.

## Offering the actions from the table viewer

In the focused table viewer, Enter (or the Row actions button) asks for the
actions of the row under the cursor, but only for a table with header evidence,
because the actions name columns.

- **One list, one review.** The viewer copies out the header and the row's cells
  and closes. The existing Quick Actions list opens with the search restricted
  to actions whose binding matches that header. Choosing one binds the cells to
  its placeholders, asks for the rest through the existing prompts, and uses the
  existing review, second confirmation, insertion and copy. There is no second
  list, review or insertion path.
- **Filtered before it is bounded.** The match is applied inside the index
  search to each action that would win, before the 128-result bound, so a crowded
  index cannot push a matching action out of the list. A shadowed action stays
  shadowed. The search runs on the existing worker; the viewer does no I/O.
- **Route-bound.** The cells belong to the pane and shell scope they were read
  from. If the scope changes while the list is open, the row is dropped and the
  ordinary list shows, so cells from one pane are never offered to another.
  Insertion still goes to the current pane after the existing scope check.
- **Never automatic.** Enter only lists actions. Nothing is inserted, copied or
  run until the user chooses **Insert without Enter** or **Copy** in the review.
- **Nothing to offer is said plainly.** Everyone starts with no row action, so
  the empty list says that a `table_row` section on a typed action offers one.
- **One definition of empty.** The explorer's "empty sorts last" and a row
  action's "no value" use the same list of markers, owned by Quick Actions.
- **Back goes to the terminal.** Opening the list closes the viewer, as insert
  does, so Escape leaves for the terminal and the viewer is opened again to pick
  another row. Keeping the viewer under the list would need a second modal owner.

Authoring is by the portable actions file and `automexia actions import`. The
in-app editor edits an existing action in place and so keeps its `table_row`,
but it has no field for it yet; that is a later change.

## Why not the alternatives

- *A separate row-action file.* It would duplicate the store, revision protocol,
  import and export, editor, review and quoting.
- *`{column}` text inside a raw insert action.* A raw action is inserted as
  written, so a cell could carry shell syntax into the command line. Quoting
  needs the typed arguments.
- *An exact full-header signature.* It breaks on every added or reordered
  column.
- *Expressions or regular expressions over cells.* A second language to review,
  fuzz and document, with nothing to show for it that a column name does not
  already give.

## Compatibility and rollback

The document stays schema 1, as ADR 0091 did for workflows. The new key is
optional and skipped when absent, so a document without table row actions is
written byte for byte as before and every existing document loads unchanged.
Unknown keys inside the binding are refused, not ignored.

An older build rejects a document that contains the new key (schema 1 documents
refuse unknown fields), and keeps its last known good copy. To downgrade, export
the actions, remove the `table_row` sections and import them again; the
actions then work as ordinary typed actions. Nothing else is stored.

## Limits

At most 32 bound columns (the placeholder limit) and 32 required columns per
action, 128 bytes per column name with no control or direction characters,
unique required names, and one column per placeholder. A column may fill several
placeholders. Existing document, string, argument and expansion limits apply.

## Evidence

Contract tests cover the schema round trip, byte-identical output without the
key, legacy documents, unknown keys, every refusal above, matching by name
(case, spacing, missing, repeated and short-row cases), and expansion with each
shell's quoting, including hostile cells. A property test checks that for any
cell a successful Bash, Zsh or PowerShell expansion is exactly one shell word
that reads back as the original cell. A benchmark measures matching a 64-column
header and binding and expanding 32 columns.
