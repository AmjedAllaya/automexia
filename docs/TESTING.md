# Testing

## Keyboard hyperlinks

```text
cargo test -p automexia-terminal --bin automexia --locked keyboard_links -- --nocapture
cargo test -p automexia-terminal --bin automexia --locked keyboard_links_benchmark -- --ignored --nocapture
python tools/ci/check_feature_test_reinforcement.py
python tools/ci/test_feature_test_reinforcement.py
```

The first command runs real-parser, keyboard-policy, default platform-table,
resource-bound and controlled preview-pixel regressions. The benchmark is
explicitly ignored by ordinary tests: require its actual nonzero test count and
correctness assertions. It measures capture plus 100 exact snapshot/navigation
operations, not native browser opening or compositor latency. For a fresh
fictional CPU preview, set `AUTOMEXIA_HYPERLINK_PREVIEW` to a temporary PNG target
before the first command, inspect that image and remove it after review.
Native WGPU/CPU desktop frames, browser/clipboard behavior, alternative keyboard
layouts and Narrator/NVDA/VoiceOver/Orca delivery require separate native runs.
Do not promote controlled pixels or all-platform binding tables into OS claims.

## Bounded colour setup

```text
cargo test -p rio-vt --test color_conversion --locked
cargo test -p rio-vt --lib --locked config::colors::tests
cargo test -p rio-backend --lib --locked config::
cargo bench -p rio-vt --bench vt_input --profile dev --locked -- color_setup --noplot
cargo bench -p automexia-terminal --bench automexia_services --profile dev --locked -- color_setup --noplot
```

The integration target checks literal numerical RGB/RGBA values, every channel
value, malformed Unicode, size and marker boundaries, serde defaults and a
fixed-seed independent ASCII grammar. Its thread-local System allocation counter
includes first-use and 32 repeated default/helper calls with a zero-allocation
ceiling. This measures allocation calls on that path, not whole-process RSS.
The Unicode regression reproduces the former validator/decoder mismatch before
the production fix. Correctness assertions execute inside benchmark iterations.
Use Criterion's `--save-baseline` before editing and `--baseline` afterward on
the same host, compiler, profile and feature set. These development-profile
benchmarks measure setup only; optimized builds, full window startup, native
compositors and controlled S2 evidence are separate claims.

## Bounded Quick Action scoring

```text
cargo test -p automexia-command-productivity --test quick_action_activation --locked
cargo bench -p automexia-command-productivity --bench quick_actions --profile dev --locked -- bounded_search_scoring --noplot
```

The public search path is checked against an independent indexed-scalar oracle,
literal scores, contextual Greek lowercase, missing/repeated subsequences,
word boundaries, deterministic ties and the 128-result ceiling. Fixed-seed
properties complement maximum-length ASCII and Unicode candidates and queries.
A test-only thread-local System allocator measures the largest allocation over
32 repeated searches: each allocation must fit an 8 KiB ceiling for that fixture.
This is not a total-memory or RSS ceiling. An allocating canary and unwind reset
test protect the instrumentation. The old character table exceeds this ceiling.

The existing capability-free command-productivity owner streams scalar values
using the standard library; no cache, worker, I/O or package boundary is added.
String-level lowercase remains authoritative; per-character folding can change
[context-dependent Unicode results](https://doc.rust-lang.org/std/primitive.str.html#method.to_lowercase).
Trust, session, provider and execution policies remain with their existing owners.
Benchmark iterations assert exact scores and action identities on a 1,024-action
inventory and a maximum-length candidate. Same-host setup/search measurements
do not certify native input-to-frame latency or provider/network performance.

In the application, the search worker answers whatever query is latest once its
short coalescing window closes, so a paused typist can get an intermediate
result. Its latest-query test therefore holds the worker while the queries
arrive instead of relying on how fast the machine submits them.

## Shortcut editor assurance

Current source adds palette badge double-click and contextual F2 editing. Owners
are `bindings/shortcut.rs`, `renderer/command_palette/shortcut_editor.rs`, the
application binding-only transaction and `automexia/preferences.rs`.

Run the following before a shortcut-editor change is considered ready for review:

```text
cargo test -p automexia-terminal --lib --bin automexia --locked
cargo test -p automexia-terminal --test user_preferences_restart --locked
cargo test -p automexia-terminal --bin automexia --locked benchmark_shortcut_record_validate_and_cancel -- --ignored --nocapture
python tools/ci/check_feature_test_reinforcement.py
python tools/ci/test_feature_test_reinforcement.py
cargo ready
```

The state tests exercise the live palette key/gesture owner, actual Windows,
Linux/BSD and macOS default tables, typed profiles, explicit unbind/text conflicts,
reserved and hostile keys, Enter repeat, reset/retry, stale queued edits and
tiny-to-8K geometry. Independent original-table comparisons cover every classic
mode-bit combination and all combinations of typed Search/Vi/alternate screen;
changing normal-mode Paste or split keys must neither remove nor duplicate their
existing actions in those modes. The writer test holds the real private-store lock to force a
failed write, verifies unchanged primary data, consumes the error and requires
flush to remain failed before a successful retry. A separate test process saves
the shortcut and confirms restart/reset without modifying `config.toml`.
Source-order mutation tests supplement, not replace, these behavioral oracles.
The benchmark includes correctness assertions and reports model latency only.

Native acceptance checklist (not established by a model or cross-platform table):

1. Use a disposable config root with no personal startup scripts. Build the exact
   candidate binary. Record its revision and renderer; do not change real settings.
2. Open the palette, enter Panes & Sessions, and double-click the clone-right key
   badge. First click must only select; second opens Edit shortcut, never a pane.
   Repeat with F2. Both must preserve the query, category and selection on Back.
3. Record a free combination, such as Ctrl+Shift+F9 if your environment leaves it
   free. Verify the displayed modifiers, Save, then wait for Saved. Close the
   palette and use the chord: exactly one cloned pane appears. The old default is
   no longer an alias in normal mode. Reset and verify the original mapping.
4. Retry with a conflict (for example the active palette launcher), plain text,
   Ctrl+R, modifier-only keys, dead keys, IME, paste, right/middle click and a file
   drop. No command runs or receives bytes while editing; the draft is not saved.
5. Hold Enter across recording/review, press Esc before saving, and return after
   Save. Test Reset before any draft and after a failed write, including clicking
   Reset from each keyboard focus and retrying via Enter or the primary button.
   No old candidate may replace a requested reset. Verify current/new-window and
   process-restart behavior; keep a sibling terminal input sentinel unchanged.
6. Change bindings in another window or reload the config while recording or
   with a queued save. The stale draft/receipt must not overwrite the new state.
   For an incompatible startup overlay, expect a warning and base bindings,
   not a failed terminal launch or silent deletion of the stored preferences.
7. Resize before clicking, scroll between clicks, switch focus and return. Check
   tiny, narrow and maximized windows at 100ÃƒÆ’Ã‚Â¢ÃƒÂ¢Ã¢â‚¬Å¡Ã‚Â¬ÃƒÂ¢Ã¢â€šÂ¬Ã…â€œ400% scale on CPU and WGPU. Compare
   frozen full-frame pixels with zero tolerance and inspect both images; model
   rectangles and literal CPU badge glyph tests are not full-dialog evidence.
8. With Narrator/NVDA, VoiceOver and Orca on their native platforms, check the
   dialog name, current/candidate value, conflict/save announcements, focus order,
   return focus and 200%/400% scale. A test-only semantic summary is not proof of
   OS accessibility delivery. Record each unavailable combination as external.

Keep native desktop, assistive-technology and keyboard-layout results separate
from library tests. No native editor acceptance is implied by these commands.

Shortcut coverage includes all classic catalog actions against actual platform
tables, exact mode/override guards, source-free labels, palette-only Enter, and
literal CPU glyph pixels at 100% through 400%. The palette model benchmark is separate
from native desktop input latency. See ADR 0051 for remaining native gates.

## Application performance evidence

The [performance program](../tools/renderer-benchmarks/README.md) separates
Criterion microbenchmarks from opt-in native application campaigns. It documents
startup, idle resources, input, throughput, resize, search, panes and image
measurements; pinned cohorts; raw JSON; and unavailable or noisy results.
Debug diagnostic runs do not establish release baselines. Existing S2 release
activation and regression policy remain independent.

### Application measurements on hosted runners

The controlled campaign needs its own pinned machines. To see how large startup
time, typing delay, memory, and idle and minimized work are without one, run the
"Application measurements (manual)" workflow, or
`gh workflow run application-measurements.yml --ref <branch>`. It builds the
release executable with `application-benchmarks` on hosted Linux and Windows
runners, runs `tools/renderer-benchmarks/application/hosted.py` five times per
scenario with the bundled fonts, and puts a table of p50 and p95 in the job
summary; the raw evidence is kept as an artifact for 30 days.

Read the numbers as sizes. A hosted runner is shared, has no display hardware
(Linux draws with a software Vulkan driver on a virtual X server) and differs
from the next one, so nothing is compared or gated, and memory in particular is
not what a machine with a graphics card uses. To compare a change, run the
workflow on both branches and treat small differences as noise.

`cargo dev` and `cargo automexia` build with the launch policy in
`tools/xtask/src/launch_profile.rs`: dependencies and engine crates at
`opt-level = 2`, the application crate at `opt-level = 1`, passed as `--config`
overrides for that one build so `cargo check`, `cargo test` and the CI gates keep
their cache keys. Its unit tests parse the real workspace metadata, so a renamed or
new engine crate is covered without editing a list and a missing hot crate fails
the test. To compare a launch build against the plain dev profile, run
`cargo bench --locked -p automexia-renderer-benchmarks --bench text_fit --profile dev -- responsive_fitting/shaped_draw_and_cpu_raster`
once as is and once with `--config 'profile.dev.package."*".opt-level=2'` plus the same
override for `sugarloaf` and `rio-backend`. Interactive text work measured about 344 us
per iteration unoptimized, about 60 us with the launch policy and about 13 us in the
release profile on the same runner, so the launch policy is closer to, but not the same
as, the shipped build. Set `AUTOMEXIA_LAUNCH_OPT_LEVEL=0` to confirm that a slowdown
comes from unoptimized code and not from a code regression.

## Test build optimization

`cargo test` and `cargo nextest` build the text, rasterizer, hashing and PNG
crates at `opt-level = 2`, set by `[profile.test.package.*]` in the root
`Cargo.toml`. The settings and drawing tests run that code on the CPU, and
unoptimized it dominated their time. Assertions and overflow checks stay on and
the application crate stays unoptimized. The captured frames were byte-identical
with and without the setting on Linux x86-64. A change to `sugarloaf` takes
longer to compile for tests in return. Add a crate to the list only with its test
time before and after.

A test rasterizer that fills rectangles visits `visual_quality::pixel_span` for
each one, not the whole canvas, and keeps its own pixel-centre test.

## Idle title tick

The two-second title tick used to request a frame every time, so an idle window
repainted every two seconds with nothing new to show. `router::idle_redraw`
now decides per tick: it repaints when a tab title changed, while a surface that
is decided by the clock at draw time is showing (a progress bar that expires
when its source goes quiet, the timed quit notice), and on every fifth quiet
tick as a safety net so a time-driven surface that is not listed is at most ten
seconds late and never stuck.

- `router::idle_redraw::tests` drive the policy without a clock: quiet ticks
  repaint only on the safety net, a title change or a timed surface repaints at
  once and restarts the count, a seeded random mix of signals never leaves a gap
  longer than the safety net, and an idle hour (1,800 ticks) paints 360 frames
  instead of 1,800.
- `context::title::test::the_title_refresh_reports_a_change_only_when_a_title_changed`
  pins the change report: the first refresh and a changed title report a
  change, a throttled call or an unchanged title does not.
- `renderer::island::tests::has_progress_follows_the_progress_bar_lifecycle`
  pins the progress signal that keeps timed repaints on while a bar shows and
  stops them when it is removed.

Run them with
`cargo test -p automexia-terminal --bin automexia -- idle_redraw title_refresh has_progress`.
The tests prove the frame count the policy requests; the CPU and wake-up saving
on a real idle window is measured by the application benchmark's idle scenario
(see the application performance evidence section).

## QA diagnostic privacy

Benchmark inventory prunes build, tool and private directories before entering
them; ignored-file filtering after recursive traversal is insufficient. Native
directory-operation tests keep source visits constant as cache fixtures grow,
and unreadable source directories fail the inventory instead of disappearing
from its results.
Full Python discovery names each active test in the bounded diagnostic log so a
deadline does not leave only an anonymous sequence of completed-test dots.
The documentation publication checker likewise prunes private, build and tool
roots before traversal. Its distinct root-only exclusion policy stays local;
nested public source directories remain covered, and read failures are errors.

The QA runner rejects missing, stale, empty, malformed, oversized, invalid-UTF-8,
entity-bearing and count-inconsistent JUnit reports. Reports are bounded to
100,000 XML nodes and eight nesting levels. Suite/test identities must
be unique, and reported outcomes must match actual cases. Valid failed reports
are retained as failure evidence, never converted into passing tests. The exact
previous report digest prevents a failed build from reusing an older report.
Redaction operates on XML text and attributes before serialization. Parse the
written artifact again in regressions, including CDATA and failure messages;
valid input alone does not prove that a redacted report remains consumable.
Native nextest runs use `--no-fail-fast`; retries still fail the flaky-result
gate. Ordinary QA also runs every enabled workspace benchmark in test mode;
this exercises correctness assertions, not a controlled performance comparison.
The polling benchmark requires every registration exactly once, a bounded poll
deadline and joined producer threads before the next iteration. Its timing now
includes complete worker cleanup; do not compare it to old detached-worker
numbers as if the measured workloads were identical.

Before Cargo steps, QA checks a 4 GiB minimum free-space reserve for workspace
artifacts and environment-selected target/build directories. Uncreated targets
are checked against their nearest existing ancestor. Results contain numeric
byte counts, not machine paths; insufficient or unavailable space blocks build
commands without deleting caches. The reserve is not a guarantee that a cold
build fits. Monitor long builds and use the documented storage preview workflow.

Run `python3 -m unittest discover -s tools/ci -p test_qa.py` after changing the
QA runner. Fictional-path regressions cover workspace/home precedence, case
changes, slash variants, escaped tracebacks and literal regex characters. A real
failing subprocess verifies that captured logs and command labels are redacted
while the original nonzero exit and failed verdict remain intact. Existing
output ceilings, timeout cleanup and source-identity checks remain mandatory.
Re-scan generated evidence before sharing it; a later passing run does not
clear an unexplained earlier failure.

## Native acknowledgment and private cleanup regressions

Run `cargo test -p rio-vt --test live_resize --locked -- --test-threads=1`.
The Windows fixture keeps CMD-produced output and the CMD `SET /P` editor case.
Non-echoing probes use the same buffered `Console.ReadKey` helper as PowerShell:
`PAUSE` can discard typeahead between READY and the next read. The buffered
regression queues twelve keys and compares a cumulative native receipt containing
every literal key value and ordinal, while requiring unchanged output/cursor and
successful child exit. Per-step tests independently check each acknowledgment.
The cumulative form accounts for native coalescing of rapid title changes;
accepting only the last counter would not establish exact consumed input.

Run `cargo test -p automexia-terminal --lib --locked provider_transients::tests`.
Windows coverage holds a real deny-sharing file handle across revoke and
shutdown, requires retained cleanup ownership on failure, releases the handle,
then verifies successful retry, empty records and removed private root. The
test matrix covers revoke, disable, session retirement, expiry and shutdown: handles
are immediately unusable even if file deletion fails, cleanup can retry before
the original expiry, and wrong-session/generation callers cannot retire them.
Restored file access or clock rollback must never reactivate a retired handle.
Repeated capacity/disable/shutdown cycles use exact file counts and content-free phase
checkpoints. A later pass does not explain a previously observed long filesystem
stall; retain that failure until its cause is identified. These are process and
filesystem tests, not desktop pixels or assistive-technology certification.

## Operational status colour regression

Run the focused classifier and actual grid-renderer tests:

```text
cargo test -p automexia-devops --locked
cargo test -p automexia-terminal --bin automexia --locked semantic_status_tests
```

The first exercises lifecycle/readiness matrices, status/name precedence,
conditions, container health, kind-prefixed pod names, zero-count/log-prefix
boundaries, mixed failure counts, byte limits and properties. The second covers
real fragmented VT input, visible snapshots,
issued grid glyph colours, exact CPU pixel comparison, configured colours,
explicit ANSI, disable and unchanged copied text. The pixel oracle supplies
literal expected colours independently; shared font geometry is not an
independent shaping oracle. Optional `AUTOMEXIA_STATUS_PREVIEW` writes a
fictional-data CPU capture to the selected private evidence path.

Measure against a same-host saved baseline:

```text
cargo bench -p automexia-terminal --bench automexia_services --locked -- semantic_statuses
```

These timings measure
the classifier, not native end-to-end latency. Native GPU presentation and
assistive technologies must still be checked on each claimed platform.

For a safe manual smoke test, print these literal rows in an Automexia pane
without connecting to a cluster: `batch 0/1 Completed` (cyan), `api 1/1 Running`
(green), `api 0/1 Running` (amber), `api 0/1 Init:Error` (red). In POSIX shells
use `printf '%s\n' 'batch 0/1 Completed'`; in PowerShell use
`Write-Output 'batch 0/1 Completed'`. Repeat with the other rows, explicit ANSI,
DevOps disabled, selection/copy, and the documented native display matrix.

## Shared chrome appearance

Run `cargo test -p automexia-terminal --bin automexia --locked renderer::` after
changing shared colours or palette typography. The theme tests use an independent
f64 sRGB oracle after byte quantization, dark/light/custom configuration inputs,
all shared surfaces, literal RGBA tokens and a one-channel mutation. Palette
tests retain navigation/hit geometry and measure real bundled-font key labels at
100ÃƒÆ’Ã‚Â¢ÃƒÂ¢Ã¢â‚¬Å¡Ã‚Â¬ÃƒÂ¢Ã¢â€šÂ¬Ã…â€œ400% scale, including Unicode, long shortcuts and bounded trailing widths.

The `chrome_controlled_style_specimen` test rasterizes fictional labels using
production theme tokens and the bundled font. Set `AUTOMEXIA_CHROME_PREVIEW` to an
absolute private generated PNG destination to inspect the specimen; unset it
afterward. Normal tests write no preview. This fixture is not an application or
native-window capture and does not establish rounded-corner antialiasing, GPU
pixels, native focus delivery or screen-reader behavior. Capture those separately
through the controlled native suite before making a release claim.

The existing private renderer benchmark measures bounded fitting and real-font
CPU text drawing. Token consolidation adds no runtime dependency or background
work; a fitting microbenchmark is not proof of interactive frame latency.
The xtask modal ownership guard checks shared card/shadow ownership and finite
opaque surfaces. Mutations reject competing declarations, transparent panels,
malformed, duplicate and nonfinite tokens, and reintroduced viewport fills.
Overlays must preserve the live terminal exterior. This source guard complements
runtime drawing and input/compositor tests.

The `live_terminal_backdrop` application tests inspect actual settings and table
paint calls across narrow/wide layouts, dark/light themes and scale factors.
They reject exterior paint while requiring an opaque card. The native Windows
`resize-stress-windows.ps1 -LiveBackdropOnly` mode compares exact exterior pixels,
tests live output and theme preview/cancellation, and verifies modal input.
Run a `visual-test-hooks,wgpu` build with both WGPU and `-UseCpuRenderer`;
`-ModalCaptureDirectory` keeps private frames and `-ResourceReport` stores timing
and resource samples. Twelve open/close cycles check the existing resource bounds
and a 2.5-second observed-open budget. This includes automation polling and is
not an input-to-present benchmark or a cross-machine performance claim.

Run the production settings draw-emission microbenchmark explicitly with
`cargo test -p automexia-terminal --bin automexia live_terminal_backdrop_paint_benchmark --locked -- --ignored --show-output`.
It reports p50/p95 over 200 warmed samples at two viewports. Preserve the build
profile and host when comparing results; GPU work and presentation are excluded.

The native Windows harness mode `resize-stress-windows.ps1 -QuickActionsOnly`
creates, runs, pauses and cancels saved workflows through the real menu. It reads
each page's status line from the opt-in palette summary.

Dependent settings are covered by the `dependent_` application tests: timestamp
visibility and placement, table borders/banding, output styles, tag sources,
font weight and extension options. They exercise the real settings catalog and
view refresh, including search, focus, accessibility, same-revision editor
cancellation and saved-value restoration. The native Windows harness mode
`resize-stress-windows.ps1 -DependentControlsOnly` repeats physical off/on clicks
for timestamps, tables and tags. Run both WGPU and `-UseCpuRenderer` builds with
`visual-test-hooks,wgpu`; `-ModalCaptureDirectory` retains private screenshots.

Run dependency benchmarks with
`cargo test -p automexia-terminal --bin automexia --locked dependent_ -- --ignored --show-output`.
Two tests emit JSON p50/p95 samples: catalog projection and production
refresh/layout/paint at two viewports. These are same-host diagnostics with no
GPU or presentation timing; they are not cross-machine latency claims.

Window-button style choices have a separate `window_style_choices_` test group.
It exercises real catalog edits, mouse/keyboard selection, selected radio
semantics, all built-in themes, compact layouts, scaling, bounded drawing and
repeated refresh. State examples must never become window-action targets.
The `window_controls` renderer tests check that spacing changes both visible
gaps at the selected size and that all buttons stay inside their caption hit slots.
The native Windows mode `resize-stress-windows.ps1 -WindowControlChoicesOnly`
checks repeated style selection, keyboard activation and inert state examples.
It also edits Button size and Button spacing separately for Circles, measures
the painted buttons in the live preview and title bar, and checks both choices
again after restarting with the same isolated preferences. Run with
`visual-test-hooks,wgpu` and repeat with `-UseCpuRenderer`. Use
`-ModalCaptureDirectory` for private visual review.
The explicit `window_style_choices_paint_benchmark` test (`--ignored --show-output`)
reports p50/p95 JSON at two viewports for default paint and for preview refresh
and paint while switching Circles between Compact/Tight and Large/Airy. Both
workloads exclude GPU and presentation time.

Shared color selection has `shared_color_picker_` application tests for real
keyboard and pointer edits, area and slider drags and steps, notation switching,
Tab order, swatch-grid navigation including wrapped rows, saved and recent
colors, copy, cancellation, contextual alpha, stale clicks, tab identity,
accessible controls, and target size and overlap across built-in themes, sizes and
scales. Preference tests (`--lib preferences::`) cover v11 and v17 migration,
exact RGBA values, bounds, deduplication, transactional recovery and asynchronous
coalescing. The Windows mode `resize-stress-windows.ps1 -SharedColorPickerOnly`
exercises Fonts and tab accents, Tab order, swatch keys, draft cancellation,
saving and removing a color, recent colors and the current preference file.
Run a `visual-test-hooks,wgpu` build with both WGPU and `-UseCpuRenderer`;
`-ModalCaptureDirectory` keeps screenshots for private inspection.

Installed font selection has `installed_font_` application tests covering the real
Fonts control, bounded native discovery, invalid/duplicate names, search/IME,
clipboard, preview/apply/cancel intents, stale revisions, reopening, compact
layouts, full-row selection, accessibility and built-in-theme/DPI clipping.
`resize-stress-windows.ps1 -FontPickerOnly` exercises real Windows font discovery,
Consolas/Courier previews, rapid search replacement, preference bytes remaining
unchanged during preview/cancel, actual renderer font restoration, explicit save
and refresh. Pixel checks require visible search/action labels, a selected row and
an opaque panel in both immediate and settled captures. Run CPU and WGPU with
the same visual-test-hooks build; native
macOS/Linux font selection remains a separate platform validation requirement.
The Sugarloaf `font_picker_bitmap_glyphs_keep_texels_aligned_at_fractional_positions`
regression checks physical-pixel bitmap origins at fractional coordinates and
100/125/150/200% scaling; shaping advances remain fractional. Native CPU/WGPU
captures additionally check for atlas-edge artifacts after preview reloads.

Close confirmation replaces both pending modal geometry and labels after all
other overlay producers. Covered editors keep their state until cancellation.
The focused native `resize-stress-windows.ps1` modes `-TagCustomizationOnly` and
`-CloseConfirmationOnly` sample the opaque card and both button fills; they check
that cancel restores Customizations or search without sending input to the shell.
Run with Windows PowerShell, using a `visual-test-hooks,wgpu` build, and repeat with
`-UseCpuRenderer`. Pass `-ModalCaptureDirectory` for before/after native screenshots.
The tag mode also checks E entry/reentry, Tab and Shift+Tab wrap within the
preview, item activation, and Escape back to shared controls. Its keyboard and
pointer paths must leave the terminal prompt and saved settings unchanged.
These checks supplement the renderer text-replacement and router-priority tests;
a dialog-active flag or nonblank screenshot alone does not prove modal opacity.

The same harness's `-OutputColorsOnly` mode exercises Terminal output colors and
Kubernetes status colors through the real settings controls in a fresh isolated
PowerShell session. It toggles both independently without new output or resize,
checks actual command background paints, and retains a Kubernetes status table
through a narrow resize. Use `-ResultCapture` for named before/after capture
names and repeat with `-UseCpuRenderer`; the Windows native image profile runs
both backends and verifies the actual initialized renderer, not just the requested
configuration. The WGPU run also checks an opaque wallpaper under the output;
wallpaper is currently unsupported by the CPU renderer. Both runs compare glyph
pixels with command backgrounds enabled and disabled, then edit a Kubernetes
foreground through the preview and check its actual retained-table pixels.
Foreground inputs use RGB; backgrounds also support alpha and a direct numeric
opacity control. The native workflow types 0, 100 and 50 percent, checks retained
background paints after each, and exercises a real PowerShell ANSI error with log
highlighting disabled. It compares every ordinary table data row with command
highlighting on and off, including the last row at fractional display scale.
Shared renderer tests additionally check custom RGBA palettes, ANSI/inverse text,
selection, plain versus table output, and watch rewrites. The full native driver
also checks that closing a local tab releases its retired renderer, and records
all resource samples within the existing bounded settling period.

`-PlainOutputColorsOnly -CommandInputWslDistro <installed-distro>` reuses the
isolated shell/input fixture to check real glyph pixels for paths, empty-result
notices and all five configured output severities in PowerShell, CMD and WSL
Bash/Zsh/Fish. Its synthetic package-manager output checks distinct colors for
APT and dpkg phases, package names, incoming and previous versions, repository
URLs, transfer figures, and a tzdata clock report without installing packages.
Use `-CommandInputWslShells bash` to run only Bash in a distro that lacks the
other shells. The distro-wide fixture defaults to Bash, Zsh and Fish.
`-CommandInputSkipCmd` runs the PowerShell and selected WSL cases then reports
CMD as skipped. Use the default scope to collect CMD evidence.
Add `-CommandInputPowerShell7` to exercise PowerShell 7. The
`-OutputColorsOnly` workflow also edits Information through the preview and
checks retained path/notice pixels through an on/off/on toggle without new output.
Shared grid regressions cover phase and field colors through soft wrapping,
prompt and viewport boundaries, and precedence for ANSI text and selection.
The `semantic_statuses` group in `automexia_services` measures row classification
for APT downloads, dpkg upgrades, and tzdata clock reports. It verifies the field
counts before timing and excludes PTY I/O and rendering.
Run `package_progress_viewport_benchmark` as an ignored release-profile binary
test with `--show-output` for p50 and p95 classification and accent projection
at 40 and 120 columns. It reuses a parsed viewport with 48 package records and
16 ordinary lines, excluding glyph rendering and presentation.

For a Bash distro with installed hooks and `eza`, add
`-CommandInputWslInstalledBash` to `-CommandInputColorsOnly` with an explicit
`-CommandInputWslDistro`. This enters through ordinary WSL startup and checks
prompt tags, typed colors, and a file icon without a fixture startup hook.
The Windows `wsl_setup` Rust filter covers probe decoding, distro selection,
and which confirmation can launch the fixed install command. The native
`amx_process_background_capture_keeps_child_out_of_caller_console` test
checks that WSL's capture mode redirects both streams and keeps the inventory
and file-input probes out of the caller's console. Run the test from an
attached Windows console so the ordinary capture control can prove inheritance.
The POSIX shell
harness exercises the actual probe without sourcing the startup files. In a
disposable Windows desktop with an Ubuntu or Debian distro lacking `eza`, use
**Settings → Profiles → Check WSL setup**. Cancel once and confirm that `eza`
is still absent. Reopen the check, choose **Install eza**, complete the APT
prompts in the diagnostic tab, then check the same distro again. The probe
should report `eza` and preserve the original startup-hook status. Measure report
decoding and formatting with `cargo bench --locked -p automexia-terminal --bench
automexia_services -- wsl_setup_prerequisites --noplot`. The workload uses
synthetic probe bytes. Measure native WSL startup separately when required.

For the automatic offer, use a disposable interactive Windows desktop with a
sole Ubuntu or Debian fixture distro, a default Bash shell and no `eza`. Build
the candidate with `visual-test-hooks` and run from the staged checkout.

```powershell
tests/integration/resize-stress-windows.ps1 -CommandInputWslSetupOnly -CommandInputWslDistro Ubuntu
```

The test launches PowerShell through the ordinary Automexia bootstrap with
temporary history settings. It checks that `wsl --list --quiet` opens no popup,
then types bare `wsl` and presses Enter in one native input batch. It confirms
the popup stays in the original Automexia window and verifies
that **Cancel** leaves the original WSL session open with `eza` absent. It then
repeats the launch with `WSL.EXE` and clicks **Install eza** after the test-only dialog
confirms simulation mode. A separate terminal runs APT with `--simulate`, and
the original WSL session still works with `eza` absent. The positive check
requires a debug build and a distro with `eza` available in its APT indexes.
`-ModalCaptureDirectory` can retain a private image of the in-app popup.

Validate **Install Bash integration** on a disposable interactive Windows
desktop with a WSL fixture whose default non-root user runs Bash. Start with
an unmanaged `.bashrc` that contains a known user setting. Record its contents
and the initial `eza` status. Open **Check WSL setup** for the named distro and
confirm that cancelling preserves the file and the running session. Reopen the
popup and select **Install Bash integration**. Confirm that the popup reports
the verified hook and tells you to open a new Bash session. Check that the
original user setting is present, the managed block occurs once, and the `eza`
status is unchanged. In a fresh WSL Bash session, check prompt tags and command
colors. Repeat the setup check to verify that it reports the hook as installed.
Repeat the offer on a fresh fixture by typing `wsl` in the integrated Windows
shell. Use a non-Bash fixture to check that it offers only applicable actions.

Measure layout and hit-testing for both actions on the same Windows guest.

```powershell
cargo test --locked -p automexia-terminal --bin automexia wsl_setup_layout_benchmark -- --ignored --nocapture
```

The layout benchmark measures the popup model. For native install latency,
measure from the click through the verified completion message with each
sample starting from a clean fixture account. Measure fresh Bash startup
separately.

The command-input fixture checks command names, flags and positional arguments
as drafts. The VT snapshot regression covers an owned multiline Bash draft
through submission and keeps command-shaped output and password prompts outside
the input color ranges.

The tag customization journey also repeats feature and global Reset, closes and
reopens the sheet during a temporary preview, and restores the original choices.
It compares configuration and preference file hashes and terminal input throughout.
An invalid store in the isolated fixture exercises asynchronous package-inventory
failure and reopening to retry; core controls and temporary choices remain usable.

## Interactive Windows shell startup

`cargo test -p automexia-terminal --lib automexia::shell::tests --locked`
checks the actual startup bootstrap with real integration scripts, including
repository and flattened resource layouts, literal paths, repeated sourcing,
input/prompt/helper lifetime, and execution-policy fallback. Optional PowerShell 7
scope cases run with the `powershell_core_session_keeps` filter and `-- --ignored`.

`cargo test -p automexia-terminal --test powershell_startup --locked` runs the
native Windows PowerShell ConsoleHost and PSReadLine input loop. It checks idle
output before input, exactly one submitted command/result, then stable idle input.
PowerShell 7 uses the `native_pwsh_bootstrap` filter with `-- --ignored`.
Both suites isolate config and history, retain deadlines and cleanup ownership, and avoid logging shell
content. Linux Bash/Zsh/Fish use the existing native shell integration gates;
these checks do not substitute for unavailable native macOS or desktop evidence.
A host without a PowerShell profile path reports native profile-directory
metadata as external; the isolated profile and reparse-safety cases still run.

`python tools/ci/check_windows_shell_startup.py` requires CMD, Windows PowerShell
and PowerShell 7 startup tests beside the pinned ConPTY runtime shipped in the
packages. It checks both CMD resource layouts, prompt metadata, command execution
and idle output. The CMD case is excluded from bare Cargo runs because older
inbox ConPTY versions discard its prompt markers. The required CI driver includes
that case and rejects missing tests. Use `--compare-inbox` only to diagnose a
backend difference; the comparison fails if either backend fails.

`python tools/ci/check_windows_editor_resize.py` stages the exact packaged ConPTY
and PSReadLine runtimes in a temporary directory. It verifies vendor hashes and
signatures, module selection, standard module availability, native selection,
pane resize, scrollback, cursor placement and cleanup. Use `--offline` after
preparing the pinned caches. Windows CI requires this check. Inbox PSReadLine
2.0.0 has an upstream resize defect; testing a developer-installed newer module
does not prove the default customer installation works.

The manual **Windows editor native checks** workflow runs this focused check
without building a release. Failed runs retain bounded diagnostic logs for three
days; the same logs are retained by the complete native assurance workflow.
Probes use Windows PowerShell's native module paths, excluding modules inherited
from a PowerShell 7 build shell.

The opt-in native session-metadata roundtrip requires PowerShell 7, a default
WSL Bash distribution with Automexia shell integration installed, and Windows
ConPTY. It uses Automexia's normal PowerShell bootstrap and user profile, types
`wsl` and `exit`, and checks fresh shell, distro, user and directory metadata at
each prompt without printing private values or changing profiles. In PowerShell:

```powershell
$env:AUTOMEXIA_TEST_NATIVE_WSL_ROUNDTRIP='1'; cargo test -p automexia-terminal --test native_wsl_metadata_roundtrip --locked -- --ignored --test-threads=1
```

The test passed 1/1 on Windows build 10.0.26200.0 with PowerShell 7.6.5 and
WSL Bash 5.2.21: host metadata changed to a guest Bash/distro/path frame and
returned to the original host identity and path. This is native ConPTY/parser
evidence, not a GUI pixel or status-bar rendering check; missing installed WSL
integration remains an environment prerequisite.

The same integration binary has opt-in `native_wsl_plain_input_and_error_style_provenance`
and `native_wsl_zsh_plain_input_and_error_style_provenance` tests. They launch
Bash/Zsh through WSL with isolated startup files and disabled history, check
owned input boundaries/default foreground and plain error-output provenance,
and never change shell profiles. Set `AUTOMEXIA_TEST_NATIVE_WSL_ROUNDTRIP=1`.
Normally they use repository resources; setting
`AUTOMEXIA_TEST_INSTALLED_WSL_RESOURCE=1` checks the existing managed resources
instead, exposing stale scripts that force white input. Run against both the
system and packaged ConPTY runtime when validating Windows delivery. These
process tests do not establish GUI pixels; the shared glyph and native rendering
gates remain separate.

## Shell integration load time

A new pane pays for the integration script before the first prompt, so the cost
is measured per shell instead of guessed from the file size.
`python3 tools/ci/measure_shell_startup.py` runs paired, interleaved samples in a
throwaway home with the user's startup files out of the way and reports, for
Bash, Zsh, Fish, PowerShell 7 and Windows PowerShell 5.1 (whichever are
installed), the median, p10 and p90 of three deltas against an idle shell of the
same kind: parse only (`-n`, or the PowerShell parser), the startup work the
script does, and the total load. A witness variable proves the script ran, so a
shell that silently skipped it cannot report a fast load. `--require SHELL` fails
when a shell is missing, `--ceiling SHELL=MS` fails when its p90 load exceeds
that bound, `--json` writes the numbers and `--summary` appends the table to a
job summary. A shell that is not installed is reported as such and skipped.
`python3 -m unittest tools/ci/test_measure_shell_startup.py` covers the
statistics, the isolation, the witness check, the ceilings and the report with a
fake runner and a real Bash. `pwsh -NoProfile -File tools/ci/profile_powershell_load.ps1`
(also Windows PowerShell) times every top-level statement of the PowerShell script
and prints the slowest, separating the first command lookup and the PSReadLine
import that the console host pays anyway. The profiler works out the script it
measures inside the script body and not in the `param()` default, because
Windows PowerShell 5.1 leaves `$PSScriptRoot` empty in a parameter default when
the script runs with `-File`, which turned the default into a relative path that
did not resolve. Pass `-ScriptPath` to profile another file.

The `quality` job gates Bash, Zsh and Fish with ceilings an order of magnitude
above their hosted p90, which catches a new process, a blocking read or an input
dependent loop, not a 20% drift. The native Windows job in the manual
accessibility workflow reports both PowerShell editions and the per-statement
profile, and the scheduled performance trend reports every shell next to the
cold capture below. Read the tables as relative evidence on one runner kind.
One set of hosted medians for the total load before any reduction was about 4 ms
for Bash, 4 ms for Zsh and 15 ms for Fish on Linux, 50 ms (Bash 3.2), 17 ms and
30 ms on macOS, and 260 to 300 ms for PowerShell on Windows. Parsing is a few
milliseconds for Bash, Zsh and Fish and about 20 ms for PowerShell 7, so the
startup work, not parsing, decides the total and lazy loading of function bodies
would save little; the reductions target the work.

PowerShell differs from the other shells in one respect: it compiles a script block the first
time it runs, so a long function costs its compile time even when it returns at its first check.
The profiler lists the statements that run inside the functions the load calls, which is how
the load was traced to three costs that a session without generated completion or aliases did
not need: reading the attributes of the generated completion directories, which raises an
exception for each missing one (the first exception of a PowerShell session costs several
milliseconds), probing every completion file when the directory is missing, and compiling the
manifest checks of the alias reader, which now sit in a second function that runs only when a
generation exists. PowerShell 7 also reads its own executable path with one system call
instead of `Get-Process`. On hosted Windows runners the total load of PowerShell 7 fell from
about 300 ms to about 275 ms (two paired runs: 307.6 to 274.4 ms and 297.2 to 277.5 ms), and
Windows PowerShell 5.1 stayed within the noise of its 330 ms (332.7 to 325.3 ms and 330.7 to
330.0 ms). What remains is dominated by calls into PSReadLine and the format data
(`Set-PSReadLineOption -Colors` about 25 to 38 ms and `Update-FormatData` about 24 to 36 ms),
which the integration applies synchronously on purpose, because deferring either one raced an
accepted command and could hang ConPTY. `tools/ci/test_shell_integration.ps1` passes under
both editions after the change, including the completion adapter and persistent alias cases.

## WSL startup benchmark and background warm-up

`native_wsl_startup_benchmark.py` measures where the time goes when `wsl` starts,
for one named distro. It times cold and warm `wsl --exec true` launches, login
versus bare shell startup, a missing-command lookup across the Windows `PATH`
entries, and, when systemd runs, the boot time, the login session wait and the
count and total time of units that take a second or more. With `--binary` it
also checks the background warm-up that keeps WSL running after Automexia
closes: keep-warm off starts nothing, the warm-up starts WSL and holds it past
WSL's own idle stop, a second copy exits, the hold uses at most 100 ms of CPU
and 64 MiB of working set, and the stop signal ends it and releases WSL.

```powershell
python tools/ci/native_wsl_startup_benchmark.py --distro Ubuntu-24.04 --binary target/release/automexia.exe --allow-terminate --report target/wsl-startup-benchmark.json
```

`--allow-terminate` stops the named distro, so use it only in a disposable
environment; without it, cold starts and the warm-up check are reported as not
run. The check refuses to run while another Automexia warm-up runs in the same
Windows session. The report keeps timings, counts and fixed labels only, never
distro, unit or user names, paths or guest output. The manual deep-assurance
workflow runs it in the x64 Windows package job of the `all` and
`windows-packaging` scopes, against the
packaged executable and a pinned WSL 1 root file system, and on the self-hosted
WSL runner against the configured distro.
`test_native_wsl_startup_benchmark.py` checks the parsing, the report and every
warm-up rule against a scripted distro, and that the warm-up flag, records and
stop event still match the application.

## WSL version, distro and shell matrix

Run these checks inside an approved disposable Windows environment. They also
accept a staged local checkout, so validation does not require a push. Each case
names an installed distro and its expected WSL version:

```powershell
python tools/ci/native_wsl_shell_matrix.py --case Ubuntu-24.04=1 --case Debian=2 --report target/wsl-shell-matrix.json
```

The driver verifies the actual versions before running anything. It requires
Python 3, Git, Bash, Zsh and Fish inside each selected distro. Use `--shells bash`
for a deliberately narrower run; missing requested shells fail. It runs the
existing shell behavior suites, checks real prompt identity and directory
markers, and records 30 startup-plus-first-hook samples after three warmups.
Sources used for measurements are staged on the Linux filesystem: `shell-integration/`,
`tools/ci/` and the two WSL guest scripts under `apps/` that the Bash suite reads. A unit test
fails when a suite starts reading a file that is not staged. The report
includes the QA supervisor's process overhead; it is not input-to-pixel latency
or a baseline/candidate speedup claim. Existing adapter and alias-reload
performance budgets still apply for all three shells. A timing failure does
not skip later behavioral assertions. The matrix retains each shell's result
and still fails if any suite, identity check or benchmark fails.

Each shell suite also checks tampering, permissions, symlinks, byte limits,
malformed manifests and failed hash commands through
`test_shell_artifact_validation.py`. The report
keeps separate adapter and alias-reload p95 values against the unchanged 50 ms
limit. Fish times enabled loading inside the shell and verifies that the fixture
loaded; interpreter startup and disabled mode cannot stand in for that work.

Nightly and release WSL jobs require `AUTOMEXIA_TEST_WSL_CASES`, for example
`Ubuntu-24.04=1;Debian=2`. The existing `AUTOMEXIA_TEST_WSL_DISTRO` still selects
the independent native clone/resize case. Configure these only on the approved
isolated runner. The jobs retain `wsl-shell-matrix.json`; an absent distro,
wrong WSL version, failed suite or missing prerequisite cannot produce a pass.

The same jobs run `native_wsl_git_prompt.py` against the built application and
the explicitly selected distro. It creates disposable Linux repositories,
checks branch changes, worktrees, detached HEAD, disabled Git and rejected
symlinks, then removes its fixtures. To run it without a push:

```powershell
python tools/ci/native_wsl_git_prompt.py --binary target/debug/amx.exe --distro Ubuntu-24.04 --report target/wsl-git-prompt.json
```

The report retains each launch time, failed checks, cleanup status and binary
identity. The five-second bound includes Windows process creation. Compare cold
and warm launches using the same build profile; use an optimized build when
assessing release startup. A delayed debug-image launch is not a measurement of
Git parsing, and a later pass does not erase the first failure.
The bundled `amx.exe` handles the restricted request directly, without loading
the desktop image. The native check also copies this entrypoint into a temporary
folder without the desktop executable to catch accidental forwarding. The
desktop entrypoint keeps protocol support for single-binary developer builds.
Native WSL commands wait for the shell's editable input boundary, not just the
start of its context rows. A short deliberate prompt delay tests this ordering;
it is fault injection, separate from startup measurements. The fixture reads
UTF-8 snapshots explicitly and checks Unicode command output.

`test_windows_wsl_transport.ps1` separately checks the real Windows process
adapter with a controlled executable: exact argv, UTF-8 without a BOM, nonzero
exit, blocked stdin, output limits and client cleanup. It is part of the Windows
shell gate and does not require WSL. Its result is not native Linux evidence.

These checks do not certify every distro, WSLg, graphics, networking, or the
full Windows GUI. Keep the ConPTY, clone, resize and application gates alongside
them. If WSL 2 cannot start in a nested VM, record it as unavailable rather than
substituting WSL 1 or changing the host's virtualization settings.

## Live resize preservation

Column reflow keeps the cursor with its text. `rio-vt` tests (`reflow_cursor_tests`
and the reflow cases in `grid/tests.rs`, taken from Rio's reflow tests) cover a
shrink that wraps the cursor's line, a grow that rejoins it (also when its head is
in history and the cursor is on the top row), a wide character displaced by the
shrink, a pending wrap, the saved cursor, the blank rows under the cursor
take instead of history, a scrolled viewport, and the image row map. Cleared
output must stay cleared across a shrink and grow back, a grow never drops rows
that hold output, and a shorter window keeps the rest of the cursor's wrapped
line. A native (ConPTY) viewport is not covered by the room accounting: it keeps
its own repaint rules, so these cases run on the unix reflow only.

`cargo xtask test resize-stress` runs the library stress tests **and** the
`resize_repaint`, `live_resize` and `pane_editor_resize` integration binaries.
Previously its default library-only name filter omitted the native cases;
full workspace QA ran them separately. Exact dispatch tests and mutation checks
now reject missing native suites and swallowed failures. `--native-gui` adds
desktop validation; it does not enable otherwise missing process tests.

`cargo test -p rio-vt --test pane_editor_resize --locked` exercises the actual
Windows PowerShell ConsoleHost and PSReadLine input loop through the application
worker. Four independently scheduled cases each repeat ten times: empty view,
low prompt, full view and scrollback. Each silently shrinks the surviving pane,
restores or changes its geometry, then types and checks exact editable text,
native cursor, VT cursor and dimensions before accepting the known fixture.
History uses a unique nonexistent test-local path with saving disabled; neither
user profiles nor history are changed. The cases retain bounded acknowledgments,
successful child exit and worker joins. Native PTY cases share the nextest
native-process group; no retries are used as proof of correctness.

The metadata/no-metadata repaint comparison additionally checks the protocol
cursor after every fragmentation boundary. Performer fake-clock tests cover
50 ms deadline edges, read-only registration at expiry, no busy waiting, ordinary
input, bounded batches and buffered-input ordering. These process/model checks
do not establish desktop pixels, physical keyboard gestures or accessibility.
The worker-boundary fixture injects failed resizes and partial/WouldBlock writes;
it verifies exact native acceptance order, unchanged failed/duplicate/pixel-only
deadlines, and cancellation behind blocked input and later resizes. A separate
poller test proves cloned senders wake cancellation despite an undrained input
backlog, without moving or copying that backlog.
Empty input is ignored at the worker boundary so a zero-byte write cannot hold
later geometry changes hostage.

Native Windows pipe tests explicitly close each peer, wait for the worker to
finish, consume the broken-pipe error, and then destroy the adapter. This catches
a second attempt to consume an already-joined worker during teardown. Run
`cargo test -p teletypewriter --locked` and run the editor suite above in its
default shared-process mode as well as nextest's isolated cases. Keep an observed
abort recorded even if a later diagnostic run passes; investigate cleanup rather
than reducing repetitions or hiding it behind test serialization.

`cargo test -p rio-vt --test resize_repaint --locked` exercises raw-byte native
repaint fragmentation, exact logical output, intentional blank lines, Unicode,
pre-existing selection, bidirectional search, navigation, snapshots and separate
screen/history clears. It covers both Unix reflow and ConPTY viewport policies.

The opt-in Ctrl+L tests (`cargo test -p rio-vt --test ctrl_l_clear --locked -- --ignored`)
type only after the shell has drawn its prompt. A WSL distribution that is still starting can
stay silent longer than the quiet window, and input sent before Bash is ready is only echoed.
The `Windows compile check` runs the PowerShell and CMD ones, with the PTY and live resize
tests, beside the bundled console (`tools/ci/windows_conpty_tests.py`), and the table
transport test too when the pinned console version changes.

`cargo test -p rio-vt --test live_resize --locked` keeps actual shells alive while
alternating narrow/wide and short/tall sizes. Windows runs PowerShell and CMD;
Unix runs Bash, and macOS additionally runs Zsh. The fixtures use fixed fictional
content, bounded acknowledgments/output and successful child-exit checks.
Both eight-short-row and 32-long-table-row fixtures run. The latter crosses the
history boundary and checks every row after shrink/restore, rejecting duplicates.
The captured table repaint is separately replayed at every byte split; padded
hard lines, forced wraps, Unicode, colours, blanks, cursor distance and Unix
explicit spaces have independent expected-content assertions.
The `resized_native_table_matches_independent_viewport_pixels` application test
traverses fragmented bytes, core reflow, native repaint, visible snapshots and
the CPU glyph renderer at 100%, 125% and 200% scale. Its expected viewport is
literal fixture text in a fresh, never-resized grid. It checks the narrow live
viewport, the restored live viewport and restored scrollback, allowing zero
changed pixels. Set `AUTOMEXIA_RESIZE_PREVIEW` to a private PNG path to inspect
the fictional restored view. Shared font shaping is not an independent font
oracle, and CPU pixels do not certify a native GPU desktop.
CMD uses a non-echoing key probe. Its no-resize regression verifies that all
twelve acknowledgments preserve both exact rows and cursor position. The old
empty Enter probe moved the native cursor and could scroll during repaint;
it was not a valid side-effect-free acknowledgment. A separate worker fixture
still exercises Enter during resize. Final CMD release uses a line read after
all viewport assertions, avoiding PAUSE's buffered-key exit race.
Windows-backed fixtures additionally traverse the application's real PTY worker:
three-size bursts, alternating scheduling yields, input ordering barriers, exact
retained rows, and final child release only after the last output assertion.
The repeated CMD case also checks bounded worker shutdown. The direct adapter
baseline remains distinct; it cannot substitute for worker coalescing coverage.
Core unit tests verify deferred geometry, synchronous standalone behavior and
fractional cell metrics. Search tests cover every padding endpoint in both
directions, including empty ranges and matches completed before the boundary.
Stale or out-of-grid search endpoints must return no match without dereferencing
invalid cells. Retain a separate valid-input test that actually reaches the
regex runtime complexity limit; bounds rejection is not evidence for that limit.

The Windows PowerShell, CMD and WSL ConPTY fixtures have been executed, including
the long-table cases. All eight non-opt-in Windows cases passed fifty no-retry
repetitions. Earlier Linux Bash Unix-PTY evidence covers the short fixture under
WSL, not a physical desktop; the expanded Unix long-table and macOS cases still
require execution on their target platforms.
The `live_resize` fixtures do not exercise PSReadLine; `pane_editor_resize`
separately exercises the native editor as described above. Neither establishes
desktop drag gestures, GPU frames, screen readers or a native macOS host.
Keep those evidence gates open.

The WSL tests are opt-in: set `AUTOMEXIA_TEST_WSL_DISTRIBUTION` to an installed
test distribution and `AUTOMEXIA_TEST_WSL_FIXTURE` to that distribution's path to
`rio-vt/tests/fixtures/live-resize-output.sh`. Then run:

```text
cargo test -p rio-vt --test live_resize --locked -- --ignored --test-threads=1
```

The real-listing case additionally requires eza in that distribution. It creates
28 varied fictional filenames under a randomly named, workspace-local temporary
directory and checks cleanup. It does not load user shell profiles or inspect a
real project. Five WSL tests must execute, not a successful zero-test filter.
The listing campaign covers widths from 99 down to 2 columns, restoration to
100 columns, and 8- and 2-row panes. It checks the raw adapter, queued resize
bursts and each intermediate worker commit. Every final assertion precedes
child release, with exact filename uniqueness, original gaps and prompt adjacency.
The title-only probe first proves unchanged rows and cursor without a resize.

The extreme listing case starts at 146 by 16 cells and includes long mixed file
and directory names. A handpicked sequence and eight fixed-seed sequences each
exercise 48 transitions through one/two-cell viewports and sizes up to 512 by 96.
Consecutive mixed-axis changes do not reset to the original size between steps.
Run all raw, burst and intermediate-commit paths. Exact order, spacing, filename
uniqueness and prompt adjacency must hold at every acknowledgment, not only at
the final restore. The previous pairwise campaign missed premature live-prefix
archiving, native printed-space fill and short historical continuation loss.

The completed ultrawide listing starts at 320 by 60 cells and first shrinks to
96 by 40 without rerunning eza. The direct adapter checks exact retained rows,
colors, selection copy and prompt through native repaint; both worker schedules
check retained rows and prompt adjacency. Its fixture takes the transition count
from the test and exits only after the last assertion and release probe.

Deterministic replays cover wider/shorter and narrower/shorter native redraws,
space-filled rows below the cursor and a former seam becoming fully historical.
The application pixel oracle compares restored live and historical rows against
literal fresh reference grids at scales 1, 1.25 and 2. Set
`AUTOMEXIA_EXTREME_PREVIEW` to a private PNG path and inspect the fresh artifact.
`cargo bench -p rio-vt --bench vt_input --locked -- grid_extreme_replay_roundtrip_checked`
times extreme reflow, fictional native replay and visible snapshots, with exact
copied-input and bounded-history assertions outside each timed iteration. It is
separate from `grid_extreme_roundtrip_checked`, which cycles one-cell and large
viewports without replaying a frame from a different native live origin. Each
benchmark retains one terminal across iterations and validates original text.
This timing is not native PTY or compositor latency. Historical eviction at the configured
scrollback limit is distinct from corruption; no unbounded backup buffer is used.

The previous ASCII/constant-width fixtures missed spaces at a native history
seam, a cursor exactly at the new margin, and entirely blank soft-wrap fragments.
`resize_repaint` now covers these cases deterministically, including erased cells,
pre-existing selection and repeated width round trips. The existing application
pixel test also moves the suffix into history and compares its exact restored
column against a fresh literal reference at 100%, 125% and 200% scale. Set
`AUTOMEXIA_SEAM_PREVIEW` to a private PNG path to inspect that additional image.
Minimized zero-sized window events remain ignored by the application; a native
desktop minimize/restore campaign is separate from these process/grid checks.

Never record resolved checkout paths or distribution-specific personal data in
evidence. WSL validates the Windows ConPTY route, not a native Linux desktop.
Run the Unix tests from a native filesystem checkout on Linux/macOS. Tests must
not silently substitute Windows results for an unavailable native platform.

`cargo bench -p rio-vt --bench vt_input --locked -- grid_resize_snapshot`
measures repeated reflow plus visible snapshots for both policies with one
bounded retained terminal. Keep profile, host, history depth and input fixed
for comparisons; a development-profile smoke measurement is not a release
latency or performance-improvement claim. Native GUI resize/pane/tab gestures,
exact controlled pixels and accessibility checks remain separate gates.

`cargo bench -p rio-vt --bench vt_input --locked -- grid_seam_roundtrip_checked`
measures the native-policy seam round trip plus visible snapshots. Every iteration
checks exact copied text and bounded history outside the timed interval; a
corrupt faster run must fail. This is grid/snapshot timing, not WSL or GUI latency.

`cargo bench -p rio-vt --bench vt_input --locked -- grid_table_roundtrip_checked`
checks exact copied table text, snapshot dimensions and bounded history on every
iteration of a retained terminal. Those independent checks are outside the timed
grid/snapshot region. It is a correctness-guarded core benchmark, not native PTY
or compositor latency. Never report a crash-free timing loop as output fidelity.

`cargo bench -p rio-vt --bench vt_input --locked -- pane_close_prompt_repaint_snapshot`
measures a complete height shrink/grow, fragmented prompt repaint and visible
snapshot with cursor assertions and one retained terminal. It is core processing
cost, not shell input latency; the Windows post-resize compatibility interval is
an additional explicitly bounded 50 ms, not part of the parser benchmark.

`cargo test -p rio-vt --locked --lib resize_viewport` checks content identity,
not merely legal scroll offsets, through parser-created reflow. Unique input
colors identify repeated text; the first visible row and renderer-facing
snapshot must retain the anchor through narrow/wide and height transitions.
Cover selected content, unchanged live-follow siblings, no PTY input, inactive
normal buffers behind alternate screens, blank hard lines and actual history
eviction/absorption. Keep the original failing 120x9 reproduction. Compare the
scrolled `selection_resize_copy_snapshot_10k_*` Criterion case against a saved
same-host baseline; this remains core-path evidence, not live PTY redraw,
native desktop pixels or assistive-technology evidence.

The optional component host requires explicit all-feature testing:
`cargo test -p automexia-ecosystem-runtime --all-features --locked`.
Its cancellation regression follows a real all-feature readiness hang. Cover
interrupt-before-store-arming, shared-engine isolation, token reuse, worker
unwind and joined watchdog cleanup, in addition to deterministic fuel and
memory/table ceilings and interruption during component start functions.
Guard-removal mutations must fail for the expected runtime reason, not compilation
or timeout; restore the source before running the normal gates.
A default-feature workspace pass does not run that host.
Full QA now runs a separate required `component-host` nextest stage with all
features and a 15-minute outer ceiling, in addition to its per-test deadlines.
The no-retry default profile preserves the workspace CI JUnit instead of replacing
it with a package-only report. A CLI test verifies that this stage alone failing
fails QA; removing it or dropping its feature/profile flags fails that test.
Keep its activation-denied policy and the original failed run visible; see
[the interruption contract](adr/0044-invocation-local-component-interruption.md).

QA report and bundle announcements use repository-relative logical locations,
not the contributor's absolute checkout. A CLI regression exercises success and
failure results with real report/bundle writes and isolated external commands.

`cargo test -p rio-vt --locked --lib resize_selection` exercises selection made
once from parsed output across intermediate resize/scroll states, including
direction/edge retention, Unicode, cropping and eviction. The original regression
and the follow-up Vi-cursor/next-arrow regression both failed before their fixes.
The original selection regression
failed because selection became `None` on the first width change. The
`selection_resize_copy_snapshot_10k_*` cases in the existing `vt_input` benchmark
measure the combined core path with and without selection over 10,000 history
rows. Neither is native mouse, ConPTY repaint, renderer or accessibility proof.

On Windows with the existing `pty` feature,
`cargo test -p rio-vt --locked --test conformance_fixtures native_powershell_output_retains_selection_after_exit_and_reflow`
launches the fixed `rio-vt/tests/fixtures/selection-output.ps1` through ConPTY.
The child disables profiles and explicitly uses UTF-8; output is capped at
64 KiB with a 20-second deadline. Successful child exit and parsed completion
are independent requirements. Subsequent resizing checks retained output, not
live shell repaint, native pointer selection or window pixels.

`cargo test -p rio-vt --locked resize_stress_retained_hard_lines_spaces_and_styles_match_input_journal`
feeds fragmented VT/UTF-8 bytes into the parser, then checks 96 width/height
transitions plus top/bottom scrolling against exact expected logical lines and
foreground colors. It checks every intermediate state before any new PTY input.
Four intentional faults prove that the oracle rejects content, hard-break,
whitespace and style changes. This is parser/grid assurance, not a native
reproduction of window output loss or proof of selection/pixel correctness.

Full QA records `automexia-qa-content-v1` source identities before and after
execution. These include raw Git status and the bytes of changed/untracked
files, not just their names. A changed commit/content identity, unavailable
inventory, unsafe path or exceeded limit fails the required source-identity
gate even if every test command passes. Bounds: 1 MiB status, 8,192 paths,
16 MiB per changed file, 64 MiB total and a 20-second Git-status deadline.
The report contains digests, never source contents. Before/after identity is
not a substitute for an isolated runner and cannot prove absence of transient
edits that are completely reverted during a run. Do not edit the tested tree
while QA runs; repeat the affected validation after any late source change.

Release-metadata regressions run with `python tools/ci/test_public_sbom.py`
and `python tools/ci/test_release_trust.py`. The SBOM tests place privacy
canaries in the scanner output, compare complete graph, hash and license
preservation, and exercise structural limits and interrupted writes. Synthetic
metadata cannot establish fresh native package, Syft execution, signing or
hosted publication evidence. Keep those gates separate.

Run `cargo test -p automexia-terminal --bin automexia --locked paste` for
paste routing and preview behavior. It checks actual channel messages, focus
changes, terminal replacement/shutdown, empty/oversized input and selection
preservation. Run `cargo test -p rio-vt --locked clipboard_paste` for exact PTY
bytes after the VT parser handles bracketed-paste mode. Exercise both panes,
active selection, Shift mouse override, overlays, and a failed or delayed
clipboard read in native desktop validation. Include keyboard, mouse, IME, and
visual review of the preview on Windows (including a WSL pane), Linux and macOS.
The opt-in `native_powershell_wsl_powershell_metadata_roundtrip` test also
checks that a WSL review becomes stale when the same ConPTY returns to PowerShell.
Before the explicit WSL exit, it submits a reviewed Bash batch containing a
missing command and checks status 127, fail-fast behavior, and the original
guest shell's directory and strict options.

The opt-in tests matching `native_wsl_bash_batch_keeps_shell_` run the batch
through Windows ConPTY in fresh profile-free WSL Bash sessions, with and
without bracketed paste. Their six-command fixture hides installed tools and
uses shell functions for the successful and skipped checks so Node is always
missing. They verify that submission requires Enter and that the same shell
accepts input after the batch fails.

On native Linux or macOS, `cargo test -p automexia-terminal --lib --locked bash_paste_tests`
includes the system Bash regression. It checks exact script delivery, live
stdin independent from the script path, and failure isolation in a strict
parent. Native clipboard and compositor behavior still need an interactive
desktop run for Windows, X11, Wayland, and macOS.

Run `cargo bench -p rio-vt --bench vt_input --locked -- clipboard_paste_preparation --noplot`
in a controlled guest to measure text preparation for single-line, multiline,
near-limit and oversized clipboard inputs. The checked cases exclude OS
clipboard access, preview rendering, and PTY I/O.

Automexia uses layered evidence for its public free-terminal behavior. This page
does not document or authorize unreleased advanced features or commercial
products.

A test proves only the exact behavior, artifact, platform, and revision it ran.
Cross-compilation is not native runtime evidence, and a retry does not erase the
first failure.

The provider-transient lifecycle regression retains all 64 cycles and 16 files
per cycle. Captured numeric operation checkpoints identify a stalled open,
publish, disable or shutdown phase without logging private paths or content.
It independently checks live file counts, empty roots after disable, and root
removal across repeated shutdown. A timeout is a failure even if later isolated
runs pass; retain its log and investigate the identified native filesystem phase.

## Fast documentation and policy gate

For documentation-only changes, run the repository's documentation hygiene,
coverage, link, confidentiality, and alignment checks, followed by:

```text
git diff --check
python tools/ci/validate_repository.py
```

Review the complete diff and verify that only documentation files authorized by
the task changed. Scan changed and untracked documentation for credentials,
machine-local paths, hostnames, account identifiers, and private product plans.

## Complete local gate

Compiler policy and its mutations run through repository validation and the
Python suite. Focused commands are `python tools/ci/rust_toolchain.py check-policy`
and `python tools/ci/test_rust_toolchain.py`. To verify a local compiler receipt,
set process-local `RUSTUP_TOOLCHAIN` to the repository pin, then run
`python tools/ci/rust_toolchain.py verify --kind development`. The `msrv` kind
instead verifies the workspace minimum. CI additionally runs the explicit
locked all-target/all-feature MSRV check. Neither check changes the global
rustup default. Keep exact-commit hosted results separate from local passes.
Compiler workflow probes require the explicit Python 3.12 bootstrap, not the
runner's default Python. `python tools/ci/test_free_security_tools.py --tool gitleaks`
also validates exact historical exemptions and detection of fresh findings in
those same repository paths.

For changes that affect Rust code or build behavior, start with:

```text
cargo fmt --all --check
cargo test --workspace --all-targets --locked
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
python tools/ci/validate_repository.py
git diff --check
```

Some extension crates keep operations that no product surface runs yet behind
the off-by-default `planned-operations` Cargo feature. A default build leaves
them out, and so do their tests. CI checks and tests with `--all-features`; add
that flag when you change such a crate, for example
`cargo test -p automexia-devops-teleport --all-features --locked`.

Use the narrower package and test owner first, then expand to the workspace.
The contributor command `cargo ready` is the final local gate when applicable.
Use the complete CI-equivalent command only when the change or policy requires
it.

Lint levels shared by the workspace live in `[workspace.lints]` in the root
manifest. Every first-party member opts in with `[lints] workspace = true`, and
`python tools/ci/check_workspace_lints.py` fails when one does not. The vendored
crates under `third-party/` keep their upstream lint settings. A product crate
that has no `unsafe` code also declares `#![forbid(unsafe_code)]`, so the
compiler, not only review, keeps it that way. Engine crates are left out of that
rule so that changes to them stay limited to what their own tests cover.

GitHub's free hosted `CI` workflow is the automatic push and pull-request
authority. The local pre-push hook is intentionally dormant and exits without
running assurance. Invoke `cargo xtask assurance pre-push` manually when a
local profile is desired.

## Build cache and storage evidence

Cache and build-lifecycle changes must test exact path containment, link and
reparse-point rejection, zero/boundary/over-limit inventory, content identity,
corrupt and partial toolsets, atomic publication, concurrent leases, live and
dead process owners, current and dirty worktrees, grace periods, dry-run versus
apply, failure cleanup, and storage de-duplication. The independent oracles are
the generated storage tree and file digests, not cache self-reporting.

Cache regressions also require new-name admission during deletion, retained
named locks, concurrent collectors, native subprocess exclusion, iterator
consumption and closure, queued-directory limits, lease-handle overflow, and
lock release after inventory or deletion failure. An independent temporary
storage tree checks forbidden deletion and unchanged bytes. Older clients that
introduce unseen lease names remain outside the admission protocol.

Run the focused owners first:

```text
python tools/ci/test_dev_cache.py
python tools/ci/test_github_free_assurance.py
python tools/ci/test_qa.py
cargo xtask cache status
cargo xtask cache gc --scope automatic --grace-hours 72
```

The cleanup command above is a dry run. Use `--apply` only after reviewing the
exact candidates. The current target, dirty worktrees, active leases, live
processes, required toolsets, recent entries, links, and broad paths must remain
protected. See [Development cache and build storage](DEVELOPMENT-CACHE.md).

## Performance fix evidence

Shared hosted runners are too noisy to hold an absolute latency budget, but a
fix and the behavior it replaced can be measured side by side in one process on
one machine. `tests/fixtures/performance/trend-rules-v1.json` lists such pairs
of Criterion benchmarks and the least speedup each fix must keep, set well below
the speedup measured when the fix landed:

| Rule | Fix | Pair (slow / fast) | Required | Measured (lowest observed) |
| --- | --- | --- | ---: | ---: |
| `hook-burst-adaptive` | adaptive hook poll and board pump | `hook_round_trip` burst, fixed 100 ms / adaptive | 5x | 17x |
| `hook-first-call-adaptive` | same, first call after a quiet period | `hook_round_trip` first call, fixed 100 ms / adaptive | 1.25x | 2.2x to 3x |
| `audit-open-10k-checkpoint` | audit log checkpoint | `audit_open_10000_records` full verification / checkpointed | 5x | 12x to 20x |
| `audit-open-80k-checkpoint` | audit log checkpoint | `audit_open_80000_records` full verification / checkpointed | 20x | 98x to 178x |
| `recovery-idle-checkpoint` | session recovery content stamp | `session_recovery_checkpoint` encode four panes / unchanged idle check | 100x | about 80,000x (not re-run here) |

A fix that is lost or undone falls back toward 1x and fails its rule on any
runner; ordinary noise does not, because both series share the build and the
machine. A missing, zero or malformed measurement fails the rule and is never
read as a pass.

- `tools/ci/perf_trend.py` plans, runs and judges the rules. `plan --base REV`
  lists the benchmark runs the changed files can affect (everything when the base
  is unknown), `run` executes them with `cargo bench` through a typed argument
  vector and a timeout, clears stale Criterion output first, writes a trend JSON
  and a Markdown table, and exits 1 when a rule fails or a run does not finish.
  `--only RUN` (repeatable) narrows `plan` and `run` to the named runs, for
  example `run --only audit-log-open` while working on one fix. `evaluate` judges
  an existing `target/criterion` directory and `compare
  --previous A --current B` reports the change between two trend files (a
  benchmark more than 25% slower is marked; informational only).
- The manual "Deep assurance" workflow has a hosted Linux `performance-trend`
  job that runs everything and uploads `trend.json` for 30 days. Dispatch it with
  the `performance` scope on any branch to run only that job, without fuzzing,
  Miri, sanitizers or packaging (the default `all` scope runs it among the rest).
  It is not an ordinary pull-request check, because ordinary CI runs only its
  required checks.
- The scheduled "Performance trend" workflow runs the same command every week
  and keeps a history. `perf_trend.py assess --trend T --history H
  --output-history O` compares a trend file with the median of the newest eight
  recorded runs and exits 1 when a speedup is under 60% of its baseline (drift)
  or a rule failed. A baseline counts for at most 50 times its rule's floor, so a
  ratio dominated by a nanosecond-sized fast side (the idle recovery checkpoint
  measured 95,600x to 187,000x on one commit) is judged against a line that
  noise cannot cross. A median time more than 25% above its baseline is only
  reported. The run is appended to the history only when every rule passed and
  nothing drifted, so a regression cannot become the baseline by repeating;
  `--fresh` starts a new baseline after an intended change. The history is
  validated like the manifest: at most 2 MiB and 52 records, exact fields,
  finite positive numbers, regular file only, and one that fails validation is
  reported and replaced, never trusted. `--annotate` also prints GitHub
  annotations. See [Scheduled performance trend](CI-ASSURANCE.md#scheduled-performance-trend)
  for the schedule, cost, notification and how to pause or reset it.
- `tools/ci/test_perf_trend.py` runs in every pull request through the policy
  job. Besides the checker's own behavior, it asserts that every benchmark a rule
  names is still declared in its bench source, so renaming a benchmark without
  updating the rules fails before anything is measured, and that every threshold
  keeps at least a 1.75x margin below the speedup measured when it was added. It
  also covers the history (validation, baseline, drift boundary, recording and
  bounds) and the `assess` command line.
- Rule thresholds are set once: raise one when a fix gets faster for a stated
  reason, never to make a failing run pass. A new fix adds its benchmark pair and
  a rule in the same change.
- The trend job builds benchmarks with `profile.bench` link-time optimization
  off, debug information off and 16 code generation units. A rule compares two
  series of one binary, so this changes the compile time and not the speedup; the
  absolute medians in the trend file come from that build and are trend data.

The application harness also reports `idle_frames`, the frames the application
submitted with a terminal pane during the idle measurement window. It counts
repaints nobody asked for, so a timer that repaints a quiet window shows up as
extra frames before it is visible in CPU. `test_application_trace.py` pins how
the window is counted (pane frames only, inclusive edges, a window outside the
observed trace is an error) and `test_application_benchmarks.py` pins its
comparison: zero is a valid result, one stray frame stays inside the budget, and
three frames in the five-second window (the two-second tick returning) is a
regression. The WSL startup benchmark in the deep assurance workflow now builds
and measures the release binary, so the warm-up helper's CPU and working-set
budgets are checked against optimized code.

## Evidence ladder

1. Unit tests for pure parsing, state, policy, layout, and limits.
2. Integration tests for crate, PTY, shell, persistence, and platform boundaries.
3. Property tests for invariants and hostile structured input.
4. Fuzzing for parsers, protocols, archives, configuration, and terminal input.
5. Deterministic concurrency tests for ordering, cancellation, saturation,
   stale generations, restart, and shutdown.
6. Renderer-neutral geometry, hierarchy, focus, semantic, and clipping tests.
7. Exact controlled raster comparisons for visible behavior.
8. Native workflow and accessibility evidence on each claimed platform.
9. Performance, resource, storage-growth, and cleanup measurements.
10. Packaged-artifact, upgrade, rollback, and uninstall verification.

A narrow pass never overrides a known real-workflow failure.

## Reported terminal regressions

Run `cargo test -p automexia-terminal --bin automexia --locked keyboard_reveal`
for keyboard visibility regressions. Tests use the real Settings catalog and
key/layout paths across customization categories and general settings, checking
the complete focused row rather than only its input control. They include
wrapped help, oversized rows, repeated arrows, Home/End, paging, mouse-to-keyboard
return, fractional font sizes and resize. Font and theme list checks require
complete final cards. Connections Hub tests require selected connections,
workspaces and providers to remain in the painted slice with matching pointer
indices, including grouped rows and scaled/compact cards.

Set `AUTOMEXIA_SETTINGS_PREVIEW_DIR` to a private evidence directory to retain
the fictional Information tags CPU raster. Run
`cargo test -p automexia-terminal --bin automexia --locked keyboard_reveal -- --ignored --show-output`
for warmed p50/p95 JSON microbenchmarks of keyboard/layout/paint and hub
layout/hit-testing. Each iteration also checks selection visibility or identity;
normal CI runs the deterministic regressions. Compare timings only on the same
host and build profile. These exclude GPU/presentation latency and do not certify
native desktop keyboard or assistive-technology delivery.

Command discovery regression tests live beside the palette in
`apps/automexia-terminal/src/renderer/command_palette/navigation_tests.rs`.
They include persistent header Back while scrolled/searching, font/extension
parent return, compact/HiDPI geometry and independent legacy-score equivalence.
Run `cargo test -p automexia-terminal --locked renderer::command_palette::`
and `cargo test -p automexia-terminal --locked bindings::` for categorized
coverage, global query retention, Back/paging, pointer geometry, bounded wheel
state, non-executable navigation, all-platform chord tables and profile overrides.
Actual-configuration tests also disable splits, add custom chords, reject retired
punctuation, apply typed tombstones and replace the profile. Displayed labels for
every catalog action must match effective bindings, not a static platform guess.
Regressions cover missing Linux shortcuts, hardware Copy/Paste key precedence,
non-pane overrides, typed search direction/scope, mode/chain shadowing, repeated reload storage bounds and
independent left-arrow coordinates. Coordinate checks do not certify GPU pixels.

The repository gate in `tools/xtask/src/main.rs` additionally rejects missing
chords or mode guards in either Windows or Unix tables and restored punctuation
aliases. Its mutation test complements runtime table tests. Regenerate only
through `cargo xtask generate keybindings --version 1.3.1` when Automexia defaults
change; review the classic inventory and manifest diff and retain pinned bindings.

The Windows model benchmark measured browse/search/Back at 52.142 microseconds
(30 samples; no statistically detected change from the prior baseline).
Effective-label reload measured 112.53 microseconds and runs on configuration
changes, not per key/frame. Repeated reload tests retain stable label capacity.
Reproduce with `cargo test -p automexia-terminal --bin automexia --locked benchmark_palette_browse_search_and_back -- --ignored --nocapture`.
These are model timings, not physical keyboard or desktop-frame latency.
The native test snapshot adds a privacy-safe `palette_accessibility_summary`;
it is evidence plumbing, not a platform screen-reader implementation.

For native review, wait for application readiness, open the palette, visit all
seven categories by keyboard and mouse, return by Back/Alt+Left, search from inside
a category, clear the query and verify restoration. Hold Enter during category
entry and verify no command runs. Resize and scale before pointer activation;
verify the visible row is the activated row, the scrollbar remains discoverable,
and the prior pane retains input focus after Escape. Test split/clone chords
with two different profiles/directories, verify independent child sessions, then
check shell Ctrl+R/D and explicit overrides. Capture controlled CPU/GPU frames
and current Narrator/NVDA, VoiceOver or Orca events on each claimed platform.
Source-model tests cannot replace those native or exact-pixel checks.

For pane-close regression coverage, run
`cargo test -p rio-vt --features pty --locked performer::workers::` and, on
Windows, `cargo test -p automexia-terminal --locked native_context_close_does_not_wait_for_conpty_grace -- --nocapture`.
The latter opens real idle CMD and PowerShell ConPTYs, captures exact synchronization
handle before close, checks Context removal below a conservative 250 ms guard,
then separately requires worker join and actual child exit. It is not a native
window-present latency measurement. Deterministic gates cover unfinished workers,
native TLS destruction, panic, capacity recovery and repeated cleanup. Preserve
the initial failing evidence; never infer child exit from bookkeeping alone.
On each desktop, also test WSL or native Unix shells, split/local-tab
close under output and resize, sibling responsiveness, late exits, and application
quit. Retain native process-tree and frame evidence before claiming that platform.

### Window dismissal and saturated native shutdown

On Windows, run `cargo test -p teletypewriter --locked --lib -- --nocapture`
and `cargo test -p teletypewriter --locked --test pty_lifecycle`.
The saturated native-pipe regression waits for the real 64 KiB ring to fill,
retires its consumer twice, and requires a producer completion acknowledgement
within 500 ms. Its failing baseline restores consumption before asserting, so
the test does not leak a blocked writer. The final-tail regression waits for
native EOF before reading, compares exact retained bytes through 1/7/14/64-byte
reads, and checks empty reads between chunks.

Pane close must not depend on the program in the pane. One regression fills the
input pipe until the writer worker is blocked in its native write and requires
the drop to finish within five seconds; it closes the read end before it
asserts, so a failing baseline leaves no thread behind. Another drops many new
readers whose pipes stay silent. The ring tests require a message that crosses
the 64 KiB wrap to be accepted and delivered by one call each. A real ConPTY case
closes a silent and an output-flooding program that never read their input. The
pull-request Windows job runs these with the rest of the library tests.

The real ConPTY regression runs a bounded profile-free PowerShell output
fixture, observes ring saturation, then exercises explicit shutdown and fallback
drop twice each. It captures the exact process handle before close and verifies
that it is signalled; explicit shutdown also checks the Job is empty. The
existing native grace/force and ten-second cleanup ceilings are unchanged.
Run `cargo bench -p teletypewriter --bench pty_io --locked` for native startup,
1 MiB output and clean-exit measurements with 30 samples per group. Compare on
the same host; these are process/pipe measurements, not native window-dismissal
latency.

`cargo nextest run -p teletypewriter --test conpty_handle_lifetime --locked`
runs a Windows-only, isolated-process resource regression. It launches the real
PowerShell fixture, resizes, waits for successful exit and fully joins teardown.
A bounded three-cycle stable handle count establishes native readiness; each
of twelve subsequent cycles must recover the exact baseline. Four missing-child
launches must also recover every handle. The test belongs to the serialized
native PTY group. This detects leaks on both successful and failed attachment,
not just slow visible window dismissal.

`cargo test -p rio-vt --lib --locked performer::tests::resize_worker`
includes a deterministic final-output race: hold the real terminal lock, deliver
literal final bytes, reach EOF, then release the lock. It checks exact parsed
text for zero reads, would-block and the compiled platform's native EOF, and
preserves unrelated error propagation. This is worker/lock evidence, separate
from native editor final-output/exit and live-resize tests.

The controlled `tests/integration/resize-stress-windows.ps1` harness separately
requires secondary and final windows to stop being visible within 500 ms while
retaining its process-tree exit ceiling. The contract checker and mutation suite
reject missing/reordered dismissal, a shared-service join before Quit dispatch,
missing saturation wakeups, EOF before pending bytes, or relaxed thresholds.
Source ordering and process tests do not replace running that desktop harness.
On each native desktop, check single/multiple windows, active/background panes,
confirmation Cancel/Close, explicit Quit, output storms and sibling focus.
Linux/macOS compositor timing, WSL teardown and assistive-technology delivery
remain separate platform evidence until those exact scenarios run.

The native Windows modes of `resize-stress-windows.ps1` wait for the complete
fictional context fixture before they start (git `main`, Kubernetes, cloud,
Docker `local`, Terraform `workspace` and environment `demo`). The Kubernetes and
cloud segments are whole two-part labels joined by ` · ` (a middle dot with a
space on each side), such as `automexia-lab · platform` and
`development · eu-west-1`; which part a tag shows is chosen later by the tag
settings. A fixture list that expects only one part never matches the published
snapshot and stops with "The complete deterministic context fixture was not
published after startup".

Run the explicit Criterion model benchmark with
`cargo test -p automexia-terminal --locked benchmark_palette_browse_search_and_back -- --ignored --nocapture`.
It measures the actual palette browse/search/Back path with fixed public input;
reports are under `target/qa/palette-navigation-01/criterion`. This development
model measurement is not native rendering/input latency or a speedup claim.

[Terminal maintenance status](TERMINAL-MAINTENANCE-REQUIREMENTS.md) identifies
existing owners and known verification limits for reflow, rendering, input,
process exit, Unicode and graphics.
[Terminal interaction status](TERMINAL-INTERACTION-REQUIREMENTS.md) records
current palette, shortcut, preference, preview and accessibility ownership.

Treat these as regression inventories, not passing evidence. Reproduce the
reported path at the exact revision, retain its first failure, extend existing
tests, and update the matching feature-test reinforcement entries when code
changes. Source inspection alone cannot close a native workflow failure.
These documents introduce no new test commands or relaxed quality thresholds.

## Native platform ownership

Native boundary regressions run through `cargo test --locked -p teletypewriter --lib`
and `cargo test --locked -p rio-vt --lib`. They cover PTY descriptor inheritance,
OSC 52 denial, bounded unfinished images and real-worker idle expiry. The expiry
case intentionally waits ten seconds and joins its worker. The macOS native CI
also runs `platform::macos::tests::native_locale_`; a Linux path-conversion test
does not replace those Foundation/libproc checks. Linux package resource contracts
run with `python -m unittest tools.ci.test_release_runtime` and the application's
`automexia::shell_integration::` tests. Construction, signing and installation of
final packages remain separate release evidence.

Windows, Linux/BSD, and macOS claims require native runs on the named platform
for PTY/process behavior, windowing, input, clipboard, IME, accessibility,
packaging, and credential integration as applicable. Cross-compilation and
mock adapters are supporting evidence only. Unrun platforms remain explicit
external gates and are never reported as passing.

Pull request checks compile the workspace on Windows and run only the updater
tests there. A test that compares paths or quoted words must still hold with
Windows separators: build the expected word with the same quoting function, or
use a fixed path, instead of writing quotes around a temporary folder by hand.

## Terminal conformance

Terminal tests cover:

- CSI, OSC, DCS, APC, hyperlinks, titles, and alternate-screen behavior;
- UTF-8, Unicode widths, combining marks (at most 64 per cell, and never shared
  between the cells of one OSC 8 hyperlink), emoji, CJK, bidi, and controls;
- zero, boundary, maximum, oversized, fragmented, malformed, and repeated input;
- scrollback, reflow, selection, search, cursor, and viewport state;
- Sixel, Kitty, and iTerm2 image limits and lifecycle; and
- parser recovery after invalid or interrupted sequences.

Independent oracles compare exact bytes, cells, cursor state, modes, visible
rows, semantic events, and final images where appropriate.

Cursor addressing and soft wraps have their own tests in `rio-vt`, taken from the
behaviour Ghostty's terminal tests pin down and checked against the DEC and xterm
descriptions: relative cursor moves (CUU, CUD, CNL, CPL, VPR) stop at the margin
of the scrolling region the cursor is in; CHA, HPA, VPA and VPR address the
scrolling region, not the screen, while origin mode is set; erase and the line
scrolling commands (IL, DL, SU, SD, RI) end a soft wrap whose next row changed
and keep the wraps of rows that moved together; and a combining mark written
while a wrap is pending attaches to the character in the last column. Further
cases, adapted from Rio's tests, cover DECSC and DECRC saving origin mode per
screen; CBT dropping a pending wrap and reaching the first column when no tab stop
precedes the cursor; each screen keeping its own kitty keyboard flags across
modes 47, 1047 and 1049; and copy taking a wide character that wrapped from the
row below its leading spacer.

Redraw completeness has its own tests in `rio-vt`, taken from the behaviour Rio's
terminal tests pin down. The renderer keeps a copy of the visible rows and
refreshes only the rows the terminal marked, and it is woken only when the
terminal reports damage, so every operation that changes what is on screen must
mark it. A seeded random-input test (`damage_burst_tests`) drives bursts of text,
control sequences, scrolling and resizes through the parser and compares, after
each burst, the incrementally refreshed copy with a fresh one; it also requires
that every changed row carries its own mark and that the burst was announced. It
runs 200 seeds by default and names the seed and the last bursts when it fails,
so a failure reproduces. Changing the cursor's visibility, shape or blinking is
damage of the cursor row (`cursor_style_tests`), and repeating the current style
is not.

Synchronized output (`CSI ? 2026 h`, and the older `DCS = 1 s` form) has parser
tests in `rio-vt`. Output that arrives before the begin marker in the same read
is applied at once, and everything after the marker is held until the end marker,
the 150 ms timeout or the 2 MiB limit. The tests split a stream at every byte to
show that the result does not depend on where PTY reads end, and a PTY worker
test shows that a program which exits inside an update keeps its last output.
The `sync_frames` case of the `vt_input` benchmark measures framed redraws in
reads of the worker's size.

Kitty Unicode placeholders have their own tests in `rio-vt`
(`kitty_upload_tests`, `ansi::kitty_virtual`, `ansi::graphics::kitty_texture_tests`),
taken from the behaviour Rio's tests pin down. They feed real APC sequences through
the parser and record what reaches the renderer: `a=t` followed by `a=p,U=1` must
queue the pixels exactly once, a re-place must not resend them, a retransmit of a
placed image must, and an image the alternate screen overwrote must come back when
its screen does; deleting image data must return its bytes to the memory budget and
free its texture; and a placeholder cell with no underline colour must resolve to
the image's placement (the lowest id when several exist, never a different image's).
The virtual placement table is bounded, and the `kitty_unicode_placeholders` and
`kitty_placeholder_resolve` cases of the `vt_input` benchmark measure the input path
and the worst-case lookup with a full table.

### esctest conformance report

The `Terminal conformance (esctest, report only)` job of the manual `Deep
assurance` workflow (scope `all`) runs the
[esctest2](https://github.com/ThomasDickey/esctest2) suite against `rio-vt` and
publishes its tally and the failing tests by class in the job summary, with the
full log as an artifact. It never fails a build for a failing test: the list is a
ranked set of gaps to read, and a drop in the passed count after a change to
`rio-vt` is worth a look. A full run takes well under a minute.

esctest cannot see a screen, so the runner gives it one without a window. It
starts esctest on a pty and connects the pty to `esctest_terminal`, a headless
example in `rio-vt` that feeds what esctest writes to the terminal core and writes
the replies back. The same two programs run in any disposable environment:

```
cargo build -p rio-vt --example esctest_terminal
git clone https://github.com/ThomasDickey/esctest2 <directory>
git -C <directory> checkout <ESCTEST2_COMMIT from .github/workflows/nightly.yml>
python3 tools/ci/esctest_report.py --esctest-directory <directory>/esctest \
  --terminal target/debug/examples/esctest_terminal --log esctest.log
```

Arguments after `--` go to esctest, for example `-- --include=DECSTR`.

esctest2 is GPL-2.0. The workflow fetches it at a pinned commit and starts it as a
separate program; it is never copied into the repository, built into Automexia,
or linked with it, so the Automexia licence is unaffected. Move the pin by
changing `ESCTEST2_COMMIT` on that job.

esctest reads the screen back through DECRQCRA, which asks the terminal for a
checksum of a rectangle of cells. Asked one cell at a time, that reads out text a
program did not write, so `rio-vt` ignores DECRQCRA and XTCHECKSUM unless its host
calls `Crosswords::enable_checksum_reports`. Only `esctest_terminal` does; the
application never does, and a program in a user's terminal gets no reply.

## PTY and process lifecycle

Run `cargo test --locked -p corcovado --lib` and
`cargo test --locked -p corcovado --test test test_custom_evented` for native readiness.
Run both `loom_channel_readiness` and `loom_channel_registration` integration
targets with `RUSTFLAGS="--cfg loom --check-cfg=cfg(loom)"`. Verify seven executed
model tests, including four intentional invalid-order canaries. A zero-test run
without that configuration is not validation. Native Windows/Linux evidence does
not certify macOS/BSD, ARM, queue admission or controlled channel throughput.


PTY tests exercise real supported adapters with exact executable and argument
arrays. They cover launch, ordered input, resize storms, output storms,
interrupt, EOF, exit status, cancellation, close, child trees, and application
shutdown.

Assertions include forbidden side effects: no shell evaluation for structured
actions, no implicit Enter, no cross-session input, no stale publication, no
orphan child, and no leaked handle or worker.

Application and window teardown tests broadcast an idempotent shutdown request
to every active, background, split, pane-tab, and parked PTY before destructors
join workers. Native many-session tests record exact temporary-fixture process
identities before close, because a pseudoterminal host may reparent descendants;
parent-count sampling alone is insufficient. The owner and every recorded
identity must exit within the declared wall-clock ceiling. Repeated broadcasts
must not duplicate shutdown messages or extend that ceiling.

Run `cargo test -p automexia-terminal --bin automexia --locked parked_` for
parked-session exit and restoration regressions. These tests belong to the
desktop binary, not its services library; a zero-match run is not evidence.
The journal covers six mixed split/local-tab exit orders over repeated cycles,
exact shutdown recipients, connected silent survivors, weak-owner cleanup,
unknown and late exits, independent managers, undo/redo and alternating window
sizes/scales. Final-pane geometry includes configured scaled panel margins.
Invalid geometry must preserve undo and foreground selection. Zoom/unzoom
regressions require both layouts to retain the new extent and DPI. The restore
wrapper refreshes cell metrics and PTYs before visibility; model checks alone
do not prove native presentation, shell continuity or process-tree cleanup.

Unix PTY results do not prove ConPTY behavior, and Windows results do not prove
Unix process-group cleanup. Native claims name the operating system and
architecture that actually ran.

Tests in one binary run side by side, and a test that is starting a program can
hold a copy of another test's file handles for a moment. A test that releases a
file lock and takes it again therefore unlocks it by name; closing its own
handle is not enough.

## Windows, tabs, panes, and input

Model and integration tests cover independent windows and PTYs, global tabs,
pane-local tabs, fresh and cloned splits, route isolation, focus movement,
divider resize, pointer routing, selection, clipboard, IME, search scope,
command navigation, and modal isolation.

Command-result navigation tests must resize before using Ctrl+Shift+Up/Down and
inspect every badge draw, not only the latest selected result. Raw shell bytes
must traverse VT lifecycle, reflow, visible snapshot, navigation, projection,
and drawing; result IDs must be unique, label rectangles pairwise disjoint, the
prior output boundary must own a shared prompt row, and prompt/route/PTY input
state must remain unchanged. Compare every badge rectangle with every co-located
prompt-context chip under the shared right reservation. Controlled rasters must
freeze both completion datetime and duration before the zero-tolerance diff.
The combined reflow-navigation-snapshot benchmark guards the terminal-owned
cost; native backend frames remain a separate visual gate.

Test every transition with one and multiple panes/tabs, rapid closure, stale
route IDs, shutdown, tiny through high-resolution viewports, and keyboard-only
operation.

## Configuration and persistence

Persistence tests cover:

- canonical round trip and supported predecessor formats;
- missing, corrupt, truncated, duplicate, oversized, and unknown input;
- read-only, permission-denied, disk-full, and interrupted writes;
- temporary-file creation, flush, atomic replacement, and last-known-good
  recovery;
- concurrent readers/writers and compare-and-swap where used;
- private permissions and link/replacement checks;
- migration, rollback, disable, uninstall, and restart; and
- storage-tree and digest comparison before and after cleanup.

Fixtures use fictional stable values or isolated temporary paths. Never snapshot
the real user profile, host, environment, Git identity, or shell history.

## Recorded behaviour

Some tests record what the product does today, so that code can be moved and
split without changing it:

| What is recorded | Test | Recordings |
| --- | --- | --- |
| Key and mouse routing per platform, and the Ghostty tables | `apps/automexia-terminal/src/bindings/snapshot_tests.rs` | `src/bindings/snapshots/` |
| Which settings exist, what each change stores and resets, and the preferences file | `apps/automexia-terminal/src/settings_snapshot_tests.rs` | `src/snapshots/` |
| What the commands print, how they exit and which files they write | `apps/automexia-terminal/tests/behaviour_snapshots.rs` | `tests/snapshots/` |

A difference means behaviour changed. A refactoring must not cause one. When a
change is intended, record it again and review the diff of the `.snap` files as
part of the change:

```sh
INSTA_UPDATE=always cargo test -p automexia-terminal --bin automexia snapshot_tests
INSTA_UPDATE=always cargo test -p automexia-terminal --test behaviour_snapshots
```

The key tables are compiled and compared on every platform, including by the
manual native workflow on macOS. They therefore set every value that differs by
build host, such as the default hint's mouse modifier, instead of taking the
default.

The settings and command recordings hold Linux values and are compiled on Linux
only, which is where CI runs the workspace tests. The command tests run the real
executables with an empty environment and one stand-in program on `PATH`.

## Explicit local tools

Windows process regressions retain a live native process handle before cancellation
or before releasing an acknowledged parent to exit. They assert that same handle
is signaled immediately after capture; post-cleanup PID lookup is not an exact
identity oracle. The descendant regression runs four concurrent workers with
25 cycles each, both inherited-pipe and closed-pipe children. Failure-only later
observations remain diagnostic and never convert a failed assertion into a pass.
The full Cargo runner still owns the process-control tests. On Windows the
short-lived child workloads use a native fixture built with Cargo's target
compiler through a dev dependency. The tests exercise the same handle, byte,
and cleanup limits without making child retirement depend on unloading the
full application test image.

Directory handoff tests use `cargo test -p automexia-terminal --lib --locked amx_open_`.
Editor tests use `cargo test -p automexia-terminal --lib --locked amx_edit_`.
Run `amx_edit_benchmark_checked_uri_encoding` explicitly with `-- --ignored --nocapture`;
its checked URI timing excludes metadata, process and desktop latency. The real
post-build CLI tests cover configuration, disable/override, exact paths and
positions without launches or writes. Eleven scenarios run through each available
shipped native shell. The guest suite also checks file symlinks and import isolation.
Repository navigation uses the `amx_repo_` library filter and explicit ignored
`amx_repo_benchmark_checked_remote_parsing` benchmark. Real temporary Git repositories
must prove exact root/issues destinations, selected remote ownership, unchanged
config/files, missing-remote rejection and credential-free diagnostics. The guest
and native CLI fixtures include mixed-case SSH GitHub/GitLab hostnames while
retaining path casing; unit negatives reject similarly spelled unapproved hosts.
The guest suite must use guest metadata. The post-build harness runs eleven scenarios
per available shell. No browser or authentication is needed for these tests;
parsing benchmarks do not measure Git or desktop latency.
The permanent post-build harness also checks nested Git discovery with `insteadOf`
rewriting and a deliberately different push URL; only the fetch destination wins.
Editor tests decode the URI independently for spaces, Unicode, literal percent,
hash and apostrophe filenames and prove project preferences cannot override user
disable. Seven literal documented search examples retain exact offline URL oracles.

On an installed native desktop, manually open a disposable file at a known
line/column in both supported editions, check permission/UNC prompts, missing
registration and focus/close behavior. Do not mark preview-only execution as
actual editor-window evidence. Native Linux/macOS Rust and desktop checks must
be recorded separately from Windows-backed WSL. Preferences remain untouched
outside isolated fixtures; do not run this test using a real user configuration.
Windows local-tool cleanup additionally verifies empty job accounting and native
signals from bounded member handles pinned before termination. The process suite
includes 100 concurrent descendant cycles and an isolated exact handle-recovery
measurement with 20 captures per console mode. A later diagnostic wait preserves
the immediate failure. Verify member handle signals alongside leader exit and
pipe EOF. These fixtures measure Windows process capture and cleanup.
Run the ignored `amx_open_benchmark_checked_guest_mapping` test explicitly with
`-- --ignored --nocapture` for checked pure conversion timing, not desktop latency.
The post-build native CLI harness verifies exact directory previews and no writes;
the guest runner additionally proves POSIX symlinks and isolated Python imports.
Neither opens a file manager. Manually check a disposable directory through the
real installed desktop association on every claimed platform, then close it.
Do not substitute Windows-backed WSL previews for native Linux Rust or macOS
execution, native desktop visibility, accessibility or handler-failure evidence.

```text
cargo test -p automexia-terminal --lib --locked amx_local_ -- --nocapture
cargo test -p automexia-terminal --lib --locked amx_process_ -- --nocapture
cargo test -p automexia-terminal --lib --locked amx_local_benchmark_checked_parsing -- --ignored --nocapture
cargo test -p automexia-terminal --lib --locked amx_local_guest_path_benchmark_checked_filtering -- --ignored --nocapture
python tools/ci/test_amx_guest_bridge.py
python tools/ci/check_amx_guest_native.py --binary target/debug/automexia.exe
```

Run the guest entrypoint inside the selected WSL distribution, supplying its
translated path to the built Windows executable. It requires installed Python
and ripgrep; missing prerequisites fail rather than becoming passing skips.
The tests cover exact guest process identities, EOF/cancellation/deadlines,
descendant retirement, default ignore/privacy rules and hostile Python import
paths. Tealdeer argument/cache policy uses an isolated client fixture; a real
installed tealdeer cache remains a separate native check.
The independent client fixture also records exact calls for unsupported versions,
missing cache, invalid UTF-8 and hostile control/bidi output. Failures must not
publish partial examples, disclose client diagnostics, request updates or execute
an example. This proves adapter behavior, not a sandbox for an installed client.

The WSL suite also places harmless `python3` canaries in project-relative search
locations. Dot, empty and relative PATH entries must not execute them before
Python isolation. All-relative PATH must fail, while an explicit absolute custom
interpreter/client location retains precedence. Reset each canary between cases
so an earlier failure cannot contaminate a later assertion. Pure tests enforce
8192-byte/256-entry limits, POSIX splitting on Windows and control rejection.
The checked filter benchmark asserts exact ordered output, not interpreter or
desktop latency. These bootstrap cases are inapplicable to a native Unix binary;
skips there must not be presented as Windows-backed WSL validation.

The library tests exercise stream ceilings, malformed records, redacted errors,
pre-cancellation and actual native child cleanup. The ignored child fixture is
invoked only by its parent tests; run the benchmark by its exact name and require
one executed test. Its 500-file/500-match parsing workload checks output on each
iteration and measures parsing, not process, disk, shell or desktop latency.
Native text search includes a match before a NUL beyond the first read buffer,
beside an ordinary text file. Checking only a leading NUL missed this regression:
ripgrep can emit a match before its end record identifies the file as binary.
Require exact retained text and unchanged fixture files on Windows and WSL.
Parser tests cover interleaved files, binary-only results, required fields,
duplicate fields and identities, incomplete lifecycles, invalid binary offsets,
post-summary records and independent complete-output benchmark assertions.
Windows console cancellation and WSL supervision do not certify the native Unix
Rust adapter. Complete that adapter's lifecycle tests on each claimed native OS.

## Shell integration

The Google command's post-build smoke is part of `cargo ready`. To run it
separately after building the application, use
`python tools/ci/check_google_command_native.py --binary target/debug/automexia`
(append `.exe` on Windows). It prints the shells actually executed, checks the
real CLI's offline preview and lack of config writes, and sources each native
adapter twice with normal, collision, disabled and missing-executable cases.
All child runs are bounded; queries are fictional and no browser is opened.
Windows/WSL checks do not establish macOS or native Linux desktop behavior.
Interactive CMD DOSKEY, browser association and actual page loading remain
native manual gates; test quoted spaces and `&`, disabled integration, a prior
`amx` macro and a missing default browser without entering private data.

Run focused contracts with
`cargo test -p automexia-terminal --lib google_command_` and the correctness-
checked microbenchmark with
`cargo test -p automexia-terminal --lib google_command_benchmark_checked_encoding -- --ignored --nocapture`.
The benchmark checks exact encoded bytes on every operation; it measures URL
construction only, not shell startup, browser startup, PTY or network latency.
The reinforcement checker/mutation suite guards limits, encoding, privacy,
native capture, shared launch ownership and post-build readiness dispatch.

Supported-shell tests verify session-local provisioning, prompt boundaries,
status/duration/path/Git metadata, object-preserving listings, disable/remove
behavior, missing-resource fallback, quoting, Unicode, and startup cleanup.

`tools/ci/test_shell_integration.ps1` runs on Windows only, under both `pwsh`
and `powershell`. Pull request CI does not run it, nor the application and
workspace tests on Windows, so run them on a disposable Windows runner after
changing shell integration, the installer or a Windows path.

Bash, Zsh and Fish on Linux read the `os-release` identity in their own process
(`__automexia_os_identity`), where each used to start a subshell and then `sh`, `dd` and
`awk`, which is slow under WSL, and they attach their prompt hooks and publish the identity
frames without a subshell (Bash 4.4 and newer for the `PROMPT_COMMAND` probe; Zsh looks its
own path up with a bounded scan of `PATH` instead of capturing `whence -p`; the `commands`
table would read every `PATH` directory). Fish also reads the kernel name from
`/proc/sys/kernel/ostype` instead of starting `uname` three times, and keeps `uname` for
systems without it. Fish has no byte-level strings and cannot hold a NUL, so its parser
answers only for a file of printable ASCII lines inside 60,000 bytes and 2,000 lines
(the helper's limits are 64 KiB and 2048 lines); a file with any other byte, including
bytes that are not valid UTF-8, a NUL or a long file goes to the helper, and its read is
bounded by `fish_read_limit`. The `tools/ci/test_shell_integration.sh` parity test compares
each parser with the awk helper, which stays the reference for other systems, on 541
files: the structural limits (64 KiB and 2048 lines, with exact boundary sizes), every
quoting and escape rule, key matching, carriage returns, control characters, invalid
UTF-8, over-long values, a seeded generated corpus and eight shipped distribution files.
Bash and Zsh must match on all of them; Fish must match on exactly the files its rule
accepts (224) and defer every other, and must accept the shipped files. A file with a NUL
byte is deliberately sent to the helper, and the test proves the helper is then asked
exactly once. A second test runs each integration with an empty `PATH`, so any program it
tried to start would print an error, and checks the published identity (for three
`PROMPT_COMMAND` shapes in Bash); where `strace` exists it also asserts that sourcing starts
no process and no subshell beyond the shell itself (Fish's own thread is not a process).
Run `bash tools/ci/test_shell_integration.sh` to repeat both. Sourcing the integration in a
fresh shell took a median of about 10.2 ms before and 6.6 ms after in `bash --noprofile
--norc`, about 14.3 ms before and 10.4 ms after in `zsh -f`, and about 35 ms before and 30
ms after in `fish --no-config`, on a four-core Linux container, with `sh`, `dd`, `awk` and
`uname` and their forks removed; WSL pays more for each start. Parsing is not what remains in
Fish: `python3 tools/ci/measure_shell_startup.py --shell fish` (see [Shell integration load
time](#shell-integration-load-time)) shows about 1.5 ms of parsing and, before the encoder
below, about 20 ms of work, about half of it in `__automexia_base64`, whose per-byte `math` and
`string sub` command substitutions cost about 70 to 80 microseconds each in Fish against about
8 for the builtin inside. The encoder now takes every byte in one `printf`, computes the four
alphabet positions of a group with `math` inside one command substitution and looks them up by
index in an alphabet cached for the session; the OS parser answers the common double-quoted
shape and the `NAME`, `PRETTY_NAME`, `ID` and `VERSION_ID` lines with a single `string match`
each; and the prompt hook skips empty selector hints. `test_shell_integration.sh` still holds
the encoder to RFC 4648 on the same inputs, and the identity parity files above are unchanged.
A hosted Linux run measured the total load at 14.8 ms before and 6.6 ms after, and a hosted
macOS run 29.8 ms before and 16.0 ms after. The test seam `AUTOMEXIA_OS_RELEASE_FILE` replaces the system
file the way the helper's first argument does and is not a user setting.

The Bash behavior checks in that script pass in any locale. Without UTF-8, the integration
splits the two bytes of the prompt's λ across `\[` and `\]` so that Readline counts one column,
so the check compares the prompt with those markers removed, and the listing badge checks spell
their glyphs as UTF-8 bytes. `LC_ALL=POSIX bash tools/ci/test_shell_integration.sh` repeats that
case, which is what a WSL guest started by the hosted Windows runner gets.

`amx cd <place>` is covered in three layers. The Rust unit tests of `places.rs` cover name
resolution, bounds and the drive mapping, and the places of `amx.toml` (validation,
precedence, native and guest expansion, an unusable file) beside the shared reader
in `command_preferences.rs`; the `amx_cd_benchmark_*` tests are ignored microbenchmarks
(`cargo test -p automexia-terminal --lib --release -- --ignored amx_cd_benchmark --nocapture`). `python3 -m unittest tools.ci.test_amx_cd_wrappers`
runs the real Bash, Zsh, Fish and PowerShell `amx` functions against a stand-in helper (a shell
that is not installed is skipped) and pins the exact Command Prompt `amxcd` macro and its
opt-outs. `tools/ci/test_amx_cd_windows.ps1` runs natively on Windows: the real `amx` function
in Windows PowerShell 5.1 and PowerShell 7, and the real `automexia.cmd` loader, whose macro
table is read back with `doskey /macros` and whose listed macro is replayed in a batch file
(the one change is the loop variable written `%%i` there). A doskey macro only exists in a
console, so typing it at a live prompt remains manual scenario SHELL-05. Pull request CI does
not run the Windows script; run it on a Windows machine or runner before changing the shell
functions or `automexia.cmd`.

The PowerShell test wrapper captures the real shell-identity stream from an
isolated child, asserts its user and path fields internally, and then discards
the stream so machine identity values do not enter local or hosted logs. CMD
identity fixtures use stable fictional values instead of live account or
executable-path data.

Repository-owned readiness status lines identify completion state, isolated
Cargo targets, and the debug smoke executable with stable logical labels rather
than contributor-specific managed-state or workspace paths.

The summarized workspace-test process is owned by a Unix process group or
Windows Job Object. It has a 30-minute deadline and a 16 MiB stdout ceiling;
exceeding either terminates the owned tree and retains only bounded failure
diagnostics. Compiler stderr remains live. The xtask tests use a real child to
prove success, pre-spawn zero-bound rejection, deadline cleanup, and output
overflow cleanup without relying on arbitrary sleeps as the result oracle.

The native shell remains the independent oracle for command editing, history,
completion, quoting, and pipeline objects.

The ConPTY history regression uses an isolated, non-persistent PSReadLine
history fixture and explicit Emacs mode. It waits for a fixture-owned prompt,
exercises Up Arrow, Ctrl+R, cancellation and Ctrl+D on an empty line, asserts
child exit and absence of a history file, and bounds captured output to 1 MiB.
Raw shell output is never included in its failure diagnostics. This native
adapter test does not substitute for graphical shortcut routing or other
shells' editing modes.

## Images

Image tests bound input bytes, dimensions, decoded pixels, frame counts, cache
size, and lifetime. Local preview tests cover regular files, links, replacement,
permissions, unsupported formats, malformed data, cancellation, stale results,
and cleanup.

Protocol images are tested through parser state, terminal state, visible
viewport, renderer data, and exact controlled pixels.

## OpenSSH interoperability and inventory

Public SSH tests use an authorized loopback fixture or ordinary manual system
OpenSSH. They verify that terminal input, paste, resize, search, selection, exit,
and cleanup behave like local sessions while OpenSSH keeps credential and
network ownership.

Inventory tests use only explicitly selected synthetic configuration files.
They cover includes, duplicates, invalid syntax, oversized files, links,
replacement, revocation, public metadata, last-known-good recovery, and absence
of credential persistence or passive network work.

## Extension contract runtime

Public extension-maintenance tests verify version negotiation, strict bounded
messages, capability denial, route/session isolation, cancellation, queue
saturation, stale generation rejection, disable, uninstall, worker restart, and
shutdown.

Optional code cannot obtain ambient filesystem, network, credential, process,
terminal-history, clipboard, or PTY authority. Extension failure must not break
the basic terminal.

## Accessibility and visual assurance

Visible changes require three separate layers:

1. renderer-neutral geometry, hierarchy, focus, relationships, clipping,
   z-order, contrast, reduced motion, and semantic assertions;
2. deterministic controlled raster goldens with exact comparison; and
3. native frames plus accessibility tree/event evidence on each claimed
   platform.

Native visual readiness must be coupled to a successfully presented matching
frame. A control consumed after draw-data construction is exercised on the next
forced frame; a dropped or skipped frame publishes no checkpoint. Before a
retained desktop capture, the driver establishes foreground ownership and
rejects detectable native dialog occlusion, positions the complete physical
client on the capture display, and rejects non-opaque client pixels. It then
requires two consecutive identical full-frame pixel digests inside a bounded
deadline. Controlled renderer comparisons hold a fixed unsent editor sentinel
and require frame-skip identity to include the physical surface extent; only a
successfully presented frame may be cached. Backend-to-backend equality is
evaluated only after each frame independently passes the automated checks.
Manual and independent visual review remains a separate release gate.

Cover small through high-resolution viewports, 100ÃƒÆ’Ã‚Â¢ÃƒÂ¢Ã¢â‚¬Å¡Ã‚Â¬ÃƒÂ¢Ã¢â€šÂ¬Ã…â€œ300% scale,
light/dark/high-contrast themes, long and localized text, Unicode, IME, empty
and error states, modal stacking, keyboard and pointer input, focus restoration,
and motion enabled/disabled.

Automated accessibility checks do not replace current Narrator/NVDA, VoiceOver,
and Orca evidence for releases claiming those environments.

### Appearance, transparency and preference isolation

Run `tests/integration/unix-session-ui.py --appearance-only` against a
`visual-test-hooks` application build. The matrix covers clean defaults and all
eight bundled themes. GPU cases set 50% opacity through the settings UI, restart
with that saved value, reset to inherited configuration and restart again. CPU
cases verify opaque clean startup. The Windows `-OpacityOnly` native scenario
also checks the opaque CPU fallback with saved transparency.

On Wayland, the fixture changes its owned compositor backdrop between black and
white and compares native body pixels with source-over blending. Its explicit
ANSI-cell case detects double alpha multiplication independently of screenshots
accepted as goldens. X11 and macOS check native opaque body pixels plus retained
settings state; those cases alone do not prove compositor transparency. The
settings raster matrix separately compares card interiors on black and white
backdrops so a transparent card cannot be blessed by a defective golden.

Native fixtures use isolated HOME, XDG, application and legacy configuration
paths. Only display/toolchain environment capabilities are inherited. Cleanup
must remove the owned profile on both success and failure; injected failure tests
also verify that a separate normal-profile sentinel remains unchanged. Never
reset or delete an ordinary user's preferences to prepare a visual test.

### Bound visual captures and deliberate defects

The visual surface inventory follows production ownership. The controlled
gallery supplements these existing owner tests; it does not replace interaction,
accessibility or native presentation evidence.

| Surface | Production owner under `apps/automexia-terminal/src/` | Evidence layers |
| --- | --- | --- |
| Cells, scrollback, ANSI styles, selection, cursor, Unicode and links | `grid_emit.rs`, `screen/grid_lifecycle.rs`, `renderer/custom_cursor.rs`, `hints/` | Parser/grid invariants, controlled terminal raster, shell output captures, native resize/selection checks |
| Header, tabs, title buttons, active/inactive states, footer | `renderer/island.rs`, `renderer/session_footer.rs` | Geometry and hit bounds, contrast matrices, native theme/opacity/window checks |
| Panes, separators, viewport padding and background | `layout/`, `screen/mod.rs`, `renderer/mod.rs` | Layout/resize tests, settings raster, native pane/opacity checks |
| Command colors, timestamps, tags, inline tables and suggestions | `renderer/command_input.rs`, `renderer/command_info.rs`, `renderer/command_results.rs`, `renderer/devops_status.rs`, `renderer/inline_tables.rs`, `renderer/suggestions.rs` | Actual grid snapshots, narrow/scaled ink tests, shell boundary regressions, customization raster |
| Settings, themes, fonts, shared color picker and extension settings | `settings_view.rs`, `settings_catalog.rs` | Every catalog control and dependency tests, keyboard/IME/focus tests, 25-surface raster matrix, native preview/save/cancel checks |
| Palette, menu categories, marketplace, shortcuts and last-command actions | `renderer/command_palette.rs`, `renderer/command_palette/` | Navigation/geometry/contrast and key-label pixel tests, native category navigation |
| Connections, credentials, profiles and workflow review | `renderer/connection_hub.rs`, `renderer/connection_hub/` | Bounded forms, focus/scroll and modal-isolation tests, native connection workflows |
| Search and scrollbars | `renderer/search.rs`, `renderer/scrollbar.rs` | Geometry snapshots, search/input owner tests, native search and scroll scenarios |
| Quit/recovery notices, assistant and compatibility overlays | `renderer/confirm_quit.rs`, `renderer/assistant.rs`, `renderer/compatibility_inspector.rs` | Bounded layout/hit tests and modal ownership; native snapshots remain scenario-specific |
| Composition and startup/window lifecycle | `ime.rs`, `screen/ime.rs`, `screen/mod.rs`, `application/` | Grapheme/selection and lifecycle tests, native API composition injection; real OS IME, native decorations, physical multi-monitor and drag/drop appearance require separate desktop evidence |

Only exported scenarios receive cross-commit pixel-baseline enforcement. Other
surfaces retain their owner invariants and named native scenarios; do not infer
an exhaustive screenshot baseline for every state from a passing gallery.

`tools/ci/visual_quality.py` drives the real parser/grid/glyph renderer and the
production settings primitive painter. It uses the existing `cargo xtask
visual-diff` oracle: zero changed channels, zero changed pixels, and no masks.
This is controlled CPU raster evidence, not a claim about a native compositor.

```sh
cargo build -p xtask --locked
python tools/ci/visual_quality.py --build --xtask target/debug/xtask --output target/visual-quality
```

On Windows, use `target/debug/xtask.exe`. The Python process owner waits for the
GUI-subsystem test executable, bounds output and deadlines, and retires owned
processes. Do not launch that executable with an asynchronous desktop launcher.
Each discovered visual test runs exactly once in an owned process, with a
four-minute deadline per test and 45 minutes for the entire capture campaign.
Partial logs survive timeouts; ignored, empty or partial runs cannot pass. This
separates a slow platform's total raster workload from a stuck individual test.
`--jobs N` (1 to 8, default 1) runs that many capture tests, and later that many
image comparisons, at once in separate worker processes; the log keeps discovery
order, a failure stops new work and reports the lowest-index failure, and the run
prints `Visual stage seconds` (also stored in `summary.json`, with the summed command
time, CPU time and hypervisor steal of the capture and compare stages where the
platform reports them). The hosted Linux job passes its measured test-thread
count; on a small machine leave it at 1.
Use a new output directory for every run. `--build` resolves Cargo's reported test
artifact; `--test-binary` requires the caller to establish source/build identity.
The report binds the binary digest, commit and local source fingerprint and
rejects source changes during capture.

The matrix covers eight built-in themes and 100/125/150/175/200% scale, including
a narrow layout. It includes 25 settings surfaces (every Customizations category
list and feature page, the tag, severity and band pages, Profiles and its editor,
installed-package pages, the theme gallery and the color and font pickers),
ANSI/truecolor, font styles,
ligatures, combining marks, CJK/RTL logical cells, native emoji fallback,
Powerline/Nerd symbols, box drawing, selection and cursor pixels. Terminal cells
retain application order; these fixtures do not introduce paragraph bidi.
Linux needs Noto CJK, Noto Color Emoji and Noto Core fonts. Font file hashes are
part of the evidence, including native fallbacks. No fonts are downloaded by the
application.

Variable-font weight belongs to one glyph run. The sugarloaf test
`regular_glyphs_keep_their_weight_after_a_bold_glyph_was_rasterized` pins that a
regular glyph first drawn after a bold one keeps its regular weight; the
reviewed settings references were refreshed when that defect was fixed, because
they had captured regular description text in bold.

The mutation campaign changes actual emitted glyphs, cell backgrounds, cursor
sprites or grid uniforms. It verifies detection of a one-pixel baseline, missing
or clipped ink, wrong foreground, cell shift, cursor shift/hiding/low contrast,
padding, line height, underline shift, a one-channel ANSI color change,
background gap, selection shift, box seam and Powerline displacement. Restoring
the input must restore exact pixels. Geometry is also compared independently;
identical images with different measured bounds fail.

Each capture has PNG, bounded metadata and physical geometry. Baseline identity
includes OS release, architecture, renderer/driver, font files/size, scale, viewport,
theme, fixture and configuration. The OS release is the Windows build, the macOS
Darwin release, or the Linux distribution `ID-VERSION_ID` from `os-release`
(for example `ubuntu-24.04`). Linux does not use the kernel build: hosted images
change kernels between image updates and cloud hosts, which cannot change these
CPU raster pixels, and font files are already bound by digest. Without
`os-release`, a `kernel-` value is recorded that matches no distribution
receipt. Incompatible identities are rejected, not
counted as passes or pixel regressions. To compare a **reviewed** capture set,
pass `--baseline PATH --require-baseline`. The runner never updates baselines.
Without one it reports `captured-not-certified`, even when mutations pass.
Alternatively, `--baseline-receipts PATH --require-baseline` reads a bounded
schema-1 inventory (`captures` maps every correct scenario to its existing
metadata). Receipts must originate from clean, reviewed captures. The canonical
Rust validator requires compatible identities, exact physical geometry and an
identical SHA-256 of the encoded PNG. Schema-3 reports do not fabricate pixel
counts or a diff when the expected PNG is unavailable. Retain that PNG privately
or as a CI artifact when pixel-level diagnosis is needed. An encoding-only
change also fails and requires review. Missing receipts retain validated
candidates and verify source stability, then fail; they never approve themselves.
CI additionally supplies `--baseline-images artifacts/visual-store/images`.
That directory is a checkout of the reference-image store, a separate public
repository that keeps the PNGs out of this one so that clones and checkouts stay
small. Images are named by their SHA-256, which deduplicates byte-identical
captures across runner inventories. `tools/ci/visual-baseline-store.json` pins
one store commit, and this command downloads it and verifies that every receipt
of every runner has a stored image with matching bytes:

```sh
python tools/ci/visual_store.py fetch
```

It needs Git and, for the first download or a new pin, network access to the
store. Set `AUTOMEXIA_VISUAL_STORE` to another Git URL or a local clone to use a
fork or a mirror; the pinned commit and the receipt digests still apply, so a
substitute cannot change what is accepted. Nothing else in the build or the test
suite needs the store. The driver validates stored bytes, preserves expected
images and invokes the existing full pixel/geometry comparator (schema 2). This
mode compares decoded pixels, so a lossless encoding change alone is not a visual
regression. Failed runs retain expected, actual and diff images even after
previous workflow artifacts expire. Missing or corrupt stored images fail; none
are silently replaced.
Inspect the expected, actual and diff images before approving any replacement.
Keep local native screenshots and diagnostics private: they can show shell or
machine information. Controlled fixtures contain fictional public data.

The manually dispatched **Native accessibility API assurance**
workflow records controlled artifacts on Windows, Linux and both macOS
architectures, existing macOS AX API tests, and Linux X11 native window/AT-SPI
checks. It requires reviewed receipts in `tests/fixtures/visual-baselines/`
for each runner and the shared reviewed PNG store; absent inventories fail
explicitly. Full candidate and expected images are
retained for three days on failure, while reports, mutations and native evidence
are retained for fourteen days. Review image/geometry differences and environment
changes before replacing receipts; baseline capture is never automatic approval.
Regular CI enforces the Linux receipt baseline on every normal run; the manual
workflow additionally checks Windows and both macOS architectures. Regular CI
also runs the unit contracts and Windows one-pixel color
oracle canary. The Linux native probe accepts `--captures NEW_DIRECTORY` and
`--shell bash|zsh|fish`; it uses an isolated session bus/Xvfb and requires
ImageMagick, xdotool and PyAT-SPI. Captures wait for the matching presented
control and two identical frames. They establish virtual X11 window evidence,
not Wayland, hardware GPU, physical mixed-DPI, Orca or real OS IME coverage.
Those and Narrator/NVDA/VoiceOver remain separate native certification gates.

The Windows controlled raster job runs the `tools/ci` unit tests before any
native check. A test must therefore stay portable: patch a POSIX-only attribute
such as `os.sysconf` with `create=True`, or the test fails on Windows and the
native checks after it never run.

#### Refreshing reviewed references after a deliberate pixel change

Linux fails regular CI as soon as pixels change. Windows and both macOS
architectures are checked only by the manual workflow, so their references lag
until someone refreshes them. CI never approves a replacement; a reviewer does,
using the candidates the failed jobs retain. Adding or removing a settings row is
such a change even when no drawing code moved: it alters the length of the
scrollbar thumb in the `settings-full-settings-*` scenes on every platform.

Start with `python tools/ci/visual_store.py fetch`, so that the helper can reuse
the stored images.

1. Run **Native accessibility API assurance** on the commit that should become
   the reference (Actions, Run workflow, or `gh workflow run accessibility-native.yml --ref BRANCH`).
   A runner whose references are stale or incomplete fails its **Controlled raster**
   job and retains every capture and its metadata as `visual-candidates-RUNNER`
   for three days. Linux in regular CI retains `visual-regression-candidates`.
   The macOS shell prerequisites (Fish, a modern Bash and ImageMagick) install
   only after the controlled raster evidence, with their own 20-minute deadline,
   so a slow install cannot prevent the retained candidates; the job still fails
   when that step cannot finish. `tools/ci/install_macos_qa_tools.py` keeps
   Homebrew on Apple Silicon. Homebrew publishes no bottles for Intel Macs and
   would compile about thirty formulae there, so on Intel the script creates a
   private environment of pinned prebuilt conda-forge packages. The micromamba
   binary that creates it comes from the immutable conda-forge package of that
   release, not from a re-uploadable release asset: the script pins the SHA-256
   of the package and of the `bin/micromamba` member inside it, extracts only
   that one regular file, and writes the executable only after both digests
   match. It exposes only `fish`, `bash` and `magick` to later steps. Nothing is
   installed system-wide, the tools only run the QA checks and are never
   shipped, and a digest mismatch, a missing or unexpected archive member, a
   missing executable or an unexpected tool version fails the step. When
   Homebrew or conda-forge publishes newer builds, update the pins in the script
   together.
2. Download each artifact to be replaced into its own new, empty directory, for
   example `gh run download RUN_ID --name visual-candidates-windows-2022 --dir DIRECTORY`,
   and review it as described above. Explain every intended difference and never
   approve a candidate that preserves a known defect.
3. Name each runner and its directory to the helper. It validates the whole
   set (complete inventory, clean identified source commit, one environment, image
   and configuration digests) before writing anything, so one bad set changes no
   runner. A runner that is not named, for example because its artifact expired or
   its runner was unavailable, keeps its receipts and keeps failing honestly
   until its own candidates are supplied; never copy another platform's images.

   ```sh
   python tools/ci/refresh_visual_baselines.py --dry-run windows-2022=DIRECTORY macos-26=DIRECTORY macos-26-intel=DIRECTORY
   python tools/ci/refresh_visual_baselines.py --recompress --prune windows-2022=DIRECTORY macos-26=DIRECTORY macos-26-intel=DIRECTORY
   ```

   Unchanged scenes keep their reviewed receipts. Each image is stored once under
   its SHA-256, so identical pixels (Apple Silicon and Intel, or a scene that did
   not change) never add a file, and `--prune` removes images no receipt names any
   more. `--recompress` stores new images through the optional `pyoxipng` module
   (`pip install pyoxipng`) when it is installed, rejecting any result whose size,
   bit depth or color type differs; without it the captured PNGs are stored
   unchanged. The helper reads local files only and does not replace the strict
   comparator.
4. Publish the images before the receipts that name them. Commit the changes in
   `artifacts/visual-store` on top of the store's `main` branch, push them, and
   record the published commit:

   ```sh
   git -C artifacts/visual-store fetch --depth=1 origin main
   git -C artifacts/visual-store switch -C refresh origin/main
   git -C artifacts/visual-store add images
   git -C artifacts/visual-store commit --message "Add reviewed references"
   git -C artifacts/visual-store push origin HEAD:main
   python tools/ci/visual_store.py pin
   ```

   `pin` refuses uncommitted or unpublished images and a store that lacks a
   referenced digest. Never rewrite the store's history: older commits of this
   repository pin older store commits. Without push access to the store, push to
   a fork and ask a maintainer to publish the images before the pin changes.
5. Commit the receipts and the new pin, open a pull request, and run the workflow
   again on that branch. Every runner passing the strict comparator against the
   committed references is the evidence that the refresh is correct, including any
   lossless recompression.

## Performance and resources

Measure the real owning path with same-host baselines and noise-aware
thresholds. Record latency distributions, throughput, allocations, CPU, memory,
GPU memory when observable, handles, threads, child processes, queues, caches,
storage growth, cancellation latency, long-session stability, and final cleanup.

Interactive benchmarks cover input-to-publication latency, PTY throughput,
resize coalescing, parser/state updates, snapshot publication, renderer enqueue,
search, large scrollback, image pressure, multiple panes, and shutdown.

## Fuzzing and property testing

Every parser and hostile structured-input boundary has a maintained corpus and
bounded fuzz target. Record engine, seed, corpus digest, duration, executions,
sanitizer, target, platform, and replayed crashes. A smoke run proves only that
campaign.

Property tests use independent invariants or reference behavior. Historical
failures stay in the seed corpus.

## Checker assurance

Run `python tools/ci/test_free_plan_contract.py` for compiler-selection and
free-plan workflow mutations. Its literal mutations reject every stable
workflow's drift, missing/nested/duplicate selector, global-default changes,
legacy override files, invalid UTF-8/TOML and the canonical pin's 16 KiB limit.
Every Linux CI cache must derive its generation from the selected compiler.
Local checker passes are not evidence that GitHub ran the changed workflows or
that a Linux package works natively.

The explicitly invoked `cargo xtask assurance pre-push` profile includes the
`workflow-static-analysis` step for Actionlint and ShellCheck validation;
automatic local push hooks remain disabled. String-based contract mutations do not validate GitHub
expression context availability. On native Linux, the compiler suite also
executes the real cache initializer from each workflow with two fixture pins,
checks exact environment-file bytes and preserves an existing sentinel. On
other hosts that Bash-runner test is explicitly skipped, not reported as native
Linux evidence. Mutations reject missing, duplicate, commented, late, hard-coded
or destructive environment initialization and the invalid job-level expression.

S1 evidence fixtures use an explicit UTC test clock. Their positive baseline
must pass before a mutation is applied, so an expired fixture cannot hide the
missing check. `python tools/ci/test_s1_assurance.py` covers exact freshness and
future-skew boundaries, review ordering, and live-clock rejection of expired
evidence. Fixture clocks do not relax production release freshness or turn
synthetic results into native evidence.

Connection persistence regressions live beside the application stores and the
private `connections/persistence_support.rs` byte writer. Run
`cargo test -p automexia-terminal --locked --lib automexia::connections::`
and `cargo test -p automexia-terminal --locked --test connection_library`.
Repeat the library tests with `--no-default-features` and include the normal
all-feature CI gate. Literal JSON fixtures preserve byte/escaping/validation
contracts; write-sequence properties verify accepted-prefix integrity, exact
byte ceilings and capped capacity. The real JSON regression serializes a
half-budget-plus-one string followed by its closing quote, reproducing the
previous implicit capacity doubling. These checks do not establish allocator
RSS, power-loss durability, or unexecuted native filesystem behavior. SSH keeps
its extension-local writer; run
`cargo test -p automexia-devops-ssh --locked --lib bounded_json_writer`
for its literal JSON, UTF-8, all-or-nothing and capacity regressions, plus the
full SSH persistence suite for native recovery. The large-write SSH case tests
the writer contract, not a single field accepted by its metadata schema.

The repository, feature-assurance and reinforcement checkers share
`tools/ci/markdown_anchors.py`. Run `python tools/ci/test_markdown_anchors.py`
and both feature checker mutation suites when changing that parser. Literal
expected sets and real missing-reference failures are independent of the shared
implementation. Fenced examples do not supply heading anchors; generated
suffixes cannot collide with literal heading names. Heading slug spelling stays
compatible with the repository's ATX subset, not full Markdown-renderer
conformance (custom HTML anchors and link destinations are not normalized).
The real-validator fixture also counts one parse per referenced target and
rejects stale anchors after a subsequent invocation sees changed bytes.
Standalone execution and unittest discovery
remain supported; path scope and evidence policy stay with each checker.

Repository checkers are assurance code. Their mutation tests prove that missing
owners, deleted scenarios, weakened limits, reordered lifecycle steps, stale
paths, relaxed thresholds, fabricated evidence, and accidental private-data
publication fail closed.

A checker must validate semantics, not merely file existence or self-reported
counts.

## Packaging and release

Package verification covers identity, version, license notices, checksums, SBOM,
provenance, signatures, install, launch, upgrade, rollback, uninstall, startup
hooks, user-data retention, and final cleanup.

`cargo test -p xtask --locked portable_packages_` builds and extracts real
archives from fictional runtime inputs, comparing all three executables byte
for byte and checking missing-input preservation, target suffixes, and Unix
executable modes. `python tools/ci/test_package_contents.py` checks Linux and
Windows ARM64 declarations against the frontend's runtime set.
`python tools/ci/test_release_runtime.py` exercises release staging and rejects
missing companions. Both Python suites also run in `cargo ready` and CI test
discovery. Native installer smoke checks cover `amx` and helper presence and
cleanup. CLI smoke runs `automexia` and `amx`; the helper requires its protocol
bootstrap.
On Windows, the `cli_help_presentation` integration target also reads native
product/version resources from all three built executables. This catches a
launcher that forwards commands correctly but cannot pass package identity
verification.

Controlled signing, notarization, store accounts, protected runners, hardware,
native assistive technology, and long-duration campaigns remain explicit
external gates when unavailable locally.

## Manual verification

Use [the public manual feature-testing guide](MANUAL-FEATURE-TESTING.md).
Record exact revision/package, environment, scenarios, first failure, redacted
evidence, cleanup, and reviewer. Do not convert a skipped or unavailable
scenario into a pass.

## Shared CPU raster contracts

Run `cargo test -p sugarloaf --locked --lib grid::cpu::tests` under default,
minimal and all-feature configurations. Independent literal pixels cover
transparent/opaque fast paths, channel order, partial alpha, repeated blending,
mask/color atlas bytes, every clipping edge/corner, empty/offscreen dimensions,
atlas offsets and boundary clipping, and untouched destination suffixes.
Actual-owner tests insert glyphs through the CPU atlas, write grid rows, paint
cursor/content/non-block-cursor order, apply cursor colors, and clear rows.
Repeated warmed updates and painting retain vector/atlas storage and glyph
identity; this is storage evidence, not global allocator instrumentation.

The existing `cargo bench -p sugarloaf --locked --bench ui_text` target includes
`cpu_grid/paint_cached_frame` and `cpu_grid/write_rows_and_paint`. They paint a
prepared 80-by-24 grid with mixed mask/color glyphs, boundary clipping and a
cursor. Atlas insertion and initial allocation are outside timing. Preserve a
same-host baseline, check nonempty raster output and do not overlap builds.
These are CPU pixel-buffer paths, not native window, GPU or accessibility tests.

## Shared text contracts

Run `cargo test -p automexia-terminal --locked --bin automexia renderer::responsive`
for the responsive fitting consumer's independent whitespace, marker-budget,
borrowed-storage, cluster-cut and actual rounded-font-width regressions. Run
the same command with renderer::text_fit for literal Unicode boundaries,
invalid geometry/measurements, source-view and probe limits, non-monotonic
widths, marker identity and exact fresh-owner CPU raster comparisons across
prepared regular/bold/italic faces, fractional sizes and scales. Tests pin the
literal resource ceilings independently of the implementation constants.
Literal probe traces preserve candidate order and retained-source identity during
allocation changes. Storage checks cover inline/spilled offsets, reused candidate
bytes, bounded amortized capacity growth and rebuilding a winner after overshoot.
These prove buffer contracts, not allocator call counts or total process memory.
Measured advance does not certify arbitrary glyph ink clipping or native UI.
`cargo bench -p automexia-renderer-benchmarks --locked --bench text_fit`
directly includes the private renderer helper rather than copying its algorithm
or adding a public runtime API for measurement. Its fixed-width oracle isolates
helper cost; its prepared-font case separately measures fitting, drawing and CPU
rasterization. Neither establishes native interactive latency. Save a same-host
baseline and do not overlap it with builds. The unpublished benchmark-only
package avoids Cargo's automatic application-binary build for benchmarks; it
does not change release profiles or expose private helpers as a product API.
Its development dependencies preserve the application's Windows/wasm WGPU
requirement; use --features wgpu for optional WGPU configurations elsewhere.
Architecture mutation tests reject runtime/build dependencies, product targets,
publication and inverse dependencies. The canonical performance inventory rejects
a missing or reclassified benchmark even if the aggregate target count agrees.
See [ADR 0047](adr/0047-private-renderer-benchmark-boundary.md).
Start a fresh baseline for this package. A preserved application-package
harness can have different transitive compilation fingerprints despite matching
helper source and release profile. Retain cross-package results as diagnostics,
not as a controlled product performance comparison.

Run the application binary tests with the `renderer::suggest` filter for
suggestion layout and label characterization. Literal cuts preserve whitespace
and ASCII-dot marker budgeting; literal highlighted/normal run draws provide
an independent exact CPU-frame oracle across prepared-font sizes and scales.
Generated-marker regressions reproduce removed-source highlight leakage and
reject nonfinite budgets without altering previously queued pixels. Additional
cases cover Prepend/control boundaries, literal source dots, borrowed contiguous
runs, the real-font retained-source ceiling and exact mixed-style fitting.
The literal pixel oracle draws separate known runs rather than calling the
fitter or partitioner under test. Full source values remain unchanged.
The same benchmark target directly
includes the private suggestion drawing owner and measures a matched label
plus description and CPU rasterization. Compare against the same-package
legacy baseline; these measurements do not certify ink clipping or native UI.

`cargo test -p sugarloaf --locked --lib text::` exercises bundled-font
measure/draw transitions against fresh renderer instances, including exact
CPU pixels after adjacent sizes and scale changes. Finalize the frame before
checking its base raster and reject an empty fixture. Cache tests force digest
collisions, exact entry/payload ceilings, one-byte-over rejection, spare vector
capacity, FIFO eviction, immutable hit storage and final release. Repeat under
minimal and all-feature graphs. Font-replacement cases alternate bundled
regular, italic and variable-weight faces across scales, compare complete CPU
rasters and widths with fresh owners, release stale runs and font caches, and
retain atlas allocations without initializing unused backends. The visible
fixture must differ before claiming a reload was tested. These tests do not
establish native window, GPU, display-server or screen-reader correctness;
interactive configuration reload on each claimed platform remains a separate
native scenario.

`cargo bench -p sugarloaf --locked --bench ui_text` measures real cached
measurement and draw-plus-CPU-raster paths with the bundled font. Save a
same-host baseline and compare without overlapping builds; it is not a GUI
latency, RSS or global allocator measurement. The benchmark requires nonempty
raster output before timing. Retained payload accounting excludes fixed bounded
map/queue bookkeeping and transient work.
The same target compares font-replacement-plus-raster with reconstructing a
fresh CPU owner. These are two correct lifecycle strategies, not the same
operation before and after a fix. Both alternate identical prepared fonts;
exclude font discovery and overlapping builds, and report timings accordingly.

Shared text characterization lives in
`automexia-extension-api/tests/text_boundaries.rs`. Run
`cargo test -p automexia-extension-api --locked` for literal presegmented
Unicode, whitespace, zero/one/exact/over-limit, borrowed-storage and long-cluster
contracts. Existing trimmed end/middle results remain byte-compatible.
Use `cargo bench -p automexia-extension-api --locked --bench text_compaction`
for same-host short/long ASCII and Unicode measurements; save a baseline before
editing and compare after. This is helper latency, not native UI latency or an
allocator/RSS measurement. Grapheme limits never replace upstream byte limits.
Register each new benchmark in the canonical feature matrix and retain the
assurance mutation that rejects replacing its performance evidence with an
unrelated reference. An adjusted inventory count alone is not evidence.

Suggestion projection tests in `automexia-ui-model/tests/suggestions_ui.rs`
preserve full bounded accessible values, whitespace, visible match ownership,
geometry and hit targets. They reject oversized byte fields, index lists and
candidate sets, including invalid rows beyond the visible slice. The application
`suggestions_broker` integration test submits original Unicode candidates through
validation/ranking and checks exact keyboard/pointer editor replacements without
execution. These source tests do not activate the preview or establish native
screen-reader evidence.

For Hub text-boundary regressions, run
`cargo test -p automexia-terminal --bin automexia --locked renderer::connection_hub::tests`.
The desktop binary owns these tests, not the application library. Literal
Unicode clusters verify truncation and wrapping independently; separate ASCII
fixtures retain whitespace, the extra ellipsis, zero/one/exact limits and empty
lines. Wrapped review text must concatenate to the original bytes. These checks
do not substitute for measured-width, clipping or native-renderer evidence.

## Documentation verification

Before handoff:

- load every public Markdown file;
- verify UTF-8, balanced code fences, one clear title, and valid relative links;
- scan for machine-local or confidential values;
- scan for advanced, commercial, pricing, market, and unreleased-plan language;
- verify privately archived originals remain available and ignored;
- confirm public indexes name only public baseline features; and
- inspect the complete documentation diff for accidental loss.

The publication boundary is defined by
[Private documentation policy](PRIVATE-DOCUMENTATION-POLICY.md).

## Assurance evidence anchor compatibility

These headings preserve source-owned feature-matrix references after the
public documentation consolidation. They do not expand shipped behavior,
reintroduce private plans, or replace the current status stated above.

### Command Productivity Cp50 Research

This compatibility anchor retains traceability to the current public
source, test, and evidence owner. Detailed future or commercial planning
remains private, and unavailable native evidence remains an explicit gate.

### Connection Hub F2 Model And Golden Contract

This compatibility anchor retains traceability to the current public
source, test, and evidence owner. Detailed future or commercial planning
remains private, and unavailable native evidence remains an explicit gate.

### Connection Hub F3 Application Composition

This compatibility anchor retains traceability to the current public
source, test, and evidence owner. Detailed future or commercial planning
remains private, and unavailable native evidence remains an explicit gate.

### Connection Hub F3 Catalog Contract

This compatibility anchor retains traceability to the current public
source, test, and evidence owner. Detailed future or commercial planning
remains private, and unavailable native evidence remains an explicit gate.

### Connection Hub F3 Private Profile Recipe And Preference Library

This compatibility anchor retains traceability to the current public
source, test, and evidence owner. Detailed future or commercial planning
remains private, and unavailable native evidence remains an explicit gate.

### Connection Hub M1 Read Only Product Activation

This compatibility anchor retains traceability to the current public
source, test, and evidence owner. Detailed future or commercial planning
remains private, and unavailable native evidence remains an explicit gate.

### Cp20 Cp22 Quick Action Assurance

This compatibility anchor retains traceability to the current public
source, test, and evidence owner. Detailed future or commercial planning
remains private, and unavailable native evidence remains an explicit gate.

### Cp30 Pure Projection Compiler

This compatibility anchor retains traceability to the current public
source, test, and evidence owner. Detailed future or commercial planning
remains private, and unavailable native evidence remains an explicit gate.

### Cp31 Persistent Alias Publication And Activation

This compatibility anchor retains traceability to the current public
source, test, and evidence owner. Detailed future or commercial planning
remains private, and unavailable native evidence remains an explicit gate.

### Cp32 Reviewed Devops Action Packs

This compatibility anchor retains traceability to the current public
source, test, and evidence owner. Detailed future or commercial planning
remains private, and unavailable native evidence remains an explicit gate.

### Cp33 Native Imports And Trusted Workspace Task Bridges

This compatibility anchor retains traceability to the current public
source, test, and evidence owner. Detailed future or commercial planning
remains private, and unavailable native evidence remains an explicit gate.

### D7cp6 Accepted Source And Release Gate

This compatibility anchor retains traceability to the current public
source, test, and evidence owner. Detailed future or commercial planning
remains private, and unavailable native evidence remains an explicit gate.

### M13 Provider Aware Quick Actions

This compatibility anchor retains traceability to the current public
source, test, and evidence owner. Detailed future or commercial planning
remains private, and unavailable native evidence remains an explicit gate.

### M3 Direct Openssh Review Contract

This compatibility anchor retains traceability to the current public
source, test, and evidence owner. Detailed future or commercial planning
remains private, and unavailable native evidence remains an explicit gate.

### M4 Ssh Routes And Trust Contract

This compatibility anchor retains traceability to the current public
source, test, and evidence owner. Detailed future or commercial planning
remains private, and unavailable native evidence remains an explicit gate.

### M5 Typed Openssh Tunnels And Native Release Evidence

This compatibility anchor retains traceability to the current public
source, test, and evidence owner. Detailed future or commercial planning
remains private, and unavailable native evidence remains an explicit gate.

### M6 Typed Automation And Multi Environment Workspaces

This compatibility anchor retains traceability to the current public
source, test, and evidence owner. Detailed future or commercial planning
remains private, and unavailable native evidence remains an explicit gate.

### M7 Provider Neutral Authentication And Capsule Isolation

This compatibility anchor retains traceability to the current public
source, test, and evidence owner. Detailed future or commercial planning
remains private, and unavailable native evidence remains an explicit gate.

### M8 Aws Adapter Source Contracts

This compatibility anchor retains traceability to the current public
source, test, and evidence owner. Detailed future or commercial planning
remains private, and unavailable native evidence remains an explicit gate.

### M9 Azure Adapter Source Contracts

This compatibility anchor retains traceability to the current public
source, test, and evidence owner. Detailed future or commercial planning
remains private, and unavailable native evidence remains an explicit gate.

### Nightly And Release Depth

This compatibility anchor retains traceability to the current public
source, test, and evidence owner. Detailed future or commercial planning
remains private, and unavailable native evidence remains an explicit gate.

## Command-productivity CP1

CP1 assurance covers the native completion adapter lifecycle: bounded generated
artifacts, native-definition ownership, shell-specific parsing, provider-free
typing/startup paths, explicit refresh/remove, disabled fallback, hostile
metadata, exact executable arguments, filtered subprocess context, deadline and
output limits, repeated lifecycle cleanup, and native platform evidence.

Focused checks:

```text
python tools/ci/check_command_productivity_cp1.py
python tools/ci/test_command_productivity_cp1.py
python tools/ci/test_measure_completion_adapter.py
```

A passing source check does not replace supported-shell native runs or prove an
unpublished package. Record the exact revision, shell, platform, artifact, first
failure, performance sample, cleanup result, and remaining external gates.

## Verification plan

Command boundary style has focused parser/geometry/pixel coverage and an
allocation-free benchmark. The [command-marker assurance contract](COMMAND-RESULT-ASSURANCE.md#command-markers-versus-pane-dividers)
lists exact commands, native scenarios and limitations. Do not reuse older
full-width-rule captures as evidence for the current short inset marker.

Command-productivity evidence is phase-owned but cumulative. CP2.2 includes the
`quick_action_search_1024` boundary and verifies search, copy, editor handoff,
and insert-without-Enter without launch. CP3.0 checks deterministic shell
projection; CP3.1 checks transactional opt-in alias persistence; CP3.2 checks
reviewed static packs; and CP3.3 checks capability-separated native imports and
trusted workspace task bridges.

### Command-productivity CP5.0 research

Run `python tools/ci/test_command_productivity_cp50.py` with the CP5.0 checker.
The result proves the reviewed source decision only; native shell, transport,
privacy, performance, resource, accessibility, package, disable, uninstall,
and rollback evidence remain separate gates.

The complete alias scenario inventory is maintained in
[DEVOPS-ALIASES.md#verification-plan](DEVOPS-ALIASES.md#verification-plan).

### Session-launch D0

D0 is governed by ADR 0012. Tests preserve system OpenSSH ownership, exact
argument boundaries, no implicit Enter, route/session isolation, cancellation,
descendant cleanup, and ordinary manual SSH fallback.

## Audit log open

`FileAuditLog::open` used to verify every record of the active file, up to 32 MiB, each
time a board started. It now reads a `<log>.checkpoint` hint saved by the previous clean
stop and verifies only what the hint cannot vouch for: the 256 KiB before the
checkpointed length and everything after it. The hint is accepted only when the file is
not shorter, an equal length comes with an equal modification time, and the record the
hint names ends exactly at the checkpointed length. Chain state always comes from the
file's own records. Anything else, including a hostile or damaged hint, falls back to the
full verification and its exact line number.

The unit tests in `audit.rs` build logs larger than two tail windows and cover a clean
close, records appended after the checkpoint (with a stale checkpoint, as after a crash),
damage near the end with the old length and time, an early edit that changes the time,
every kind of unusable hint, truncation at and inside a record, a torn final record,
twelve sessions of mixed sizes against `verify_log`, and rotation. A counter proves which
path each open took. Removing the anchor check or the time check each fails a test.
`the_documented_gap_is_closed_by_the_full_verification_command` pins the one change an
open does not read, an early edit that keeps both length and time, and shows that
`verify_log` still reports it.

`cargo bench -p automexia-agent-workspace --bench agent_tools --locked -- audit_open --noplot`
times an open of a 10,000 and an 80,000 record log with and without the checkpoint, next
to the `agent audit verify` path. The record hash also no longer clones each record or
formats each digest byte with `format!`, which made every full verification (the
`verify`, `doctor` and verified-export paths too) about 1.8 times faster on one runner.
Treat the numbers as ratio evidence on one machine.

## Agent hook latency

Every gated agent tool call waits for the board, so the board's pause between looks
at the spool is a floor under the call. `extensions/agent-workspace/src/cadence.rs`
chooses that pause: 5 ms for two seconds after any request or command, 50 ms
otherwise. A hook looks for its answer after 1 ms and then at a quarter of the time it
has already waited, up to 40 ms, so a fast answer is noticed at once and a long
approval costs the same few lookups per second as before. Unit tests prove the pace
with injected instants, never by sleeping, that a late answer is never missed, and that
an answer landing between a failed read and the next check is never reported as
unreadable; the last one failed on the previous read logic with the shorter pause.

`cargo bench -p automexia-agent-workspace --bench hook_path --locked -- hook_round_trip --noplot`
runs a real host on a thread against the hook entry point. `burst_*` series measure the
second and later calls of a busy agent. `first_call_*` series measure a call after a
quiet period with a jittered pause, because a fixed pause locks the call to one phase of
the host loop and reports a best or worst case instead of the average. The
`*_fixed_100ms_baseline` series reproduce the previous fixed 100 ms board pace, so one
run compares both on the same machine. On a four-core Linux container a burst call took
about 101 ms with the fixed pace and about 5.8 ms with the adaptive one, and a call
after a quiet period averaged about 66 ms against about 30 ms. These are ratio evidence
on one runner, not product latency claims.

The console launcher `amx` serves `agent hook --agent <id>` itself through
`automexia_agent_workspace::integration::serve_hook`, which calls
`automexia_agent_workspace::hook::serve`, the entry point the desktop executable also
uses. `apps/automexia-terminal/tests/amx_agent_hook.rs` copies the launcher into a folder
without the desktop executable, so success proves the hook was served in the launcher's
process, and checks that every other command shape is still forwarded unchanged.

The `automexia agent` command line is served by the extension, not by the application's
own parser. `apps/automexia-terminal/tests/agent_command.rs` runs the real desktop
executable and checks that root help lists the command, that its own help names the whole
command and every action, that usage mistakes exit with clap's code 2 and a failure prints
one `Error:` line and exits with 1, and that state and rules live under the configuration
home. `integration` unit tests in the extension run against a made-up host
(`HostFacts`), so they never read the machine they run on. The application's binding is
tested in `automexia::builtins::agent_workspace::tests`, which also proves the pane
variables and `WSLENV` entries match what hooks already installed expect.

```text
cargo test -p automexia-agent-workspace --locked
cargo test -p automexia-terminal --lib --locked builtins::
cargo test -p automexia-terminal --locked --test agent_command --test amx_agent_hook
```

### Real agent sessions

Everything above answers hook payloads that were written down from the vendors'
documentation. The manual `Real agent sessions` workflow
(`.github/workflows/real-agent-sessions.yml`) starts the real Claude Code and Codex
on `ubuntu-24.04`, `windows-2022` and `macos-26`, with the hooks `automexia agent
hooks install` writes, in a fresh temporary configuration folder
(`CLAUDE_CONFIG_DIR`, `CODEX_HOME`). It spends API credit, so it never runs on a
push or a schedule, and only the repository owner can start it:

```text
gh workflow run real-agent-sessions.yml --ref BRANCH
```

It needs the repository secrets `ANTHROPIC_API_KEY` (Claude Code) and
`OPENAI_API_KEY` (Codex). An agent without its secret is reported as not run; with
neither secret the run fails. Each key reaches only the step that runs its agent
and, inside the test, only that agent's process. Inputs choose the npm versions
(default `latest`) and the models (default `haiku` for Claude Code, Codex's own
default); the run records the versions it got.

The driver is `extensions/agent-workspace/tests/real_sessions.rs`; its `#[ignore]`d
tests are the only ones that need a key, and a missing key, agent or hook program
fails them instead of skipping. The hook is the `real_session_hook` example, which
serves the same `agent hook --agent <id>` shape as `amx` through the same
function and also writes a trace of what the agent sent and was answered. Each agent
runs four sessions of one `mkdir <marker>` call: a rule allows it, a rule denies it,
and no rule covers it twice, where the test approves the card once and denies it
once. Three witnesses are read back: whether the marker folder exists, the trace,
and the hash-chained audit log, which must verify.

Checks are `must`, which fail the run, or `observed`, which are only reported.
Whether the hook was called before the tool, Automexia recorded the request, the
audit chain verifies, and a rule-denied or refused command did not run are `must`
for both agents. Claude Code documents that a `PermissionRequest` hook answers a
prompt in `claude -p`, so its card path is `must`; Codex documents no approval in
`codex exec`, so its card path is `observed` until a run shows what happens. The
reports (Markdown in the job summary, JSON and the agent's output tail in the
`real-agent-sessions-<OS>` artifact for seven days) never contain a key.

A pass shows that the agents accept the installed hook configuration, call the hook
with the payloads the adapters read, and obey the answers. It does not cover an
interactive session (workspace trust, `/hooks` review), a subscription login, WSL,
the `amx.exe` launcher on Windows (`amx_agent_hook` covers its wiring), the board's
terminal screen, or any agent version other than the one installed.

## Wrapped command information

Run the actual library and binary targets; require a nonzero test count:

```text
cargo test -p automexia-terminal --lib --all-features --locked automexia::ui::command_info::tests
cargo test -p automexia-terminal --bin automexia --all-features --locked renderer::command_info::tests
cargo test -p automexia-terminal --bin automexia --all-features --locked context::paste::tests
cargo bench -p automexia-terminal --bench automexia_services --profile dev -- command_information
python tools/ci/check_feature_test_reinforcement.py
python tools/ci/test_feature_test_reinforcement.py
```

The parser-driven regression checks complete context and timestamps at 80, 24
and 12 columns, then restores the original width. Its independent row-origin
expectations, native cell/cursor/history invariants, real grid glyph emission,
metadata draw data and exact restored CPU pixels cover different failure modes.
The standalone CPU text fixture must render both layer partitions; queued glyphs
alone do not prove that a captured frame contains text.

Set `AUTOMEXIA_COMMAND_INFO_PREVIEW` to a temporary PNG output path before the
binary test to capture a fictional narrow-pane frame. Require a newly generated,
nonempty image and inspect it. Do not capture contributor shell metadata in
repository artifacts. Separate tests cover fractional-scale ink bounds,
three-row panes with no native history, queued wheel events, blank-padding
limits, source-row uniqueness, image texture cropping, and accepted/rejected
paste isolation. Re-run the existing live WSL resize and table-seam tests.

The benchmark checks every label's byte coverage and geometry during measured
packing, plus the allocation-free identity projection. Development-profile
layout timing is not a measurement of native PTY, GPU or compositor latency.

Native desktop checks remain separate: narrow/wide and minimize/restore with
multiple panes/tabs, mouse selection and copying, search, command jumps, wheel
and scrollbar drag, typing/paste return, IME, screen-reader navigation, inline
images, themes and reduced motion. Run the supported Windows, Linux and macOS
shell/backend combinations on actual desktops before claiming their native
visual or accessibility coverage. Finish with the full contributor readiness
and privacy gates; focused tests are not full-product certification.

## Inline header tables

Run `cargo test --locked -p automexia-ui-model --test tables`,
`cargo test --locked -p automexia-terminal --lib automexia::inline_tables`,
`cargo test --locked -p automexia-terminal --bin automexia renderer::inline_table_tests`,
and `cargo test --locked -p sugarloaf --lib text::`.
The fixtures preserve actual VT source and scalar widths through narrow reflow,
scrolling across a soft-wrapped row, mixed Unicode and source selection. Raster
oracles independently check shared borders, actual glyph ink, ANSI colors and
partial selection at fractional scales. Generic fixtures cover typed mixed-case
and lowercase headers, empty columns, rulers, Markdown and ASCII/Unicode frames,
including adjacent pipeline text. Contextual font runs retain ligatures and
wide-cell selection, with native macOS color/joining tests gated to that OS.
Compact disk-usage fixtures require all six fields across 32 combinations of
one- and two-space gutters, missing values, multiword labels/paths and narrow
wrapping. Compound-name controls reject numeric over-splitting. Short aligned
fields stay intact; minimum-width fallback and the 16/17-cell reservation boundary
remain checked independently. The real VT capture and renderer tests check
fragmented input, resize round trips, every
displayed character's source position, numeric right alignment, cyan ANSI text
and literal selection rectangles. Pipeline regressions reject data-row header
retries after layout failure and retain genuine command-prelude handling.
Set `AUTOMEXIA_COMPACT_TABLE_PREVIEW_DIR` to a
private directory to inspect controlled CPU rasters at wide and narrow widths;
these are not native compositor evidence.
Mouse-reporting programs keep native
coordinates. Run the unchanged focused-table and command-information suites to
cover coexistence, then the owning targets and required readiness profile.

The inline pipeline suite captures completed records during fragmented output
without resizing or scrolling. It covers old-history admission pressure, live
tables whose headers exceed the copied window, wrapped headers, framed tables,
and evicted-header/budget fallbacks, without displacing visible rows in tall panes.
`inline_pipeline_native` exercises the real PTY worker; its opt-in WSL cases cover
interactive Bash and PowerShell launching WSL, with repository shell integration
and isolated fictional long cells at initial sizes from 31 by 8 to 320 by 64.
Select an installed
distro through `tools/ci/check_inline_pipeline.py --wsl-distro`; these are transport
and prompt checks, separate from native desktop rendering evidence.
On Windows this checker stages the exact compiled fixture with the pinned
Microsoft runtime. `--inbox-conpty` explicitly exercises the older system
transport without relaxing assertions. See
[ADR 0082](adr/0082-pinned-windows-console-runtime.md) for the reproduced
short-pane limitation, deployment contract and remaining native evidence gaps.

`cargo bench --locked -p automexia-terminal --bench automexia_services -- core_table_view`
also exercises bounded inline wrapping with literal source checks. These model
benchmarks include `compact_numeric_checked_6` and
`compact_numeric_checked_256`: detection and wrapping at three widths, exact
column/source invariants and per-fragment bounds remain asserted while timing.
Use `--profile dev` for a local development-profile measurement when appropriate,
and retain the profile/toolchain/OS with results; these timings do not measure
native input-to-present latency. Model and controlled-raster results are separate
from native window/compositor,
physical input, clipboard and screen-reader evidence. Native Windows, Linux and
macOS checks must use fictional data and verify pane isolation, resize/scroll,
prompt editing, selection/copy, ANSI styles, program modes and theme/scale changes.

## Table mode

Run `cargo test -p automexia-ui-model --test tables --test table_export --test table_explore --locked`,
`cargo test -p automexia-terminal --lib --locked table_output`, and
`cargo test -p automexia-terminal --bin automexia --locked table_view`.
Row actions add `cargo test -p automexia-command-productivity --test quick_action_table_rows --locked`
(schema, matching, header-filtered search and shell quoting),
`cargo test -p automexia-terminal --lib --locked a_table_search` (the runtime
entry point) and `cargo test -p automexia-terminal --bin automexia --locked action_surface`
(the row hand-over). Measure the model with
`cargo bench -p automexia-command-productivity --bench quick_actions -- quick_action_table_row`.
The parser test uses actual HT/tab stops and extreme VT resizing; the visual
tests traverse parser, capture, model, draw stream and real CPU font rendering.
They assert literal row edges, byte-exact source retention, exact restored pixels
and detection of a one-pixel separator shift. Set `AUTOMEXIA_TABLE_MODE_PREVIEW`
to a private output directory to write one image per state (open, moved, sorted,
marked, filtering, actions, help and the terminal underneath), from fictional
data, and inspect them. This isolated CPU surface does not certify native
compositor ordering.

Run `cargo bench -p automexia-terminal --bench automexia_services -- core_table_view`
for correctness-checked 256-row capture, export, explorer open, sort and filter,
and resize/scroll timing, and the same at the 4,096-row limit
(`viewer_detect_4096_checked`, `viewer_capture_4096_checked`,
`explore_open_4096_checked`, `explore_sort_*_4096_checked`,
`explore_filter_4096_checked`). Run the same target with `core_table_mode` for
the cost of entering table mode: finding the table on screen, opening it and
laying it out, at 256 and 4,096 rows. Measurements cover the bounded model, not
PTY, clipboard, native input or compositor latency.
Also run the full application, VT, shortcut/checker mutation and contributor
readiness suites. Native validation must exercise the shortcut on each platform,
entering from a selection, under the pointer and from history, stepping between
tables, programs on the alternate screen keeping the shortcut, live output
underneath, route closure, ordinary and modified key-up, paste/IME containment,
physical wheel/trackpad interaction, small and large windows, multiple
themes/scales and assistive-technology focus delivery.

## Configuration startup and creation

Run `cargo test --locked -p rio-backend --lib config::` and
`cargo test --locked -p automexia-terminal --bin automexia context::launch::`.
The environment cases preserve Unicode, empty values and embedded equals signs,
reject the whole malformed batch, and validate every platform override. Creation
cases use owned temporary roots and independent expected bytes; race two creators,
preserve sentinels, reject missing parents and linked/directory destinations, and
verify staging cleanup. Run actual `--write-config` exit-code checks against the
fresh binary with isolated absolute and relative targets. Never use a real profile.

The `cursor_color_tests` and `snapshot_tracks_vi_mode_per_terminal` cases (run
`cargo test -p automexia-terminal --bin automexia -- cursor_color_tests snapshot_tracks_vi_mode`)
cover the cursor colour choice (`vi-cursor` in Vi mode, OSC 12 over `cursor`
outside it) and that Vi mode is recorded per terminal; the drawn pixels need a
native GPU run, which these do not claim.

The `test_scroll_*` cases load real TOML through the configuration loader: valid
and whole-number values are kept; zero, negative, extreme (`1e300`, `1e-320`) and
infinite values clamp to `0.01..=10000`; `nan` falls back to the default; and a
`[scroll]` table with only one key keeps the other key's default. They fail on a
loader that accepts the raw number.

The Windows run could not create its symlink fixture without additional privilege;
that branch is external evidence despite the enclosing test's success. Run it on
native Linux along with private-mode assertions, and test macOS startup failures
on macOS. CLI persistence tests do not establish input responsiveness. Also run
`cargo test --locked -p automexia-terminal --bin automexia welcome_creation` and
`cargo test --locked -p automexia-terminal --bin automexia router::tests::welcome_`.
Worker regressions cover one-slot admission, origin replacement, cancellation
before/after publication, unrelated closure, operation exhaustion, handler failure,
closed wake targets and bounded shutdown. Input tests retain Enter ownership across
fast completion. Run the Welcome pending-text test, inspect native busy/error
states at tiny and normal sizes, and verify physical key/focus and assistive-
technology behavior separately. Startup trust mutations must reject absent or
reordered validation, direct Welcome I/O and wake-before-publication drift.

## Extension worker retirement

Run `cargo test --locked -p automexia-extension-runtime --lib` and
`cargo test --locked -p automexia-terminal --bin automexia openssh_review_worker_tests`.
Channel-gated regressions distinguish handler return, native thread-local cleanup,
registration return and actual join acknowledgement. Cover queue saturation,
reentry, callback unwind, blocked drop, owner capacity, restart, panic-payload
cleanup and rejected stale work. The architecture mutation test must reject
missing retirement contracts and acknowledgement before join. Record executed
counts on each native platform; Windows/Linux evidence does not certify other
hosts, desktop latency or arbitrary blocking/destructive Rust handlers.

## Native Settings and presentation controls

Run the model owner with `cargo test --locked -p automexia-ui-model --test settings`.
The application library filters `automexia::preferences`,
`automexia::settings_extensions`, `automexia::runtime::tests::context_settings` and
`presentation_table_toggle` cover migration, installed descriptors, cancelled
work and source-preserving table disablement. Run the backend configuration
owner and the full application library after integration.

Binary filters `settings_catalog::`, `settings_view::`, `presentation_`,
`screen::settings::tests` and `settings_command_` cover current-catalogue revalidation,
Reset, uninstall versus feature disable, real parser-to-label composition,
all-local-tab invalidation, menu/window input parity and the additive palette
entry. Verify nonzero executed counts. View fixtures render actual bundled-font
text with both base and modal layers, test clipping and selected search text,
and cover insufficient-space recovery without shrinking the chosen font.

The runtime fixture uses isolated native subprocesses and a temporary marker
store to exercise inventory publication and actual uninstall/reinstall. It
rejects work captured before feature disable or membership removal, including
lease exhaustion; callback publication is checked independently of timing.

The binary `devops_` filter additionally covers uninstalled membership with a
saved On preference, independent Git/context switches, unavailable source choices,
removed editor focus, repeated reinstall, and active/parked prompt-history
invalidation when uninstall/reinstall occurs between frames. The UI-model
`devops_` filter checks every preset and custom text/icon source without changing
saved recipes. Actual VT prompt geometry verifies that unavailable literal tags
cannot bypass discovery removal. Ordinary output coloring remains core-owned.
Run `cargo test --locked -p automexia-terminal --lib --bin automexia` and
`cargo test --locked -p automexia-ui-model` for the owning targets.

These tests do not establish native screen-reader delivery, compositor pixels,
or real platform IME behavior. Exercise menu and keyboard paste, composition,
focus, save failure/restart, font changes and multiwindow removal on every native
platform claimed. Preserve earlier failures and identify oracle corrections;
do not count compile failures or empty filters as test results.

Font and adaptive-appearance controls add the binary filter `appearance_`:
fractional font values and labels, current/configured reset, unsupported font
configuration, fixed-palette unavailability, preloaded adaptive colors and
inactive local tabs. The shared model distinguishes continuous increments from
strict discrete-number validation. Controlled appearance-sheet rasters use the
actual catalogue; they do not prove native terminal palette presentation. The
restart fixture persists fractional font values and restores a configured
forced theme after Reset.

The binary filter `gallery_` covers applied-theme identity independently of
temporary keyboard preview: stable library order without a duplicate saved row,
configuration inheritance, exact saved name/palette matching, missing/changed/
invalid local sources, imports, refresh, cancellation and stale pointer presses.
Controlled paint and accessibility checks cover the persistent full-card highlight
and **Current theme** label across every built-in palette, narrow/wide layouts,
larger fonts and 1×/1.25×/2× scaling. Text and indicator contrast are checked
separately from preview focus. Set `AUTOMEXIA_SETTINGS_PREVIEW_DIR` to a private
evidence directory to export the gallery fixture rasters. Actual glyph bounds
also reject sample/caption overlap in compact previews. These are controlled
CPU images, not native compositor or screen-reader certification.

## Workspace recovery

`cargo test -p automexia-terminal --lib session_recovery` checks hostile/oversized
snapshots, private ownership, interrupted primary recovery, future schemas,
coalescing, missing local directories, smart prompting and candidate consumption.
The VT archive target checks 10,000-line retention, workspace cell budgets, Unicode,
styles, inert controls and resize reflow. Its content-stamp oracle replays seeded
mixes of escape sequences, alternate-screen switches, resizes and clears, and fails
if the archived display ever changes while the stamp stays equal; a missing
generation bump in the terminal turns it red. App tests prove an idle terminal
compares equal across freshly built checkpoints, any output, resize or clear
breaks equality, a failed capture re-arms the next cycle, and an unchanged save never
reloads or rewrites the previous file unless that file was replaced.
The capture copies every row into one cell buffer while the terminal lock is held, so the
lock is held for a block copy per line and a fixed number of allocations rather than one
allocation per line. The recovery worker sizes that buffer under a brief lock
(`Crosswords::capture_plan`), allocates it and touches its pages with the lock released
(`CaptureBuffers::prefaulted`), and takes the lock again only for `capture_display_into`, so
the operating system's page-fault work on a fresh buffer is not done under the lock; a pane
that grew in between grows the buffers like any vector and the archive is identical whichever
buffers were used (`rio-vt/tests/display_capture_allocations.rs`, and the `HistorySource`
tests in `session_recovery/tests.rs`, which also check that the wait for the lock stays
bounded); `rio-vt/tests/display_capture_allocations.rs` counts the allocations of
a full 10,000-line capture, fails if they grow with the line count, and checks that each
line keeps its own text and prompt mark when rows are cut to the column limit.
`cargo bench -p rio-vt --bench vt_input display_capture --locked -- --noplot` reports the
lock-held capture, the per-line-clone method it replaced (`capture_per_row_clones_baseline_10k_rows`,
measured in the same run), the off-lock archive conversion and the idle stamp read for a full
10,000-line pane, and `cargo bench -p automexia-terminal --bench automexia_services
session_recovery_checkpoint --locked -- --noplot` reports a four-pane idle-cycle check and
the encode step. Criterion reuses freed buffers, so the capture timing is warm; the first
capture after a quiet period pays extra page faults. `cargo bench -p rio-vt --bench capture_cold
--locked` measures that cold case: each sample is a fresh child process that builds a
10,000-line pane, evicts the caches, and times eight consecutive captures, reporting the first,
the second and the steady value for the single-buffer capture and the per-line-clone method it
replaced, and the single buffer with its pages mapped beforehand (`prefaulted_buffer`, the
recovery worker's way; its preparation is outside the timed step), interleaved. Hosted runs show
the first single-buffer capture at about 3 to 4 ms on Linux and 1.4 to 1.7 ms on macOS against
0.6 to 0.8 ms steady, and 2.5 to 3.3 ms on every capture on Windows, so the first capture after
a quiet period is the one that holds the terminal lock longest. With the pages mapped
beforehand the first capture took 1.2 ms on Linux, 1.4 ms on Windows and 0.8 ms on macOS (two
hosted runs agreed within 0.1 ms). `cargo test -p
rio-vt --test capture_cold_model` checks that both strategies capture a full pane and that
a cut-off or malformed child report stops the benchmark, and `cargo test -p rio-vt --bench
capture_cold` runs one sample as a smoke check in the `quality` job. Treat both as
ratio and regression evidence on one runner, not as a user-facing latency claim. Protection tests reject tampered history;
Unix unit tests use the real cipher with an in-memory key store. Binary `recovery` tests
exercise actual layout conversion, nested ratios, pane-local tabs, opt-outs and
fresh route identities. `tools/ci/check_session_recovery.py` and its mutation
tests protect schema/launch/storage boundaries without replacing runtime tests.

`cargo test -p inout --all-features --locked` exercises the reviewed local buffer
adapter. Run `cargo +nightly miri test -p inout --all-features --locked` under
both default Stacked Borrows and `MIRIFLAGS=-Zmiri-tree-borrows` after modifying it.
The recovery checker pins its reviewed source and rejects missing overrides or
unreviewed files. Miri is dynamic evidence for these cases, not a proof of all
targets. Archive tests also reject stale last-command handles after restoration.

The Windows native renderer gate includes `resize-stress-windows.ps1
-SessionRecoveryOnly` on CPU and WGPU. It checkpoints real shells, force-closes
the app, verifies zero child processes before consent, dismisses without altering
the checkpoint, restores six independent shells, compares topology and fresh
checkpoint publication, and verifies a typed command/output sentinel survives
without rerunning. It checks consumed-copy cleanup, normal close, Escape/Start
clean, quiet reopening and manual restoration into additional windows.
Native Linux/macOS credential stores and desktops, WSL guest filesystem recovery and assistive-technology
results remain external until separately exercised.

## Named profile assurance

Run `cargo test -p rio-backend --test named_profiles` for schema and resolution
checks and `cargo test -p automexia-terminal --all-features profile` for storage,
editor and ordinary-session descriptor checks. The Windows native resize driver
accepts `-NamedProfilesOnly` (and `-UseCpuRenderer`) with a visual-test-hooks build.
It owns a disposable configuration, edits with keyboard and pointer, checks exact
saved TOML and verifies that saving does not launch before an explicit Open.
The native UI scenario dispatcher includes the profile scenario. Native Linux/macOS and
screen-reader delivery remain separate platform evidence.


## Terminal appearance assurance

Run `cargo test -p automexia-terminal --lib --bin automexia interface_` for the typed
catalog, fractional/config-only values, disjoint categories, independent reset,
keyboard footer toggling, dependency visibility, restored/zoomed pane geometry,
tab layout and themed settings paint. The application library target covers
version-12/13 migration, rollback preservation, current corruption and strict
predecessor rejection; `cargo test -p rio-backend --lib interface` covers the
configuration and shared footer geometry contract. Owning targets also retain
keyboard reveal and footer hit/accessibility tests across DPI and small panes.

Set `AUTOMEXIA_SETTINGS_PREVIEW_DIR` to a disposable directory to retain the
fictional CPU-raster header and footer settings images from
`interface_pages_paint_inside_card_across_themes_and_scaling`. Run
`cargo test -p automexia-terminal --bin automexia interface_refresh_paint_benchmark
-- --ignored --nocapture` for JSON timings with 20 warm-up and 200 measured
iterations; correctness assertions run each iteration. Compare only identical
hardware, OS, toolchain, profile and configuration. This measures catalog,
visibility, layout and draw emission, not GPU presentation or native compositor
blur/transparency. Native platform verification remains separate evidence.

`color_editor_paint_benchmark` reports the color editor's draw emission the same
way, with sixteen saved colors on screen, without a sample and with the table and
timestamp samples. `color_preview_resolve_benchmark` reports what one frame of a
live color drag computes before drawing. Both are ignored by default; pass
`--ignored --show-output` to run them.

The interface tests also exercise the settings publication decision, edit-to-renderer
updates, header height at 100-300% scale, paint/hit/reservation agreement, grouped
Header/Tabs controls and full keyboard row visibility. The appearance benchmark
includes repeated header/footer geometry changes and renderer publication.

On Windows, build the application with `--features visual-test-hooks,wgpu` (the
visual hooks include native hooks and freeze fixture clocks and animations) and run
`tests/integration/resize-stress-windows.ps1 -TerminalAppearanceOnly` against that
binary (use `-Binary` for another build directory). It uses a disposable configuration,
real numeric/color editor input, terminal row counts and captured pixels to check
updates while settings remain open. `-UseCpuRenderer` exercises the CPU path;
without it the harness checks WGPU. An unlocked idle desktop is required. These
results do not certify another platform's native compositor.

The native renderer filters `renderer::prompt_visual_anchor_tests::native_` and
`renderer::session_footer::tests::native_` exercise idle prompt-refresh admission,
visible inactive panes, pending/unavailable and remote metadata, local clock
minute boundaries, and hidden clock/footer wake suppression. The application
benchmark's idle scenario supplies native frame, CPU and RSS evidence for the
same behavior; the clock remains independent from optional context discovery.

## First alpha release regressions

The in-repository `0.0.1_alpha` workflow keeps native platform and publication
checks independent. Run its local contract tests with:

```sh
python3 -m unittest discover -s tools/ci -p 'test_release_*.py'
python3 -m unittest discover -s tools/ci -p 'test_platform_coverage.py'
cargo test -p xtask --locked
```

`test_release_identity.py` covers Cargo/public/native version mappings, a
history table that pins the tag, native number and prerelease flag of every
published alpha through the same command line the workflows call, rejection of
malformed prerelease names for each field, the alpha grammar and SemVer
ordering, `Cargo.toml` version discovery with its size, symlink and type
bounds, "newer than every published tag" checks, real
plist serialization, desktop metadata adaptation, deterministic ZIP/tar data,
all-runtime comparison, cached-comparison rejection and native-host enforcement.
`test_release_runtime.py` executes the package-step bodies in isolated fixtures;
with nFPM, dpkg-deb and RPM available it also checks both native package formats,
alpha metadata, deterministic bytes and the complete shell-resource tree.
Windows-only fixture skips are reported explicitly on Linux.

`test_version_bump.py` copies the repository's real manifests, lockfiles and
packaging records and proves that `tools/ci/version_bump.py` keeps them in step
with the workspace version: a change to only `Cargo.toml` fails `check` and names
each stale file; a single drifted pin, lock entry, changelog line or release
record is detected; a user-facing release page that names the workspace version
fails while other versions and look-alikes pass; `set` moves exactly the version-bearing files, writes the
changelog entry and release record, and leaves a new alpha usable by the release
identity tools without any edit under `tools/ci/`. It also refuses malformed,
equal, older and not-newer-than-a-tag versions, bad dates and notes, an
unsupported dependency layout and a failed write, each without changing a file.

`test_changelog_assemble.py` proves that `tools/ci/changelog_assemble.py` turns a
small changelog and fragments into the exact expected file and notes, in the fixed
category order and independent of the order the fragments arrive in, and that a
fragment covering several categories is split instead of leaking a bare heading.
It refuses, naming every offending fragment rather than the first, an unknown
category, a missing or non-list body, text that falls out of the bullet list, a
byte-order mark, Windows line endings, control and bidirectional characters, a
malformed or missing date, a label that could change the heading, text under
`## [Unreleased]`, a repeated or missing Unreleased heading, and a version that is
already assembled while fragments remain. It rewrites links written relative to `changes/` for the page that shows them
(the changelog at the root, or release notes with `--link-prefix`), reports
`BREAKING CHANGE:` markers and fragments hidden in a subfolder, bounds file sizes, counts and messages, and proves
that a failed changelog write, a failed temporary write, a fragment that cannot be
removed (with and without a failing restore) and a fragment edited after it was
read all leave the changelog and every fragment as they were. A real-data test
parses every fragment in `changes/`, and the repository validation runs the same
format check so a malformed fragment fails its own pull request.

`test_release_notes.py` proves that `tools/ci/release_notes.py` drafts the notes of a
synthetic next version from the template and fragments with the fixed sections in
order, the generated download guide, the shared signing and verification text,
absolute links at the release tag, the compare link and carried-forward known
issues, and that generation is repeatable and never overwrites a reviewed file. It
bounds the highlights to five, one sentence and 300 characters each, so one large
fragment cannot fill the list, and orders them security, breaking changes, added,
fixed, changed, removed. The `check` command is mutation tested: a leftover `DRAFT`
marker (accepted only by `--allow-draft`), a missing or reordered section, zero or
six highlights, an over-long highlight, a wrong download link, an edited signing,
key or upgrade text, a relative, plain-http or credentialed link, a local path, a
placeholder, a byte-order mark, Windows line endings, control and bidirectional
characters, an oversized file, a wrong title and a compare link to another tag each
fail with a named reason, while legacy notes without the format marker pass only
under `--all`. A real-data test checks every notes file in the repository, and the
publisher tests prove that the per-version file is read first, that a commit from
before the folder existed falls back to the single file, and that the pointer left
at the old path can never be published.

`test_release_train.py` proves the weekly train decision tool from recorded GitHub
responses in `tests/fixtures/release-train/` (a fictional repository, so no private
name is stored). It collects the recorded repository into a state and compares it
with the recorded `state.json`, and compares the plan for a clean week and for
three skipped weeks (no fragment, many reasons at once, unreadable data) with
golden files; set `AUTOMEXIA_UPDATE_GOLDEN=1` to refresh them after an intended
change. A table flips every input that can block a week (an absent fragment, each
kind of unfinished or non-passing required check, a blocker or dependency-watch
issue, each form of the owner's skip mark, a previous train issue or pull request,
a workspace version behind the releases, a newer stable release) and asserts the
decision becomes a skip with that reason, and that the train issue of the current
week, another week's skip mark and an unrelated tag do not. Every field that may be
null makes its rule an unknown skip, never a pass, and a list GitHub cut short does
the same. The version rule is tested for the alpha patch bump, a prepared workspace
version, the legacy first-alpha tag, tags that name no release, the native installer
limits and every row of the stable table. The ISO week and the Sunday are tested
around week 53, the first week of January and a leap day, the clock is never read,
and the summary is tested with hostile titles to show them only inside code spans.
The collector is tested for paging, truncation, re-run check attempts, draft
releases, pull requests mistaken for issues, forks that borrow a `train/` branch
name, a default branch that is not `main`, and every failure (not found, refused,
rate limited, server error, a body of the wrong shape, a checkout that is not the
head commit), which must be an error and not a skip. Consistency tests keep the
check names, the pull-request-only gate, the dependency-watch issue title and the
workflow file names the rules read in step with the workflows themselves.

`test_train_rehearsal.py` proves the Saturday decision and record against an in-memory
GitHub that applies the real client's path allowlist. The decision is refused with a
named reason for no release pull request or two, a fork or look-alike branch, a
version or head of the wrong shape, a branch behind the default branch or one whose
position GitHub did not report, and a gate that never ran, has not finished or did not
pass; hostile branch names are cleaned, bounded and shown only in code spans. The record
creates the week's issue once, updates its one comment in place, writes nothing when
nothing changed, ignores a comment by anyone but the workflow's bot or one that only
quotes the marker, walks several pages, and puts no unvalidated decision or result on
the issue. Invalid evidence is an error, while a missing record says the run stopped
before its evidence job.

`test_train_freeze.py` proves the freeze check: each window edge to the minute, the
variables read in UTC and refused when malformed or out of order, every way a train freezes
nothing, the five frozen directories, the override label, the release pull request (and a
fork that borrows its branch name), paging of pull requests and files, both names of a
renamed file, and the report and enforce modes on errors. A consistency test keeps the
default cut equal to the Friday cron.

`test_config_roundtrip.py` proves the upgrade check without building Automexia: an
in-memory pair of releases stands in for the executables. It covers the choice of the
previous release, the signature and hash checks, packages with escaping paths, links or
too many members, the isolated environment without tokens, each round-trip check and its
"not run" cases, declared breaks that apply to one previous release only, and the summary
the report reads when a platform is missing, failed or belongs to another release. The
real executables are exercised by the `Upgrade check` jobs of the release train, and
`automexia config check` itself by the application's tests.

`test_train_report.py` proves the go/no-go report. Each row is checked for pass, fail,
unknown and not run; four reports (all green, one red, unreadable data, and the same data
judged for alpha and for stable) are compared with golden files under
`tests/fixtures/release-train/`, refreshed with `AUTOMEXIA_UPDATE_GOLDEN=1`; hostile titles
and preview text cannot break the table or leave their code block; and the writes are
shown to be idempotent, to keep a person's text, to stop on broken markers, to create only
missing labels and to close only the train's own finished issues.

`test_release_metrics.py` proves each delivery measure from GitHub-shaped answers: a
normal stretch of weekly releases, a skipped week, a hotfix inside seven days, a withdrawn
release, recovery from the severity label, fewer than four releasing weeks, the twelve-week
window, the build time, re-runs and jobs without a runner, the time `main` stayed red and
the advisory age. No text from GitHub reaches the table.

The release train workflow's boundary is frozen by `test_free_plan_contract.py`:
mutations of the cron line, an extra cron line, a changed trigger, a widened pull
request path, a cancelling concurrency group, a weakened or removed off switch, the
fork exclusion, any write permission (at workflow, job or App token level), missing
credential persistence settings, a changed timeout or runner, `continue-on-error`,
a second environment, an environment or secret outside the smoke and prepare jobs, an
upgrade check that loses its rehearsal condition, a runner or its warn-only default, a
deep assurance start that loses a condition or starts another workflow, a
prepare job that loses its decision, variable or simulated-clock condition, an App
token that asks for a fourth permission or loses one of its three, a pull request gate
that runs code from the pull request or stops skipping other branches and forks, and an
environment in any other workflow each fail the contract with a named reason.
`test_release_train.py` also proves that the plan can be required to prepare an
exact version, and that the smoke check passes only when the audit report shows the
administration-only settings as readable: the recorded administrator token passes,
the recorded metadata-only token fails, and a missing row is never a pass.

`test_train_prepare.py` proves the release preparation tool. The in-memory build is
tested on a throwaway repository made of copies of the real version files, the real
notes template and the real changelog, so it stays valid after every release: it
writes every version file, the assembled changelog and the draft notes, consumes the
fragments, is byte-identical when repeated, changes nothing in the checkout, and
refuses a plan that does not prepare, a malformed fragment, a version that is not
newer, an earlier date, a changelog that already has the version, an unsafe path and
anything over its size bounds. The publisher is driven against an in-memory GitHub that
applies the same path allowlist as the real client and refuses unknown objects: the first
run creates one commit, branch, pull request and label; a second run writes no commit,
reference update or pull request edit; changed fragments refresh the same branch with a
forced update and a new description; a reviewer's ticked checklist survives a refresh
that changes nothing; a pull request closed during its week, a merged one, a branch with
foreign commits and a pull request from a fork stay untouched, while a later week prepares
a dropped version again; a moved default branch stops everything before any
write; and every refusal by the API names the step, the status and the permission to
check. The client is tested for its allowlist (no delete, merge, tag, release, other
repository or other branch), its header and body handling, oversized and unreadable
replies and refused redirects.

`test_release_train_setup.py` drives the owner's setup tool against an in-memory
repository behind the `gh` command line and a fictional App: reading the status
changes nothing, the train starts in report-only mode and a chosen mode is kept, the
train is not turned on without the App, an environment is limited to the default
branch without dropping its reviewers or deleting another allowed branch, and a
sign-in without administrator rights is refused. The App creation runs its real local
page: the manifest asks for exactly the train's permissions and no webhook, a wrong
state, code, host or second answer is refused, an App with other permissions is not
stored, and the private key reaches only the environment secret, never an argument,
a page or the output.

`test_train_gate.py` proves the pull request gate over directories and over real git
history. A pristine preparation passes, and so do a reviewer's rewrite of the highlights
and of the known issues; every other file, status, edit of an untouched manifest, version
file, changelog, Debian entry, fragment, branch name, version and notes defect fails with
a named reason, all of them reported together. A real repository proves the cut commit,
a default branch that moved after the cut, a reviewer's follow-up commit, a workflow added
on the branch, bad arguments and unrelated histories (status 2), and that the temporary
checkout is removed.

`test_release_manifest.py` rejects missing/duplicate/wrong-platform assets,
vendor-only SBOMs, version drift and private scanner paths. Platform mutation
tests reject missing QA/reproducibility targets or unbound package inputs.
`reproducible_build.py` compares two clean copies of the committed source and
verifies the unsigned inputs selected for signing; it does not attest a dirty
working tree or claim timestamped signed containers are byte-identical.

`test_first_alpha.py` also proves that the owner's logo approval covers every
alpha of the approved image and nothing else: a missing or foreign channel, a
revoked approval, a different source image, a version-only record and a stable
workspace version are each refused.

`test_first_alpha.py` also covers the build authorization that `first_alpha.py
resolve` computes from a run's event, actor, ref, commit and inputs: only the
schedule and the repository owner's manual run may build, every other event name
fails closed, release mode needs the exact current `main` commit and the
acknowledgement, a requested version or commit must equal the checkout's, and no
refusal echoes a request value into the log.

The same suite pins the callable interface of `first-alpha.yml`. One test reads
the real workflow and mutates it, one drift at a time, in thirty ways that a
caller would trip over: a missing or extra trigger (including a schedule or push
on the build itself), an optional commit, version or acknowledgement, a required
mode, a non-string input, a wrong or extra secret, a missing or mis-sourced
output, a bundle output that does not name the artifact the signing job uploads,
a concurrency group that ignores the mode or version or cancels a running build,
a job-level actor condition, and inherited secrets. Each must be rejected with
the validator's own error. Further tests assert that no release version literal
(the current one, an older one or a future one) may return to the file while tool
versions and prose are not mistaken for one, that only the signing key may be read
from secrets, that no request value or the actor is written into a script's text,
that each fact passed to `resolve` comes from the right context (event, actor and
owner from the run, every request value from an input, main read live), and that
the macOS image is named from the resolved version. The behavioral proof is a
regression dispatch of the workflow from `main`, which builds and signs a bundle
and never publishes.

Rehearsal mode adds its own checks. `test_first_alpha.py` pins that a rehearsal
builds only the current tip of `main` or of the train branch that carries the
checkout's own version (another version's branch, a longer or shorter ref name,
a stale or missing tip, a malformed hash and a wrong acknowledgement are each
refused), that a release never leaves `main`, that the bundle name and manifest
channel differ between the modes and an unknown mode is refused, and that the
real workflow keeps the release signing key in a step that runs only in release
mode and a generated, removed key in a step that runs only in rehearsal mode.
A rehearsal called from the tip of `main` for the tip of the train branch is accepted,
and a different caller, a stale tip, another branch, a malformed hash or a release is
refused; the version is read from the candidate checkout, and native platform QA is
told which commit to test.
Twenty-nine single drifts of the workflow around the signing steps, the manifest
mode, the evidence job (its name, condition, needs, permissions, retention and
secrets) and the train-branch lookup each fail the structure check.
`test_rehearsal_evidence.py` builds a rehearsal bundle of eleven packages and both
SBOMs and asserts the exact record, then removes the marker, the throwaway key, a
package or an SBOM, swaps in a release manifest, a stable channel or another
version, and feeds malformed job lists and duplicate keys; each is refused without
echoing the input. A failed gate yields a `failed` record with no bundle, and the
tool's expected job list is compared with the workflow's. `test_first_alpha_publish.py`
asserts that the owner's publisher refuses a run whose evidence job ran, a bundle
with the marker or the throwaway key, and a manifest on any channel but the
release channel.

These tests are local preparation evidence. Native Windows installer lifecycle,
macOS Gatekeeper/notarization and the required controlled hardware jobs must
still pass for the exact release source before publication.


## Full Settings coverage

Run `cargo test -p automexia-ui-model --test settings`, the backend `config::`
tests, application `settings_` and `command_palette` tests, preferences tests and
`user_preferences_restart`. These cover category search, explicit-default field
ownership, profile/theme inheritance, stale revisions, structured exports,
version-16 migration and sparse override removal. The context regression
`core_settings_update_live_cursor_and_future_defaults_without_replacing_sessions`
checks live cursor changes while retaining session identities and descriptors.

`visual_quality_settings_full` captures the production CPU primitives for every
built-in palette at 100%, 125%, 150%, 175% and 200% scale. It independently checks
opaque cards and unchanged pixels outside the dialog. Set the existing
`AUTOMEXIA_VISUAL_CAPTURE_DIR` to an isolated evidence directory to retain frames.

On an available Windows desktop, build with `visual-test-hooks`, then run
`tests/integration/resize-stress-windows.ps1 -FullSettingsOnly -Binary <test-binary>`.
The existing isolated harness supplies temporary config/state and owns cleanup.
The scenario checks the actual keyboard entry, search, value ownership, saved
choice, reset to inheritance, launch timing and reopen, while comparing config
bytes. Its native pixel assertion requires visible decrement, value and increment
ink inside the numeric control on both CPU and WGPU runs. It requires exclusive desktop input. Native results are reported per run;
model and CPU raster success do not establish Linux/macOS or screen-reader proof.

## Extension hosting points

The pane environment and extension command contracts live in
`automexia_extension_api::integration`, and the application registry that
validates and applies them is `automexia::extension_host`. Run the contract and
registry tests, and require a nonzero count:

```text
cargo test -p automexia-extension-api --lib --locked integration
cargo test -p automexia-terminal --lib --locked extension_host
cargo bench -p automexia-terminal --bench automexia_services --locked -- extension_host --noplot
```

The registry tests use fictional extensions. They cover declared and undeclared
names, the person's own switches, case rules and `WSLENV` merging per platform,
inherited-variable clearing, command dispatch with arguments passed through
untouched (including hyphenated and, on Unix, non-UTF-8 values), refusal of
duplicate or badly named registrations, and a check that no registered command
shares a name with a core command. The benchmark group measures what a new pane
pays: no extension registered, one extension adding three variables, and the
same with the WSL forwarding list merged, plus the command-dispatch miss that
every ordinary start-up now performs. On the development machine used to add it
(a reduced bench profile without link-time optimization), the cases took about
2.3, 3.6 and 4.8 microseconds against a 40-variable environment copy, and the
dispatch miss about 8 nanoseconds. Re-measure on the CI profile before quoting
a budget.
