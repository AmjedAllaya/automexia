Added

- Added `amx cd [place[/subfolder]]`: type `desktop`, `home`, `downloads` and other
  place names instead of a full path. Windows known folders (including a Desktop
  that OneDrive moved), Linux user directories (including localized names) and
  macOS standard folders are asked at run time; Windows-backed WSL reaches the
  Windows folders through the drive mount and keeps its own home. The Bash, Zsh,
  Fish and PowerShell `amx` functions enter the folder, and Command Prompt gets
  an `amxcd <place>` macro that does the same without changing how `amx` reads
  its arguments; `--print` prints the folder for scripts. No history, cache or
  stored data is added, and nothing runs at startup or at the prompt. See the
  places guide and ADR 0108.
