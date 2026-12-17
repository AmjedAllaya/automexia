Added

- On Windows, `automexia shell-integration doctor --wsl --startup` times a
  WSL launch and shows where the time goes: the systemd boot and the wait for
  your login session, the slowest services, Windows `PATH` lookups, and your
  shell's startup, with its slowest lines in Bash 5. It ends with what would
  help most and changes no settings.
