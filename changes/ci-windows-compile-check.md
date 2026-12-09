Changed

- Check on every pull request that the whole workspace compiles natively on
  Windows. Linux never compiles code behind `cfg(windows)` or dependencies
  scoped to Windows, so a Windows-only build break could merge with every check
  green. The new `Windows compile check` runs `cargo check --workspace
  --all-targets --locked` and is a required check in the repository protection
  contract.
