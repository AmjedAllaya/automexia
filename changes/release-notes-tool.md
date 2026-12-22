Added

- Add `tools/ci/release_notes.py`, which drafts the release notes of a version from a fixed template and the changelog fragments and refuses a draft that still carries a `DRAFT` marker, a missing or reordered section, an edited download, signing or key section, a relative link, a local path or an oversized file. Each release now has its own file under `docs/public-release/notes/`, the publisher reads the file for the version it publishes, and `version_bump.py set --from-release-notes` takes the Debian changelog bullets from the reviewed highlights.
