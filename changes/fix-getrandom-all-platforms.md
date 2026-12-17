Fixed

- Fix the Windows build failing with ``cannot find module or crate `getrandom` ``
  in the agent workspace. The `getrandom` crate was declared for Unix only while
  `automexia agent policy keygen` uses it on every platform, so Linux and macOS
  built and Windows did not. It is now declared for all platforms, with no new
  dependency and no change to `Cargo.lock`.
