Fixed

- Build the Windows x86_64 installer's packager from its locked Cargo source
  instead of a prebuilt third-party download that needed the runner image's
  `unzip`. A newer hosted Windows image dropped that tool, which failed the
  0.0.5-alpha Windows package jobs, so no installer for that release was
  published and the previous alpha stayed the newest download. Windows ARM64,
  which never runs that packager, no longer installs it.
- Check WSL when several distributions are registered, as Docker Desktop causes.
  A plain `wsl` is now checked against the distribution `wsl.exe` marks as its
  default instead of being skipped without a message.
- Stop offering **Install eza** when APT has no `eza` package to install, as in
  a new distribution whose package lists are empty and in releases that never
  carried it. WSL setup now says to run `sudo apt update` and check again.
- Recognize an `eza` installed by hand in `~/.local/bin`, `~/.cargo/bin`,
  `/snap/bin` or Homebrew's Linux folder, which the setup check's bare `PATH`
  could not see.
