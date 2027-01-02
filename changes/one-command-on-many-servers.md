Added

- Run one command on several servers at once: `amx connect web-01,web-02 uptime`, or
  `amx connect tag:web uptime` for every server with a tag. Each line carries its server's name.
  `--group` shows equal outputs once, so the server that differs stands out, and `--parallel 1
  --stop-on-failure` goes through them one by one. A list with a production server asks first. See
  [Run one command on several servers](../docs/user-guide/connection-hub-and-ssh.md#run-one-command-on-several-servers).
