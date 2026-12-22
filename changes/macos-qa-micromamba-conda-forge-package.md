Fixed

- The Intel macOS shell prerequisite step of the native QA jobs bootstraps
  micromamba from the pinned conda-forge package instead of a GitHub release
  asset. The asset behind the previous pin was re-uploaded with different
  content, so its SHA-256 check failed and the `Controlled raster (macos-26-intel)`
  job could not pass, which blocks the first alpha workflow. The installer now
  downloads the immutable package, verifies the SHA-256 of the package and of
  the `bin/micromamba` member, extracts only that regular file with a bounded
  read, and fails closed on a mismatch, a missing member or an unreadable
  archive. Tests cover each of those cases.
