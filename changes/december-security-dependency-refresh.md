Security

- Update Wasmtime to 48.0.11, `serde_json` to 1.0.157 and `curve25519-dalek`
  to 5.1.0 for the advisories reported by CI, and replace the yanked
  `pin-project-lite` 0.2.17 with 0.2.19. The workspace now requires at least
  Wasmtime 48.0.11 and `serde_json` 1.0.157.
