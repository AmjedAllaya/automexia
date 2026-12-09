Changed

- Make the WSL startup check (`automexia shell-integration doctor --wsl
  --startup`) say what to do about the boot services that most often dominate a
  cold start. When Docker or containerd takes a second or more it suggests
  starting Docker on first use through `docker.socket`, and when a
  `wait-online` service holds boot it names that unit and the command that
  skips the wait. Any other slow service still gets the general advice, and the
  check still changes nothing on the machine.
