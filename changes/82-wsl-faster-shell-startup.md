Changed

- The Bash and Zsh integrations start faster in WSL. They no longer run
  `uname` on Linux, and they leave the Windows `PATH` folders out when they
  look for `eza`.
