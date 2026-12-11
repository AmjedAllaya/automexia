Added

- Added `amx cd [place[/subfolder]]`: type `desktop`, `home`, `downloads` and other
  place names instead of a full path. Windows known folders (including a Desktop
  that OneDrive moved), Linux user directories (including localized names) and
  macOS standard folders are asked at run time; Windows-backed WSL reaches the
  Windows folders through the drive mount and keeps its own home. The Bash, Zsh,
  Fish and PowerShell `amx` functions enter the folder; `--print` prints it for
  scripts and Command Prompt. No history, cache or stored data is added, and
  nothing runs at startup or at the prompt. Command Prompt has no one-step form
  yet. See the places guide and ADR 0108.
