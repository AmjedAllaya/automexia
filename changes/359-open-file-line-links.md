Fixed

- Activating a `file:line` or `file(line,column)` position in terminal output now opens that file at that line in your editor instead of doing nothing, on the same editor as `amx edit` or your own `open-file` command under `[hints]`. Positions only open existing files on this computer and never reach the platform's default handler. Clicking a link also works after wide or multi-byte characters and on wrapped lines.
