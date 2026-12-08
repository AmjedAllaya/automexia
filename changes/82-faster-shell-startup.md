Changed

- New Bash, Zsh and Fish shells, including WSL shells, start faster inside
  Automexia. The shell integration encodes its prompt metadata in the shell
  itself instead of starting a `base64` and `tr` pipeline for each value.
