Changed

- Pull request CI now runs the native Linux UI regression (with the image
  rendering regression) and the reviewed visual baseline as their own jobs beside
  the Rust quality job instead of after it, so the three run at the same time and
  the longest one sets the wait. Every step still runs with the same commands and
  limits, `Native Linux UI and image rendering` and `Linux visual baseline` are
  new required checks, and the release-candidate Windows coverage waits for all
  three. See `docs/CI-ASSURANCE.md`.
