Added

- `tools/ci/changelog_assemble.py` assembles the fragments in `changes/` into one `## [version] - date` section of `CHANGELOG.md` and removes the consumed fragments. It needs no signing credentials, compiler, network or clock, so the weekly release train and the stable release share one implementation. `--dry-run` previews the section, `--check` verifies a version is assembled, `--json` reports the counts per category, whether anything is user-visible and every `BREAKING CHANGE:` marker, and `--notes-section` prints the category groups for release notes.
- Links that fragments write relative to `changes/` (`../docs/...`) are rewritten for the changelog at the root, so the assembled file passes the repository's link check. The changelog is replaced atomically and fragments are removed only after it is written. A failed write, a fragment that cannot be removed or a fragment edited while assembling leaves the changelog and every fragment as they were.

Changed

- `cargo xtask changelog assemble` delegates to the tool, and `cargo xtask release` now only verifies that the version is already assembled and no fragment remains, instead of assembling the changelog itself and then stopping.
- The repository validation fails a pull request whose changelog fragment is malformed (unknown category, no bullet list, text outside the list, byte-order mark, Windows line endings, control or bidirectional characters), so the release that assembles it never fails on it. `changes/README.md` documents the format.

Fixed

- A fragment that covers more than one category is split by category when assembled; the earlier Rust assembler copied the second category line into the first category's list as plain text.
