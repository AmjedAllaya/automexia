Fixed

- The Connection Hub's OpenSSH scan now reads configuration the way OpenSSH does.
  `HostName = example.com`, `Host=alias` and `User =name` no longer produce a
  host called `=` or a host name of `=`; a backslash is kept unless it escapes a
  quote, a backslash or a space (`User CORP\jdoe` was read as `CORPjdoe`);
  single quotes group arguments; a `#` inside a value is no longer a comment; a
  file saved with a byte order mark keeps its first `Host` line.
- Includes behave like OpenSSH. A relative `Include` inside an included file is
  resolved against the folder of the file you chose, `~/` works inside `.ssh`, a
  file included by several `Host` blocks applies to each of them, and the
  `Host` or `Match` line an included file ends with no longer captures the
  includer's following lines or hides the hosts that come after it. A folder
  whose name contains `[`, `]`, `*` or `?` is no longer read as a pattern, and a
  subdirectory matched by `Include conf.d/*` is ignored instead of stopping the
  scan.
- An `Include` that points outside the chosen folder, through a symbolic link, or
  at a variable such as `$HOME` is skipped with a diagnostic instead of failing the
  whole scan, so a single include of another tool's file no longer leaves the Hub
  empty. Nothing outside the chosen folder is ever read.
