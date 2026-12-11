Added

- A typed Quick Action can now name the columns of a table whose rows it applies
  to (`table_row`, with `bindings` and optional `requires`), and take its values
  from a row's cells. Cells are quoted for the shell like any typed value, and
  such an action can only insert or copy, never run. This adds the format,
  validation and matching; offering these actions from the table viewer follows.
  Documents without the section are unchanged, and older builds reject one that
  has it, so export and remove the section before a downgrade.
