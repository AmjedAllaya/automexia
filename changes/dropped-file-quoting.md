Security

- A dropped file's path is now quoted for the shell in the pane. Before, on
  Windows a name with spaces was broken apart, and a name with a character such
  as `&` or `;` could run a command. A name with a line break or another control
  character is no longer inserted.

Fixed

- Dropping a file on a WSL pane inserts its path under `/mnt`.
