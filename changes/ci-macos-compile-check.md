Changed

- Check on every pull request that the whole workspace compiles natively on
  macOS. Linux never compiles code behind `cfg(target_os = "macos")` or
  dependencies scoped to macOS, so a macOS-only build break could merge with
  every check green. The new `macOS compile check` runs
  `cargo check --workspace --all-targets --locked` on the arm64 `macos-26`
  runner and is a required check in the repository protection contract.
