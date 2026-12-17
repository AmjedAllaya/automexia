Changed

- A failed command's result now names its exit code beside the failure symbol,
  such as `×  exit 127  18ms`, so the symbol alone no longer hides which failure
  it was. Success and unknown outcomes are unchanged. The new **Exit code on
  failure** switch (Command timestamps, or `failure-exit-code = false` under
  `presentation.timestamps`) restores the symbol-only result; the existing **Exit
  code** switch still shows the code of every command. The code never makes a
  result appear that the status and duration switches already hide.
