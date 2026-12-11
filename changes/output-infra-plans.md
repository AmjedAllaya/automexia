Added

- Infrastructure plans are easier to read. The comment above each resource
  colors what will happen (`will be created` green, `will be updated in-place`
  amber, `will be destroyed` and `must be replaced` red), the `+`, `~`, `-` and
  `-/+` symbols inside a plan take the same colors, `(known after apply)` is quiet,
  the summary colors each count (`Plan: 2 to add, 1 to change, 2 to destroy.`,
  `Resources: 2 added, 1 changed`), and apply progress names the phase
  (`Creating...`) and marks `Creation complete after 12s` as done. See
  [Readable output](../docs/user-guide/readable-output.md).
