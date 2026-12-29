# Dependency trust review: late December patch refresh

The grouped Cargo update takes four patch releases in the root lockfile:
`objc2` 0.6.5, `rustix` 1.1.7, `thiserror` 2.0.24 and `thiserror-impl` 2.0.24.
No `Cargo.toml` requirement changes. The `rustix` floor for `libc` was already
met by the lockfile. The four compatibility exemptions follow only these exact
releases and replace the superseded entries.

The update also offered `async-io` 2.7.0 and `notify` 9.0.1. Both require
`windows-sys` 0.101, which would put a second generation of that crate in the
graph, so this refresh keeps `async-io` 2.6.0 and `notify` 9.0.0. The duplicate
policy in `deny.toml` is unchanged.

## Evidence checked

The published sources of each old and new release were compared.

- `thiserror` and `thiserror-impl`, published by `dtolnay`: two parsing fixes in
  the display format attribute, new tests and updated test output. No new
  `unsafe` code.
- `objc2`, published by `madsmtm`: a fix for a miscompilation on Apple targets,
  where a tail call could make the runtime retain the wrong object. The change
  is to the inline assembly of `Retained::retain_autoreleased`, plus tests.
- `rustix`, published by `sunfishcode`: fixes to system call wrappers (zeroed
  output buffers, checked raw error numbers, bounded socket path reads, no
  symbolic link following for shared memory objects), Redox support and a wider
  `windows-sys` range. The build script is unchanged, and the renamed internal
  `runtime` module has identical contents. The changes add no network access,
  environment reads or process launches.

Cargo Vet and Cargo Deny pass on the new lockfile. This comparison reviewed the
changes between the releases, not either release as a whole, so the entries stay
exemptions and are not recorded as audits.
