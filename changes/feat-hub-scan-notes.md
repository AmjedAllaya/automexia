Added

- The Connection Hub now shows what an SSH scan left out on purpose. The scanner
  reads OpenSSH configuration without evaluating it, so conditional `Match`
  blocks, `ProxyCommand`, `LocalCommand` and `RemoteCommand` directives, include
  cycles and includes that leave the chosen folder, go through a symbolic link or
  use `$` or `%` are skipped, and the Hub used to discard those diagnostics, so a
  missing host looked like a bug. After a scan the status line says how many items
  were skipped and a **Scan notes (N)** button (**Notes (N)** in a narrow window,
  key `D`) opens a modal panel that lists each kind with the folder and name of
  the chosen file and a count. Nothing is changed or run, no path, file content or
  host name is shown, line numbers are left out because they can belong to an
  included file, and at most sixteen kinds are kept with the rest counted. The
  notes live in memory only, are replaced by the next successful scan, are kept
  when a scan fails, and are offered only while the results are showing. Tests
  cover the grouping, the bounds and the hostile-text cleaning, the worker keeping
  the notes across a failed scan, the controller (wheel and cursor ownership,
  inert while anything else owns the Hub, accessibility tree), the layout (a
  distinct footer target that never covers another control, a modal panel with one
  way out) and the key on Latin and non-Latin layouts.
