Fixed

- The Windows shell integration installer and uninstaller no longer change a
  signed PowerShell profile, which broke its signature. They say which lines to
  add or delete, so that you can sign the profile again. See
  [Windows PowerShell profiles](../docs/SHELL-INTEGRATION.md#windows-powershell-profiles).
