Added

- A colon-joined list of rooted paths (`PATH=/usr/local/bin:/usr/bin:/bin`, a
  volume mapping `-v /host/data:/data`) reads as one path value.

Fixed

- `env`, `export` and similar output no longer colors a whole assignment such as
  `HOME=/home/user` as a path. The name is a label and the value is a path, like
  every other `key=value` pair. See
  [Readable output](../docs/user-guide/readable-output.md).
