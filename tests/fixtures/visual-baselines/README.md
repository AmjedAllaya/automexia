# Controlled visual references

Each runner-named JSON file binds that runner's reviewed scenes to its actual
platform and OS release, font digests, scale, configuration, source commit and
physical geometry. Every file covers all 25 settings surfaces. Linux receipts
name the distribution release (`ubuntu-24.04`), not the hosted runner's kernel
build, which changes without changing pixels.

The reference images are not in this repository. They live as
`images/<sha256>.png` in a separate public store, which deduplicates identical
images. `tools/ci/visual-baseline-store.json` pins one commit of it, and
`python tools/ci/visual_store.py fetch` downloads that commit into the ignored
`artifacts/visual-store` directory and verifies it against these receipts.
These are production CPU raster fixtures, not native compositor, physical
display, screen-reader or IME certification.

CI uses `tools/ci/visual_quality.py` and the existing Rust `visual-diff` owner.
It requires every reference, exact compatible identities and geometry, zero
changed pixels or channels, and all deliberate-defect checks. Missing or
incompatible references fail. CI never creates or approves replacements.

To review an update, inspect the complete candidate inventory, source identity,
test results, mutation results, representative full-resolution screenshots and
any expected/actual/diff artifacts. Explain intended differences before changing
a reference. Keep platform and font differences separate from product defects.
Never approve a reference that preserves a known defect or incomplete run.

Reference PNGs may be losslessly recompressed for repository size. Verify every
decoded RGBA pixel remains identical with the strict comparator, then bind the
stored PNG's digest in its receipt. This must not resize images, remove alpha,
quantize colors, mask regions or change comparison tolerances.

Refresh a platform from the candidates its failed native job retained with
`python tools/ci/refresh_visual_baselines.py`; the
[testing guide](../../../docs/TESTING.md#refreshing-reviewed-references-after-a-deliberate-pixel-change)
has the exact steps. Platforms that cannot be refreshed keep their receipts.

Only fictional terminal content and test configurations belong here. Store
native desktop captures and potentially identifying diagnostics privately. See
[the visual testing guide](../../../docs/TESTING.md#bound-visual-captures-and-deliberate-defects)
for coverage, commands and evidence limits.
