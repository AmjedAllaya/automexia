Added

- Open and save servers from the prompt. `amx connect add web-01 deploy@web.example.com` saves one,
  and so does a whole command: `amx connect add ssh -p 2222 deploy@web.example.com`.
  `amx connect web-01` opens it, the start of its name is enough, and `amx connect` alone lets you
  choose, the last used first. `amx connect web-01 uptime` runs one command there. They are the
  same servers as in the Connection Hub. See
  [Save and open servers from the prompt](../docs/user-guide/connection-hub-and-ssh.md#save-and-open-servers-from-the-prompt).

Fixed

- The Connection Hub and the SSH picker show servers that another running copy of Automexia saved,
  without a restart.
