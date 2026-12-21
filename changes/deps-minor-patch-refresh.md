Changed

- Refreshed 69 locked dependencies to their latest minor and patch releases,
  including `wide` 1.8, and moved the supply-chain baseline with them. The
  sugarloaf CPU renderer uses `wide`'s `from_array` lane constructors, and new
  tests pin the SIMD fill and glyph blend to the scalar reference. See
  `supply-chain/reviews/2026-12-minor-patch-refresh.md`.
