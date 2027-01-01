Fixed

- A command that fails now says why in one sentence. Before, it printed the
  internal form of the error, such as `Error: Custom { kind: NotFound, ... }`.
- `--list-keybinds` writes shortcuts as `ctrl+shift+v`, and `--explain ctrl+shift+v`
  finds them in the Automexia profile too.
- `amx find` and `amx explain` name the tool that is missing.
- The agent hook commands print ordinary Windows paths, without a `\\?\` prefix.
- `--write-config` no longer prints a log line.
