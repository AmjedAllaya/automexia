Changed

- On Windows, typing exactly `wsl --shutdown` at an integrated PowerShell prompt
  in Automexia now ends Automexia's own hold on WSL, the hidden `cat` process
  and the background helper, before the command runs, so neither is among what
  WSL has to stop, and nothing warms WSL again until you next use WSL in
  Automexia. The stop still takes as long as the distribution needs; the
  troubleshooting page explains why it takes longer while keep-warm keeps a
  distribution running and how to time it with keep-warm off.
