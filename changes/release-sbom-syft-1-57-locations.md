Fixed

- The release workflow accepts the SBOMs that Syft 1.57 writes. That version
  names scanned files by their path inside the virtual scan filesystem (for
  example `/Cargo.lock` and `/packages/NAME`) instead of the host path and
  marks the scanned directory itself as analyzed, so the unsigned first alpha
  run stopped at SBOM preparation with a location outside the approved scan
  inputs. Preparation now reduces both spellings to the same approved relative
  names and still rejects every other rooted path, and the shared SBOM check
  accepts the directory entry whichever way the scanner marks it. Tests cover
  the rooted file names, their rejection when unapproved, and the directory
  entry.
