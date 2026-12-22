Fixed

- Name the current source repository, `AmjedAllaya/automexia`, everywhere the
  former name was still pinned. The Linux Early Access authorizer compared the
  live repository with the former name, so it would have refused every release;
  it now pins the current name and rejects the former one. The documentation
  link in the application and in new configuration files, the security-report
  link, the package metadata and the release trust policy follow it, and a test
  fails if any live file names the former repository again.
