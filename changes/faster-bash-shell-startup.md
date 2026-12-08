Changed

- New Bash shells, including WSL Bash, start faster inside Automexia. The shell
  integration encodes its prompt metadata in Bash instead of starting a
  `base64` and `tr` pipeline for each value.
