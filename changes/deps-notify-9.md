Changed

- Updated the file watcher dependency `notify` to 9.0.0. The SSH inventory and
  quick-action watchers map the new watch-start failure and any future error
  kind to fixed redacted labels, and the supply-chain baseline follows the new
  packages. See `supply-chain/reviews/2026-12-notify-9.md`.
