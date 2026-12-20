# AccessKit Windows source provenance

This directory adapts AccessKit Windows 0.35.1 (MIT OR Apache-2.0).
Registry source: <https://crates.io/crates/accesskit_windows/0.35.1>.
Archive SHA-256: `ce63f35d6bdcf59f26b76b3379063f738e6412cef46999cc772d46aa3de35adb`.
Upstream source revision: `ce8164ba92995cfa86005b6259115e08c8244253`.

Production source and upstream tests were copied from that verified archive.
The archive omits its referenced license files; LICENSE-APACHE, LICENSE-MIT and
LICENSE.chromium are included here from the exact upstream revision above.
The Chromium-derived node implementation retains its BSD notice.

Local changes:

- Check the COM implementation identity of incoming text ranges before reading
  their state; reject foreign providers and preserve cross-tree rejection.
- Handle the full signed movement range without overflow and stop when a text
  position cannot advance.
- Honor native GetText limits in UTF-16 units without splitting surrogate pairs.
- Reject malformed, null, oversized, undeclared and read-only value changes before
  dispatch; reject non-finite numeric values. Text input is bounded to 8192 UTF-16
  units at this adapter boundary.
- Return element-not-available when window coordinate lookup fails during teardown.
- Avoid recursive acquisition of the same range read lock when comparing its
  endpoints.
- Retain upstream tests, with regressions for these boundaries. The focus fixture
  requires foreground ownership before and after its observations; it retries
  only desktop ownership loss, at most three times, and never retries a provider
  disagreement while its window remains foreground. The test client temporarily
  attaches to the foreground input queue only for activation and always detaches
  before UIA observation. Windowing tests use Automexia's existing versioned
  rio-window fork; this does not add a second window owner.
- Disable publication and scope dependencies/source to Windows so the workspace
  remains buildable on other platforms.

The adapter is ported from the `windows` 0.62 bindings to `windows` and
`windows-core` 0.101, the generation `rio-notifier` and `process-wrap` 11 now use,
so the first-party Windows code shares one set of COM bindings. The generated
`_Impl` wrappers now dereference to the implementing struct, so the text-range
methods name that struct directly instead of reading a `this` field, and the
helper that unwraps an optional interface argument takes the new `InRef`
projection. The identity check that rejects foreign text-range providers still
goes through `cast_object_ref`, which keeps returning E_NOINTERFACE for them.
Test code formats `BSTR` through `display()`. UIA method signatures, error codes
and locking are unchanged. wgpu-hal, gpu-allocator and cpal still use the
previous `windows` generation, so `deny.toml` records the duplicate with its
reason.

This local package is not the unmodified registry package and must not receive
its registry audit. All transitive registry dependencies keep their existing
review requirements. Native UIA tests are separate from Narrator/NVDA usability,
macOS AX and Linux AT-SPI certification. This local crate remains unpublished.

Run `cargo test -p accesskit_windows --lib -- --test-threads=1` on an unlocked
Windows desktop; the Native accessibility API assurance workflow runs it on a
hosted Windows runner. Update/replace this override only after rerunning the boundary
regressions, reviewing the replacement source, and verifying native behavior.
