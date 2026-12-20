Added

- `amx cd` now takes places you name yourself. Add a `[places]` table to the user
  `amx.toml`, for example `work = "~/src/work"`, then `amx cd work`, `amx cd
  work/api` or `amx cd wo`. A place of yours replaces a built-in name, `~` is the
  home of the shell that asks (the distribution's home in Windows-backed WSL), and
  a drive path in WSL opens through the drive mount. The file is read only when
  you run the command and Automexia never writes it. If it is invalid, the
  built-in places keep working and `amx cd` says yours are not loaded. `amx.toml`
  is now read by one shared reader for `amx edit` and `amx cd`; `editor` is
  optional, so every file that was valid stays valid. See the places guide and ADR
  0112.
