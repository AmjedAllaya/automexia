# Upstream policy

The `rio-upstream` remote tracks https://github.com/raphamorim/rio. Automexia's
audited base is `7d595af583f6ef1ea6036a66b367ba1e5a84d4a2`, tagged locally as
`rio-base-0.5.20-7d595af`.

Upstream updates begin on a short-lived compatibility branch. Maintainers review
the upstream range, dependency/security changes, platform behavior, and conflicts,
then selectively port coherent commits into Automexia with upstream commit IDs in
the commit or PR description. Run the complete conformance and platform matrix
before merging.

Never merge a moving Rio branch directly into stable Automexia. Do not rewrite
upstream authorship, remove inherited headers, or replace the upstream MIT notice.
The legacy bootstrap package remains an external downloadable archive and is not
part of the standalone development workflow.

## Adaptation ledger: 2026-08-10 through 2026-08-13

The first post-fork audit compared `rio-base-0.5.20-7d595af` with
`rio-upstream/main` at `7f1178b77c61828c0ed2c6ab68e9d0d5b6e947e9`. The
commits below were selected for correctness, latency, and interoperability.
They were adapted by behavior instead of cherry-picked because Automexia owns a
different frontend path, semantic prompt renderer, pane model, terminfo entry,
and test command surface.

| Upstream commits | Automexia adaptation | Regression evidence |
|---|---|---|
| `390a66f`, `531b897`, `e677252` | Kitty queries and placements now report real decoder/store results; delete actions remove virtual placements; atlas releases return bytes to the shared graphics budget only after both screens release the key. | Protocol response/quiet-level tests, real image-store placement tests, virtual-delete coverage, and two-screen memory-accounting tests in `rio-vt` and `rio-backend`. |
| `574f120` | Dim/bold intensity no longer mutates explicit cell backgrounds. Named/indexed colors retain the expected inverse-video intensity rules. | Renderer tests cover explicit, indexed, named, inverse, dim, and bold combinations. |
| `3b29117`, `b0db5e1` | Appending a combining mark to an already-painted cell damages that row immediately. | A VT damage regression asserts the visible row is repainted. |
| `c79d6ce`, `5155757` | OSC, APC, SOS, PM, and DCS payload runs use bulk scanning and slice delivery while preserving bytewise state-machine behavior at every control boundary. | Exhaustive `0x00..=0xff` scanner parity plus whole, bytewise, and deterministic fragmented-stream comparisons, including large payloads. |
| `a8516f7`, with the test intent of `7470c32` and `9a9ba9c` | Scrolled-back viewport offsets remain valid during sub-region scrolling, history saturation, resize, and incremental-damage consumption. | Viewport/history unit tests, a renderer-neutral convergence harness with 200 seeded parser/render races, and `cargo xtask test resize-stress` (2,000 grid transitions and 1,000 queued PTY resizes). |
| `84c64d9` | DCS synchronized-update begin/end forms share the existing CSI buffering lifecycle, tolerate fragmented input, and advertise `Sync` in Automexia's terminfo without importing upstream product metadata. | CSI/DCS interoperability, fragmentation, timeout, and flush tests; identity verification requires the exact terminfo capability. |
| `a7562aa`, `547a485`, `70eb1bb`, `916ef7f`, `7f1178b` | Modifier changes refresh link hints without pointer movement. A primary click latches one exact visible match, suppresses terminal mouse reporting for both event halves, opens only on a matching plain release, damages cleared highlights, and requests the repaint. Chrome and panel routing cannot retain a stale latch. | Exact hint-identity and mouse-ownership tests plus all-target desktop tests under mouse-mode-compatible routing. |
| `e2e3045`, `be39b89` | In the retained legacy wcwidth path, VS15/VS16 attach only to emoji bases and never change logical cell width. This prevents tmux and shell redraw math from diverging without importing the deferred mode-2027 architecture. | Narrow and wide emoji, non-emoji filtering, combining marks, pending-wrap, sequential-selector, and following-character VT regressions. |

The audit intentionally deferred the mode-2027/grapheme-cluster architecture
and the new public `cluster_width` API. Only the two independent legacy-selector
corrections were adapted. The remaining series replaces core cell/extras and
width contracts that Automexia's semantic prompt reflow, selection, renderer,
and extension boundaries currently depend on. It requires a dedicated ADR,
cross-platform width corpus, fuzzing, renderer goldens, and migration work; it
must not be smuggled into a correctness port. Upstream release preparation,
Nix/MSYS cache policy, website/Canario work, and Rio frontend metadata are not
applicable to this repository. The hidden-tab titlebar fix is also not copied:
Automexia's custom chrome has a separate tested double-click and resize model.

Every later audit must append a dated section with the compared head, selected
hashes, local behavioral changes, test evidence, and explicit deferrals. This
keeps selective ports reviewable without pretending the histories are directly
mergeable.

## Author audit: 2026-08-13 through 2026-08-15

On 2026-08-15, maintainers fetched `rio-upstream/main` and audited every commit
authored by Raphael Amorim from the start of 2026-08-13 through the audit time.
The compared upstream head was `926a398e2bcf3641c49cdfa13a11a837a574eea4`;
the calendar window contained 19 commits. Commit IDs below are evidence, not a
claim that Automexia can safely merge the upstream branch.

| Upstream commits | Disposition in Automexia | Evidence or prerequisite |
|---|---|---|
| `926a398` | Already superseded. Exit events are resolved by exact route across pane-local tabs, splits, and background window tabs. Removal updates the selected route and index, while delayed intentional-close events are acknowledged only once for their exact route. | Context-manager route isolation and intentional-close regressions. Automexia deliberately retains the neighboring-tab selection rule of its own window/pane model. |
| `8cd6d36` | Adapted. The desktop binary weak-links CoreGraphics on macOS targets without lowering Automexia's declared macOS 11 deployment floor or affecting Windows resources. | Native macOS compile/package jobs plus a repository policy test that rejects removal or hard-link drift. |
| `8784acc`, `4242d04` | Adapted by API contract. Private `librio` now forwards mouse press/release and 1002/1003 motion, preserves SGR and legacy release encoding, supports Shift-to-select bypass, rejects invalid buttons, and exposes null-safe C entry points and header declarations. | Cross-platform encoding/C-boundary tests, Unix PTY ownership tests, and the compiled C smoke source. |
| `5432ea8`, `a0fb6da` | Deferred as an optional visual redesign. Automexia's trail owns pane route changes and explicit geometry-change snapping, neither of which exists in the upstream replacement. Replacing 900+ renderer lines without preserving those contracts would reintroduce cross-pane trails during resize. | Requires an ADR, deterministic thin/block/beam geometry goldens, route-switch and resize-storm coverage, frame-time/allocation benchmarks, and controlled GPU visual evidence. The current bounded trail remains supported. |
| `7f1178b`, `916ef7f`, `70eb1bb`, `547a485`, `a7562aa` | Already adapted in the preceding ledger. | Exact visible-match latch, terminal damage, repaint, modifier refresh, and terminal-mouse ownership tests. |
| `b489755` | Adapted where independent of the deferred grapheme model. A regression now proves extras-table reclamation removes stale interning entries before equal content is reallocated. | `rio-vt` reclamation regression. The accompanying prepend limitation belongs to Rio's absent grapheme-LUT path. |
| `62015b6`, `faff841`, `dca057d` | Deferred with the mode-2027 grapheme architecture. The public `cluster_width` API depends on Rio's `rio-unicode`, `grapheme_lut`, and `Mode::GRAPHEME_CLUSTER`; exposing it over Automexia's retained legacy grid would promise parity it cannot provide. | Dedicated ADR, Unicode/terminal width corpus, C/Wasm parity, fuzzing, renderer goldens, and migration of semantic prompt/selection/reflow contracts. |
| `821cebd` | Not applicable. It is Rio's `0.5.24` release-version change; Automexia owns its `0.4.x` product version and private crate policy. | Identity, provenance, and package metadata gates. |
| `be39b89`, `e2e3045` | Already adapted in the preceding ledger to the retained legacy width path. | VS15/VS16 emoji-base and width-stability regressions. |
| `84c64d9` | Already adapted and branded in the preceding ledger. | DCS/CSI synchronized-update interoperability, fragmentation, timeout, terminfo, and identity tests. |

This audit therefore selected three coherent changes: the macOS weak-link,
complete embedded mouse input, and the independent extras interning regression.
It did not import Rio version metadata or incomplete slices of renderer/Unicode
architectures. Future audits start after `926a398` and must reevaluate deferred
series against Automexia's then-current ADRs and test evidence.

## Upstream audit: 2026-08-15 through 2026-12-08

On 2026-12-10, maintainers compared Automexia `main` with `rio-upstream/main` at
`353efbccb8e19ac38a340d295027ab119c9163f9` (2026-12-08). The range started after
the previous audit's head `926a398` and holds 146 upstream commits. Each commit
was classified: 26 relevant fixes, 11 relevant features, 11 performance changes
and 98 not applicable (release preparation, Nix and packaging, the `librio` C
embedder API, Rio's own chrome, and behavior Automexia already has). Only
behavior that was checked against Automexia's own code was ported, by behavior
and not by cherry-pick, with the upstream commit IDs in each pull request. The
Rio licence is MIT; inherited headers and the notice are untouched, and
third-party co-authors of an adapted commit are credited in its pull request.

### Ported

| Upstream commits | Automexia adaptation | Regression evidence |
|---|---|---|
| `0cfe201`, `21082c0` | The Unix PTY launcher sets a nonzero line speed on the child's terminal before it starts, so BSD-derived kernels do not size the output queue for a zero baud rate. A refusal logs a warning and the launch continues. | A `teletypewriter` termios test reads the speed back on Linux CI. macOS throughput was not measured. |
| `ea52606` | macOS keypad Enter types a carriage return instead of the ETX control character AppKit reports for it. Other keys are untouched. | Unit tests in `rio-window`; hosted CI compiles them for macOS but does not run them, so the behavior on a real Mac is not yet confirmed. |
| `aec5eb7` (combining-mark cap only) | A cell keeps at most 64 combining marks. Found while porting: a mark on a cell under an OSC 8 hyperlink was added to the extras slot that every cell of the link shares, so it spread to the whole link; the mark now goes into a copy of the slot. The rest of the upstream commit (APC/OSC buffer caps, kitty chunked uploads) is already covered by Automexia's own limits. | `rio-vt` grid regressions for the cap, for marks below it and for the hyperlink case. |
| `3e22341` (with Mitchell Hashimoto) | Glyph Protocol outlines are limited to 64 KiB decoded (5,461 points) per outline and per registration, refused with `reason=outline_too_large` before point storage is allocated. The protocol specification documents the code and the budget. | `rio-graphics` decoder tests and `rio-vt` registration tests, including the container aggregate and the exact budget. |
| `57c49d0` (in part) | The parser keeps the text payloads of OSC 7, OSC 8 (the URI), OSC 9 (the body) and OSC 777 notify whole instead of splitting them at `;`. ConEmu's numbered OSC 9 forms no longer raise a notification whose body is a number. | Parser and handler tests with every read split, including payloads past the parameter limit and an oversized payload that is still rejected. |
| `7ae0875` | The installed terminfo entries carry `Tc`, `setrgbf` and `setrgbb`, in the semicolon form every terminal parses. | The packaging check requires the capabilities; the Linux package smoke runs `infocmp` on both names. |
| `d449cc2` (in part) | `working-dir`, `--working-dir` and profile folders expand a leading `~`. A missing or unenterable folder no longer stops a session, which starts in the default folder with one explanation. The check runs before the spawn, which stays transactional (ADR 0069). | `rio-backend` folder and profile tests and real-PTY session tests on Linux CI. Windows and macOS are compiled only. |

### Deferred, with the prerequisite

| Upstream commits | Why it is not ported yet | Prerequisite |
|---|---|---|
| `e3f6b53`, `5af31b9` | Windows PTY pipes: dropping the writer can hang on a blocked write to a full ConPTY pipe, and the input ring splits a message that straddles its wrap. Verified in Automexia's code. The module is Windows-only and hosted pull request CI only compiles it for Windows. | A native Windows test run before a concurrency change merges. |
| `4db0478` | Synchronized output: when the begin marker is not at the start of a read, the rest of that read reaches the grid before buffering starts. Verified. The fix belongs in Automexia's own parser (stop at the marker), not in Rio's presentation-hold redesign. | A measured benchmark of the parser hot path; pull request CI has no performance gate. |
| `e19a206` | Focus reports follow the active pane (today `CSI I`/`CSI O` follow window focus only). | A change to the context manager's focus ownership with pane and tab switch tests. |
| `7c4774e` | Per-size CoreText sharing speeds shaping on macOS. The fix it builds on (`2f0f660`, `59203cc`) is ported, below. | Measured macOS benchmarks. |
| `d449cc2` (the `home` and `inherit` values) | New configuration values. `~` names the home folder and `navigation.current-working-directory` already covers inheriting. | A product decision. |
| `f34722e`, the `9;9` part of `510897a` | OSC 7 bare absolute paths and OSC 9;9 as a working-directory source. OSC 9;9 names no host, so a remote shell's report cannot be told from a local one, unlike Automexia's OSC 7 path. | A decision on the remote-session trust model for the working directory. |
| `7baad0a` | Restrict Glyph Protocol registrations to U+100000..U+1003FF. It breaks clients that register at U+E000. | A compatibility decision. |
| `260bf95`, `284f9a9`, `a3b0819`, `99143d6` | The input and wakeup latency series. Automexia already caps locked reads at 64 KiB. | Measure first with the `pty_latency` example from `7c2ee76`. |
| `af4a330`, `d7b2d51`, `4ddaa22`, `1106bb8`, `761f5a5` | The style-table saturation redesign. Automexia saturates at 65,535 styles per grid and then uses the default style. | An ADR. |
| `aaa6dc1` | OSC 7501 program status. | Evidence that agent CLIs emit it; adoption was not confirmed. |
| `93983b7` | Notify when a command finishes. Automexia already receives OSC 133 C and D and can build this on its own events. | A product decision. |
| `a04054b`, `0156493`, `04bea19`, `96698f8`, `51e234f`, `9aff5b8`, `64e441e`, `0f274e8` | The code has diverged, so each needs checking. | Port upstream's tests first and see what fails. |

### Ported after the audit

Ported on 2026-12-22 from the table above, by behavior.

| Upstream commit | Automexia adaptation | Regression evidence |
|---|---|---|
| `2f0f660`, `59203cc` (CoreText faces; `2f0f660` is by Ayman Bagabas) | A macOS font lookup keeps the face CoreText matched instead of reopening its file, which loaded the first face of a variable font or a collection. Coverage, advances and the system cascade use the same handle. | `sugarloaf` font tests, run by the macOS CI job. |
| `49ad037` (layer gravity) | The Metal layer pins its contents to the top left, so a stale frame is not stretched after sleep and wake or a change of screen scale. | A `sugarloaf` test reads the layer's gravity back in the macOS CI job. The visual effect has not been checked on a physical Mac. |
| `cd64f8b` (the Windows composition-window mask) | Ported on 2026-12-29 with inline composition in every typing field ([ADR 0128](docs/adr/0128-windows-inline-composition.md)). | `rio-window` Windows tests and application field tests. No run with a Japanese or Chinese input method on a Windows desktop yet. |

Not applicable or already covered: the partial-UTF-8 fix `4c41e1c` (Automexia
fixed it independently), PTY close and SIGHUP lifecycle, close-on-exec, the
bundled ConPTY and its loader, paste handling, notification escaping, hover link
scanning, bounded OSC, APC and XTGETTCAP input, and kitty shared-memory media
(Automexia rejects every non-direct transmission). The mode-2027 and `rio-grid`
architecture stays deferred as recorded in the earlier audits. Future audits
start after `353efbc`.

## Upstream audit: 2026-12-11 through 2026-12-19

On 2026-12-22, maintainers compared Automexia `main` with `rio-upstream/main` at
`1653514e5964a7c4fefacd7247fc152e84f40779` (2026-12-19). The range started after
the previous audit's head `353efbc` and holds 8 upstream commits; Rio had not
published a release since 0.5.32. The review also looked at the upstream author's
related repositories and crates (`objc-rs` 0.3.2, `baremetal` 0.33.0 and
`block-rs` 0.2.0 were already the latest releases). Only behavior that was checked
against Automexia's own code was ported, by behavior and not by cherry-pick. The
Rio licence is MIT; inherited headers and the notice are untouched.

### Ported

| Upstream commit | Automexia adaptation | Regression evidence |
|---|---|---|
| `1653514` (kitty flags on a screen switch) | Switching screens re-derives the kitty keyboard bits of the terminal mode from the active screen's flag stack, for modes 47, 1047 and 1049. Key encoding reads those bits, so the other screen's encoding stayed in effect until the next push or pop. | `rio-vt` alternate-screen tests. |
| `1653514` (DECSC, DECRC and origin mode) | The saved cursor keeps origin mode, per screen, and DECRC, mode 1048 and leaving mode 1049 restore it. A full and a soft reset forget it. | `rio-vt` origin mode tests. |
| `1653514` (CBT) | `CSI Z` drops a pending wrap and goes to the first column when no tab stop precedes the cursor. | `rio-vt` relative cursor tests. |
| `1653514` (selection text across a wrapped wide character) | Copying up to the leading spacer takes the wide character from the row below it instead of the row above, in the selection text and in its size check. | `rio-vt` soft wrap tests. |

### Deferred, with the prerequisite

| Upstream commits | Why it is not ported yet | Prerequisite |
|---|---|---|
| `61ad721`, `d23f1b1`, `a2e4482` | Parser fast path for CSI and escapes, exact row occupancy across erases, and scrolls reported as row rotations. Performance work on the parser and on all GPU backends; upstream states no figures in the commits. | Measured benchmarks on the candidate; pull request CI has no performance gate. |
| `d15fc39` | Zero-width marks move from cell extras to per-row storage, a redesign across the grid, the renderer and `librio`. Automexia already bounds the marks per cell and copies a shared hyperlink slot before writing. | A measured memory need and an ADR. |
| `1653514` (VT snapshot API) | A serializer that replays history, both screens and terminal state. Automexia has no consumer for it yet. | A product use, such as reattaching a session or moving a pane between windows. |

Not applicable or already covered: CUU, CUD, CNL and CPL at the scroll margins
and homing on DECOM (Automexia has its own, with tests), the regex-free hex color
parser (already bounded and regex-free), the no-room-to-widen guard (Automexia
never widens a cell for a presentation selector), the OSC 133 last-output lookup
(Automexia has its own command output actions), and the `tracing` to `log`
swap (an internal refactor). Future audits start after `1653514`.

## Deferred port: Windows PTY pipes, 2026-12-22

The 2026-08-15 to 2026-12-08 audit deferred `e3f6b53` and `5af31b9` until a
native Windows test could run before the change merged. The pull request Windows
job now runs the `teletypewriter` library tests, and both are ported by
behavior. The Rio licence is MIT; inherited headers and the notice are
untouched.

| Upstream commit | Automexia adaptation | Regression evidence |
|---|---|---|
| `e3f6b53` (ring wrap) | Both sides of the PTY ring cross its end in one call, and the writer worker's buffer is as large as the ring, so input that straddles the wrap reaches the pipe in one write. | `teletypewriter` ring tests. |
| `5af31b9` (in part) | Dropping either pipe repeats the cancel of its worker's blocking call until the worker ends, so a write to a full pipe cannot hold the close, and an early cancel cannot be missed. | `teletypewriter` pipe and ConPTY tests on the Windows runner. |

The rest of `5af31b9` is already covered: Automexia's workers wait under a mutex
that the other side takes, a pipe that reported its end drops without a second
join, buffered output is read before the end, and a retired reader keeps its
pipe drained.
