Fixed

- Automexia running inside a Flatpak sandbox no longer starts the host login
  shell with `TERM=xterm-automexia` unconditionally. It asks the host whether it
  has that terminfo entry and otherwise starts the shell with `xterm-256color`,
  so `clear`, `less` and `vim` on the host no longer report an unknown terminal.
  A `TERM` set through `env-vars` is now honored there too.
