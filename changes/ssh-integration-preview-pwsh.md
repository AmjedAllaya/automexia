Fixed

- `automexia ssh-integration inspect --shell pwsh` is now accepted. The status
  report and the `+ssh` wrapper already list `pwsh` (PowerShell 7) as a supported
  remote shell, but the read-only preview command only knew `powershell`, so
  previewing a PowerShell 7 session failed with an invalid-value error.
