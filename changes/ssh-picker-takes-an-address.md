Added

- The SSH picker (`Ctrl+Shift+J`, `Cmd+Shift+J` on macOS) takes an address as well as a search. Type
  `deploy@web.example.com` or paste a whole `ssh` command and press Enter, even before anything is
  saved. `Ctrl+N` (`Cmd+N`) saves it with the form already filled in, and `Ctrl+E` (`Cmd+E`) changes
  the highlighted saved server. Both keys work in the Connection Hub too. See
  [SSH connection picker](../docs/user-guide/connection-hub-and-ssh.md#ssh-connection-picker).

Changed

- Enter in the SSH picker puts the server's command at your prompt in one step; you press Enter there
  to connect. Right shows the details that Enter used to show. A server tagged `production` still
  shows them first.
- The SSH picker puts the best name first, then the servers used last, and finds words in any order.
- In the form for a saved connection, Enter in a text field saves, the name is optional, and a pasted
  `ssh` command fills every field.

Fixed

- Searching the Connection Hub no longer matches the hidden identifiers of saved connections.
