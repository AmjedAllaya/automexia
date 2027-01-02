# Architecture

This document describes the public architecture of Automexia's free terminal.
It is intentionally limited to current terminal behavior and the maintenance
boundaries needed to keep that behavior secure and reliable. Unreleased
advanced features and commercial architecture are maintained privately.

## Layers

Dependency flow is one way:

```text
application
  -> terminal/session coordination
  -> renderer-neutral snapshots and input routing
  -> VT state and PTY/process adapters
  -> platform adapters

optional installed extension
  -> versioned capability contract
  -> application-owned broker
```

The VT parser, PTY owner, renderer, configuration store, and application each
have one authoritative state owner. Optional code cannot become a second owner
for terminal cells, process lifetime, routes, focus, or persisted settings.

## Terminal and session ownership

Unix launch entry points share the existing transactional process adapter with
explicit compatibility policies. Native account/name buffers and PTY descriptors
have bounded, owned lifetimes; failed execution returns to the parent without
publishing a PTY. See [ADR 0069](adr/0069-transactional-unix-pty-launch.md).
Windows pipe storage uses safe shared ownership and fixed-capacity transfers;
see [ADR 0068](adr/0068-safe-windows-pipe-buffer.md).
The Windows launch adapter validates signed geometry and bounded native strings
before PTY allocation. Explicit environment batches are checked before wide
copies and use native ordinal name identity with last-override precedence;
see [ADR 0071](adr/0071-validated-windows-launch-boundaries.md).

Screen edits follow the VT rules around the cursor. Deleting characters moves and
blanks only cells at and right of the cursor, however large the count. A wide
character is one unit: an edit that would keep only one of its halves clears
both, and search never stops between them.

The native PTY adapter selects the core grid's resize policy before output is
served. ConPTY (including WSL on Windows) retains its history-free mutable
viewport origin; Unix PTYs retain their native reflow behavior. Wrapped history
seams use non-content padding rather than a duplicate output cache. Column
reflow also distinguishes ConPTY hard-line fill from Unix explicit whitespace:
native trailing padding cannot create extra logical output rows. Native seam
partitioning preserves the final real cell, including inter-column blanks, and
the native cursor reserves its cell at an exact shrink margin. All-blank soft
wraps retain their spaces when copied; only hard breaks create newlines. Forced wraps,
cursor distance and text extras remain owned by the grid. A pending wrap at the
last column ends with a line feed, reverse index, or character or line edit, so
the next character never wraps from a row the cursor has left. Prompt
editing does not authorize claiming historical repaint rows. See
[ADR 0048](adr/0048-native-resize-and-prompt-ownership.md).
For mixed-axis native resizing, column reflow precedes height reduction so live
text is not prematurely archived. Printed-space fill below the cursor uses the
native content predicate; former seam fragments retain soft wraps and non-content
padding even after moving entirely into history. Erasing above the cursor
clears every visible row above it, including the first.
For managed ConPTY sessions, the PTY worker commits native and grid dimensions
from the same coalesced resize. UI requests update cell metrics without reflowing
ahead of that transaction. Renderer snapshots use the last committed grid and
refresh after its damage event; a failed native resize cannot advance grid size.

ConPTY prompt recovery cannot move the native protocol cursor. Input remains
ordered through the PTY write adapter before later resizes; channel batches are
bounded. Successful Windows character-grid changes allow a 50 ms asynchronous
input-settle interval for native editor compatibility, while output and shutdown
remain live. Ordinary input and Unix PTYs have no such interval. See ADR 0048
for the measured failure, tradeoff and removal criteria.

Selection endpoint tracking belongs to the existing VT grid resize traversal,
with two fixed-size trackers and no alternate terminal buffer. The
[selection reflow contract](adr/0043-retained-selection-reflow.md) defines
cropping, eviction and rectangular-selection behavior.

A session owns exactly one PTY or ConPTY endpoint, child-process lifecycle,
terminal state, ordered input queue, resize generation, and exit outcome. Panes
and tabs reference sessions through stable route identities. Closing a view
cannot silently attach another view to the same PTY or transfer ownership.

The PTY worker handles confirmed child-exit readiness before obsolete queued
input or resize work, after explicit host cancellation. One owner drains final
available output and publishes child exit, terminal close and render in that
order. Fatal transport errors reconcile an already arrived child notification;
an I/O error alone never fabricates a child status. Native adapters retain
process-tree and join ownership. Final available output can span multiple read
batches, with a separate 4 MiB ceiling, cancellation between batches and a
content-free limit warning; ordinary live-read and resize budgets are unchanged.

A normal update follows this sequence:

```text
PTY bytes
  -> bounded decoder and VT parser
  -> terminal-state mutation
  -> immutable renderer snapshot
  -> publish snapshot
  -> request a frame
```

Input follows the reverse authority direction:

```text
keyboard / pointer / IME
  -> focused application route
  -> modal and binding policy
  -> exact session input queue
  -> PTY
```

Modal surfaces consume their own input. Text from terminal output, search
results, links, previews, or installed components never becomes PTY input
without an explicit user action.

## Core and extension ownership

Explicit `amx search` and `amx docs` commands extend the existing application
CLI/default-handler owner. They share bounded query validation with `amx google`
and do no work on terminal hot paths. See
[ADR 0063](adr/0063-explicit-browser-search-routing.md).

`amx find` and `amx explain` activate installed local tools explicitly through
the app-owned bounded process adapter, not terminal hot paths or generic Quick
Action execution. WSL filters relative/empty guest PATH entries before selecting
its isolated Python supervisor and retains one scoped guest lease;
see [ADR 0064](adr/0064-bounded-explicit-local-tools.md).

`amx open` extends this explicit application boundary with directory-only
validation and the existing desktop adapter. WSL directory resolution is a fixed
isolated child of the leased helper; no startup, renderer or PTY path performs
filesystem discovery. See [ADR 0065](adr/0065-explicit-directory-handoff.md).

`amx edit` shares only the path mechanism with directory opening. Its regular-file
policy, strict user-root editor preference and fixed editor-URI authority remain
application-owned. It does not change terminal settings-editor behavior or enable
generic Quick Action execution. See [ADR 0066](adr/0066-explicit-editor-file-handoff.md).

`amx repo` uses installed Git for one bounded read-only remote lookup, validates
the host/path policy locally, and uses the existing browser adapter. Previews
perform no repository-existence API or authentication. See
[ADR 0067](adr/0067-local-repository-browser-navigation.md).

Current capability-free shared contracts are owned by
`automexia-connectivity` and `automexia-command-productivity` where required
by existing source consumers. These package names are maintenance facts, not
public product announcements.

The capability-free `automexia-extension-runtime` owns bounded worker admission,
registration and retirement. Native join acknowledgement and outstanding
registration leases prevent premature replacement; cleanup retains its charged
owner through blocked work. Application consumers own request identity, result
publication and cancellation. See
[ADR 0073](adr/0073-bounded-extension-worker-retirement.md).

`automexia-extension-api::surface` owns bounded, versioned semantic table data.
The application-owned surface slot validates trusted grant binding, frame size,
generation, revision and expiry while retaining at most one snapshot. Its
`automexia-ui-model::semantic_table` presentation owns that same snapshot plus
bounded geometry and selection; replacement reconciles row/resource identities
outside input/render paths. Borrowed presentation carries its displayed revision,
and host navigation rejects stale revisions and non-ready states. This
[contract](SEMANTIC-SURFACE-CONTRACT.md) has no automatic UI or provider transport
activation; terminal embedding surfaces keep their separate identity and owner.

Core terminal crates own behavior required by every installation: VT state,
PTY/process lifetime, input routing, panes and tabs, configuration, snapshots,
and platform integration.

Extensions are optional and versioned. They may contribute bounded data or
commands only through application-owned contracts. The application validates
capabilities, size, lifetime, route, generation, and publication before accepting
a contribution. Disabling or removing an extension must leave the terminal
usable and clean up its workers, queues, caches, and temporary state.

Network, credential, provider, filesystem, and process authority do not belong
on input, PTY, resize, startup, or renderer hot paths.

Plain operational status classification belongs to the application's
`automexia::output_semantics`, independently of optional DevOps discovery.
Its bounded, allocation-free recognizer distinguishes lifecycle from
readiness; the core grid emitter maps generic severity to active palette colours
and preserves explicit application ANSI. No provider access, worker or persisted
state participates in this row path. See
[ADR 0052](adr/0052-truthful-operational-status-colours.md).

Passive Kubernetes prompt projection uses the workspace-pinned serde-saphyr
reader in the same DevOps extension. Explicit parsing limits retain only context
and namespace; fixture and benchmark dependencies are development-only. Windows
guest filesystem reads use an application-owned, cancellable helper before GUI
startup, never provider execution in the renderer. See
[ADR 0055](adr/0055-session-local-prompt-discovery.md) and
[current scope and verification](PROMPT-CONTEXT-ASSURANCE.md).

Grapheme boundaries and label compaction belong to the capability-free
`automexia-extension-api::text` owner. Its public helpers distinguish trimmed
labels from whitespace-preserving display text and borrowed prefix slices.
Compaction counts the ellipsis within the grapheme limit; it is not a byte,
terminal-cell or pixel limit. Consumers retain original values and own their
input limits. Font measurement and visual fitting remain renderer responsibilities.
The text benchmark's Criterion dependency is development-only.
The suggestion presentation model uses the whitespace-preserving contract for
visual labels only. Its bounded full accessible name and insertion value remain
separate from shortened labels; generated ellipses never inherit match indices.
Candidate identity and acceptance authority remain with the application broker.
Connection Hub adapters retain their existing extra-ellipsis and wrapping
policies but obtain cluster boundaries from that same shared text owner. They
do not shorten the underlying connection or review model.

Sugarloaf's grid CPU path uses private cpu_raster primitives for opaque RGB
packing, rounded premultiplied source-over, grayscale masks and color glyphs.
The caller owns its destination buffer, atlas, row/cursor state and resource
lifetime. Mask text colors are straight RGBA; color-atlas bytes are already
premultiplied. Background normalization and fill policy remain in the grid.
Immediate-mode Text currently retains its own equivalent scalar blits; the
legacy rich-text CPU renderer has a distinct SWAR/SIMD rounding contract.
These are not shared GPU allocation, shader or synchronization authorities.

Sugarloaf's immediate-mode text owner retains at most 512 shaped runs and
2 MiB of text/glyph-vector payload, with capacity-aware accounting, FIFO
eviction and full text/font/style identity checks behind its hash index.
Oversized runs are usable without being cached; immutable shared runs avoid
cloning glyph arrays on a cache hit. These are retained-payload bounds, not
total process-memory or transient shaping-input limits. Shape, ascent and
private text-atlas keys use the actual rounded raster size, independently of
the grid atlas's quarter-pixel units. No GPU ownership or extension edge changes.
The existing Sugarloaf font-reload boundary also replaces the immediate Text
library, discards pending labels and invalidates font-derived caches and atlas
slots. It retains backend allocations and scale, and does not discover fonts
or initialize an unused backend. The CPU presentation cache is invalidated by
that same reload boundary, so unchanged draw-instance bytes cannot suppress
the repaint after a font change.
Sugarloaf sets up the Text backend when it creates the surface: labels are
rasterized into its atlas as they are drawn, before the first submit, so a
backend set up at submit time would lose every label of the first frame.
macOS has no label pass for wgpu: it draws labels through Metal or the CPU
renderer. A macOS build made with the `wgpu` feature shows none when
`backend = "webgpu"` is selected. No release build enables that feature on macOS.

The Fonts customization page uses the existing application preference overlay
and Sugarloaf font library. One bounded preparation worker admits one request;
font discovery/loading stays off input and rendering threads. A prepared library
is published only while the editor, pane and settings revision still match.
Cancellation and a 30-second deadline retain cleanup ownership until work returns.
The installed-font picker shares that worker for native inventory and previews.
It bounds/sanitizes names, keeps one latest queued selection, and checks picker
generation as well as revision/window/pane before publishing. Temporary previews
replace only the originating screen resources; its immediate UI text retains the
saved library for legibility. Escape/close/stale targets restore the router's
current library. Apply reuses the prepared preview in the existing typed edit;
previewing never modifies preferences. No second font parser or installer exists.
Only successful preparation updates the router, existing screens and saved
preferences; screen font caches and every local tab's metrics refresh together.
Information tags share the same picker and worker. Version-15 preferences own
one `TagStyles` value: shared optional fields and at most 16 stable-slot overrides.
The effective recipe carries this derived, nonserialized style projection; its
layout serialization is unchanged. Pure UI-model helpers resolve inheritance,
contrast, metrics and outlines for both preview and terminal painters. Tag family
inventory is deduplicated (at most 17 names) and prepared with four face slots per
family in the existing Sugarloaf library. Auxiliary faces are excluded from the
ordinary terminal fallback walk. DrawOpts selects a prepared preferred face and
uses existing Unicode fallback for uncovered glyphs. Bounded ASCII coverage and
shape caches are invalidated on font replacement. Preview identity includes the
owning setting; cancelling restores both resources and effective tag styles.
See [ADR 0096](adr/0096-shared-and-individual-tag-styling.md).

Version-10 preferences add a validated theme snapshot and migrate strict version-9
snapshots without overwriting them. The Settings-owned gallery uses the existing
backend `Theme`/`Colors` parser and one indexed descriptor inventory. Application
owns temporary window preview and durable Apply; a bounded theme-library worker
owns scanning, validated import, canonical export and duplicate-copy writes.
See [ADR 0088](adr/0088-theme-gallery-and-preview-transactions.md).

Version-11 preferences add four bounded caption-style profiles while preserving
version-10 rollback snapshots. The existing island caption painter also draws
nonexecuting Settings previews; the screen's native action owner and hit slots
remain unchanged. See [ADR 0089](adr/0089-window-control-style-profiles.md).

Version-9 preferences add typed font/color overrides and import strict version-8
snapshots only when the new pair is absent. See
[the font customization decision](adr/0087-font-customization-and-resource-preparation.md).

Responsive label fitting has a renderer-local implementation in
apps/automexia-terminal/src/renderer/text_fit.rs; the responsive surface owns
the active-font adapter. It measures whole candidates with the same DrawOpts
used to draw them, preserves whitespace and source grapheme boundaries, and
includes the marker in the measured budget. Work is limited to a 16 KiB source
view, 2,048 retained graphemes and 26 measurement probes. An incomplete boundary
at the view edge is not retained. Non-monotonic shaping can produce a conservative
fit; the contract is a confirmed finite advance within the available width,
not maximal filling, arbitrary ink-overhang clipping or additional bidi support.
This module adds no extension, persistence or filesystem authority and does not
change underlying editable or accessible values. Font resolution stays with Text.
Probe strings reuse one fallibly grown buffer capped at the source-view bytes
plus the three-byte marker. Confirmed offsets use the existing SmallVec owner
with 64 inline slots and bounded spill capacity. The final display is rebuilt
from the exact measured winner; unchanged labels continue to borrow their source.

Suggestion label drawing lives in the private renderer sibling
apps/automexia-terminal/src/renderer/suggestion_text.rs. Its thin overlay
adapters retain theme conversion, layout, hit targets and activation ownership.
Plain and matched labels use the same bounded fitter. Matched candidates are
measured as the exact styled runs that will be drawn; drawing reuses the
returned advances. Runs borrow source slices, and explicit marker provenance
keeps generated ASCII dots neutral even across Unicode Prepend boundaries.
Adjacent neutral source and marker text remain one shaped run. Literal source
dots retain their match ownership. These fitting guarantees do not certify
arbitrary glyph-ink clipping; full editable and accessible values remain intact.

The unpublished `tools/renderer-benchmarks` package measures this private module
by path inclusion, without a runtime library or application-binary build.
Only development dependencies and its explicit benchmark target are permitted;
no workspace package may depend on it. See
[ADR 0047](adr/0047-private-renderer-benchmark-boundary.md).

## Output readability

Keyboard hyperlink review extends the existing core hint owner. Bounded visible
cell/extras snapshots and cell-aware matching preserve OSC 8 destinations and
reject stale route/output/geometry before activation. Input stays modal and
default opening uses the existing platform adapter with validated targets and
content-free diagnostics. See [ADR 0061](adr/0061-keyboard-hyperlink-review.md).

Command-result row bands belong to the core renderer's private
`command_results/rows.rs` geometry owner. It splits proven visible output bounds
into inset fixed-grid bands; it never detects commands, parses tables, modifies
cells or inserts blank rows. The existing completion owner retains colour, pulse,
prompt gutter and route identity. The iterator allocates no storage, derives each
position from its index to avoid accumulated fractional drift, rejects nonfinite
geometry and caps work at 8,192 bands per surface. Existing CPU/GPU rectangle
submission consumes the same geometry. The private renderer benchmark includes
this module directly; no extension, persistence or dependency boundary changes.

The same geometry owner gives command boundaries a short leading accent rather
than a pane-spanning line: at most 48 logical pixels, at most one quarter of the
pane width, with a leading inset up to 12 pixels. Invalid or unpaintably small
rectangles are omitted. Structural pane dividers and their pointer targets stay
with the layout owner. The marker does not change completion identity or the
completion pulse. This is draw-only core feedback under
ADR 0035, not an optional extension or a terminal-grid mutation.

Command context and timestamps now share the application-owned wrapping layout
in `renderer/command_info.rs`. A verified blank prompt row can occupy several
display rows without adding VT rows. The pane's `RenderableContent` projection
maps grid paint, selection/search, pointer input, carets, images and scrolling.
Complete labels remain reachable in short windows; native protocol coordinates
and copied output remain unchanged. Unexpanded frames have an allocation-free
identity map. See [ADR 0059](adr/0059-wrapped-command-information.md) for limits,
ownership, compatibility and validation boundaries.

Completion date/time/result appearance is typed in backend presentation config.
The app's timestamp formatter, band placement and text painter are shared by the
terminal and live settings preview. Its lazy catalogue avoids reducing extension
capacity, and the v8 preference overlay preserves strict read-only v7 migration.
Calendar conversion uses the existing workspace `time` crate without renderer I/O.

## VT control-string trust boundary

The existing Kitty image ingress retains received bytes only. Declared transfer
size is validated before decoding and never used as a reservation hint.
Continuation accumulation checks arithmetic and the per-image ceiling before
fallible bounded growth. Rejection retires the affected upload, preserves other
uploads and respects its original response identifiers and quiet policy.
These are per-transfer guarantees; aggregate retention and decoder peak memory
remain separate resource evidence.

Terminal output is untrusted input. CSI, OSC, DCS, APC, image protocols,
hyperlinks, titles, clipboard requests, and private control sequences are parsed
with explicit byte, dimension, nesting, and state limits.

Malformed or unsupported sequences are ignored or reported safely. Control
strings cannot launch processes, evaluate a shell, read arbitrary files, or
bypass user confirmation. Terminal and parser fuzz corpora include fragmented,
oversized, Unicode, control-character, and historical failure cases.

An OSC, APC, or DCS string ends in one of two ways: `ESC \` (7-bit ST, and BEL
for OSC) finishes and dispatches it, and CAN or SUB abandons it without
dispatching. A DCS payload is bytes, and every byte from 0x80 to 0xFF belongs to
it, as in APC, SOS and PM strings. A raw 0x9C is not an 8-bit ST and a raw 0x9B
does not open a CSI there, because both are UTF-8 continuation bytes in payloads
such as the text of a multiplexer notification (`Ü` is `C3 9C`). A program that
ends a DCS string with a bare 0x9C leaves it open until the next `ESC`, CAN, or
SUB, so it must send `ESC \` instead. OSC numeric
fields, such as palette indices, progress values, and semantic-prompt ids, are
plain ASCII digits: a leading `+` or a digit separator is rejected, not
accepted as a number. `OSC 22` with an empty name hands the mouse pointer back
to the terminal.

Glyph Protocol registrations are bounded twice. The wire payload is capped at
64 KiB, and the decoded outline is capped at 64 KiB (5,461 points) because the
`glyf` flag encoding expands a small payload many times over. A larger outline,
or a colour container whose outlines together exceed the budget, is refused with
`reason=outline_too_large` before any point storage is allocated; see
[the protocol specification](../specs/glyph-protocol.md).

## PTY and process lifecycle

Corcovado publishes registration before sampling pending work, paired with a
fence on the sender's empty-to-nonempty path. This prevents the first message or
final disconnect from falling between two missed observations. Native poller
regressions and an independent model own this contract; queue admission and
accounting remain separate. See [ADR 0074](adr/0074-channel-registration-publication.md).

PTY input channels retain a dedicated cancellation wakeup shared by their sender
clones. Closing a pane can therefore retire its worker even while a partial
write blocks subsequent resizes; the input queue is neither copied nor drained
by the cancellation path. The existing worker remains the sole process owner.

Processes are launched from a typed executable plus an exact argument array.
Structured actions do not use shell command concatenation or implicit Enter.

Clipboard delivery stays in the application context owner. It captures route
and terminal identity before the OS read. The screen previews multiline text for
that pane. After confirmation, the context validates the owner again and queues
one bounded paste frame. Selection and scroll changes apply only to the accepting
context. See
[ADR 0042](adr/0042-route-bound-paste-transactions.md) for limits, pointer
ownership, rejection and the remaining native evidence requirements.

Each session owner manages:

- child identity and inherited context;
- ordered input and coalesced resize;
- bounded output delivery;
- cancellation and exit publication;
- descendant cleanup on close and shutdown; and
- joining owned readers, writers, and workers.

Unix process groups and Windows Job Objects or equivalent platform mechanisms
are used where applicable. Every ordinary and exact Windows ConPTY child is
created suspended, assigned to its session's kill-on-close Job Object, and only
then resumed. Window and application teardown first broadcast one idempotent
shutdown request to every active, background, split, pane-tab, and parked
session; only then may route destruction join workers. This keeps per-session
graceful deadlines concurrent instead of multiplying them by the number of
sessions. A failed optional feature must not interrupt the basic local shell
path. [ADR 0038](adr/0038-owned-pty-trees-and-broadcast-shutdown.md) owns this
lifecycle invariant.

## Renderer and snapshots

The private `renderer/ui_theme.rs` owner separates decorative card borders from
actionable focus outlines and owns shared palette, Hub and confirmation colours.
Theme text is contrast-corrected against all shared chrome surfaces with
headroom for byte quantization; terminal colours remain configuration-owned.
Palette trailing labels use the existing bounded font-measured fitter and retain
full action values. This adds no dependencies, I/O, workers, animation or state
owner. Existing modal geometry, input routing and vector-icon owners are retained.
Static tab/caption plates also live in `renderer/ui_theme.rs`: two bounded
rounded primitives per surface (a hairline edge and an opaque fill), with no
backdrop sampling, reflection layers or animation. Viewport
metrics remain the single owner of chrome drawing, hit testing and grid reservation.

The renderer consumes immutable, generation-labelled snapshots. Expensive
layout, search, image, font, or accessibility work is bounded and cancellable.
A result is published only if its route and generation are still current.
Feature-gated native visual readiness is published only after the matching
frame has presented; a control consumed after draw-data construction forces a
new frame rather than pairing new state with old or partially rendered pixels.
The CPU renderer's frame-skip identity includes the physical surface extent,
and its reusable-frame cache advances only after successful native
presentation. Therefore an unchanged terminal model still repaints newly
exposed pixels after a client resize, while a failed present remains eligible
for an identical retry.

Backend selection belongs to `rio-backend::config::renderer`, which resolves the
features compiled into its Sugarloaf dependency. On Linux, windows of the native
Vulkan backend share one `VkInstance`, destroyed with the last of them:
NVIDIA's Wayland driver clears process-wide state when any instance is
destroyed, which crashed the remaining windows. Native window transparency uses
that same decision: softbuffer's opaque RGB contract must not be advertised as
per-pixel desktop transparency. Windows WGPU first initializes DirectComposition
alone, avoiding unused WGL surfaces that change the HWND pixel format. If it is
unavailable, it tries the remaining requested backends once; explicit backend
choices remain authoritative. The Windows GUI reserves an 8 MiB main stack,
committed on demand, for Naga's recursive HLSL compilation of bundled shaders.
GPU source-over targets prefer premultiplied compositor
alpha and premultiplied clear colors; a surface without that alpha mode receives
an opaque clear. Surface creation and resize retain the same format/alpha policy.
Header contrast is resolved against the configured composite surface before
painting its retained RGBA value; opacity resets preserve RGB ownership.
Native window and renderer opacity share one clear-color decision. Glass clears
to zero only when AppKit supplies `NSGlassEffectView`; older macOS retains the
configured alpha while using the existing system-blur fallback.

Frames preserve terminal-cell geometry, grapheme widths, clipping, z-order,
cursor position, selection, scroll offsets, and modal composition. Renderer
state never becomes a competing terminal-state authority.

## Windows, tabs, panes, and focus

Top-level windows own global tabs. Workspaces own panes, and panes may own local
tabs. Focus is a stable route rather than an inferred screen coordinate.
Geometric navigation, pointer focus, divider resize, search, and selection
operate on the selected route only.

A program that enables focus reporting (DECSET 1004) receives `CSI I` when its
pane gains the keyboard and `CSI O` when it loses it, whether the window, tab,
pane or pane tab changed. Each window's context manager compares the focused
route with the last one it reported, before each window event and after each
event batch, so a new way to switch needs no report of its own.

Fresh splits use normal launch defaults. A clone copies only the documented
launch context and creates an independent session and PTY.

## Keyboard compatibility boundary

Automexia defaults remain authoritative. Compatibility profiles are explicit,
versioned, collision-tested, and layered before user overrides. Invalid
compilation preserves the previous complete binding registry, while native
shell control keys retain documented fallthrough.

Current source leaves bare Ctrl+R/Ctrl+D shell-owned in normal terminal input.
Both the typed registry and legacy fallback affect dispatch, and explicit user
bindings and modal ownership remain authoritative. Clone actions retain their
existing session owner and palette entry with directional Alt chords. The published
0.4.0 package predates this correction. See
[ADR 0041](adr/0041-shell-owned-history-and-eof-shortcuts.md).

The grouped palette retains one exhaustive action/category projection in its
private navigation module. Both keyboard and pointer activation use the same
application method; navigation rows cannot become terminal actions. No extension,
worker, persistence or dependency boundary is added. See
[ADR 0049](adr/0049-grouped-command-discovery-and-pane-shortcuts.md).

Pane removal sends shutdown and retires a lease without a worker join on the UI
thread. Router injects the single bounded worker registry into every launch.
One idle-blocking cleanup service retains all joins, with pre-launch capacity
reservation, bounded acknowledgements and a shared final shutdown budget.
Palette Back uses shared header draw/hit geometry; matching avoids per-candidate
query normalization and rendering filters only once. See
[ADR 0050](adr/0050-nonblocking-session-retirement.md).

Confirmed window closure dismisses native surfaces before route destruction or
service waits; explicit Quit retains one application shutdown owner. Native PTY
cleanup remains joined after dismissal. ConPTY's reader switches to bounded
discard-only draining once its consumer retires, so a full ring cannot block
native close. A live consumer receives its final buffered bytes before EOF.
Caller pipe copies are released after native child attachment; failed attachment
retains backend ownership and drain-before-close cleanup. Initialized process
attributes have one scoped owner. The VT worker parses its pending bytes before
native EOF even when a resize/frame holds the terminal lock; only that worker
waits, and child-exit verification remains independent of stream closure.

Current Windows/Linux/BSD right-pane defaults use Alt+J (clone) and
Alt+Shift+J (fresh), preserving Alt+E/R for shell and desktop ownership. Down
panes retain Alt+D / Alt+Shift+D in normal mode. Five shared discovery defaults
open customization, appearance, themes, profiles and recovery through existing
action owners, excluding Search, Vi and alternate screen.
Every palette action reconciles its label with effective bindings during
construction/reload, not input/render. Back shares a dedicated left-arrow vector
in its fixed header and row. See
[ADR 0051](adr/0051-mnemonic-pane-shortcuts-and-honest-discovery.md).

## Configuration transaction

Core `rio-vt::config::colors` owns fixed-size ASCII RGB/RGBA conversion for both
configuration deserialization and palette defaults. Borrowed helpers and defaults
share one stack decoder; the existing owned API delegates to it. Valid conversion
needs no regex compilation, heap buffer or retained cache. Inputs are inspected
within a nine-byte token ceiling, and invalid Unicode cannot reach byte-indexed
decoding. App branding and persistence remain separate owners. See
[ADR 0058](adr/0058-bounded-colour-setup.md).

Configuration is read with bounded size and parsing depth. A candidate is
validated completely before publication. Invalid reloads keep the
last-known-good configuration and return a redacted error.

The backend owns whole-batch environment parsing for configuration and child
launch. Global and platform batches are validated before candidate publication;
startup validates the effective batch before mutating process environment.
Package-owned shell integration trust is resolved after configured assignments.
Starter creation reuses the workspace's native `tempfile` staging primitive,
synchronizes complete bytes, and publishes without clobbering another creator.
The application owns CLI status and UI error presentation. Welcome input emits a
typed intent to one Router-owned bounded worker. Operation and weak route identity
prevent stale completion; the result precedes the renderer wake. Window closure
cancels publication and final shutdown retains timed-out cleanup ownership. See
[ADR 0070](adr/0070-validated-startup-configuration.md) for compatibility and limits.

Runtime appearance preferences are application-owned and layered over
hand-edited configuration. Writes use private permissions, temporary files,
flush, atomic replacement where supported, and bounded recovery. The VT parser,
renderer, PTY layer, and extensions do not own preference storage.
The shared private-file adapter owns transaction write-lock guards for settings,
actions, workspaces and connection records. Guards explicitly unlock before
closing the file so a concurrently spawned Unix child cannot retain a finished
transaction's advisory lock during the brief interval before executing its
program. Each store retains its existing fail-fast busy errors and publication
boundaries.

The same overlay owns bounded, single-chord catalog shortcut edits. Palette
recording is capability-free; the application validates the complete candidate
against classic and typed owners before a binding-only publication. One existing
writer persists the overlay and publishes revision-tagged completion before waking
the event loop. Reset removes an override rather than modifying the base config.
See [ADR 0054](adr/0054-palette-shortcut-editor.md) for conflict, recovery and
modal-input boundaries. This adds no worker, dependency or OS hotkey registration.

Migration from compatible predecessor configuration is explicit,
non-destructive, reversible, and never overwrites the source.

## Shell integration

`amx google` delegates to the existing application's one-shot Google CLI, not
the VT parser or an extension. The CLI exits before terminal startup; native
Windows URL opening shares the existing screen handler. Shells retain quoting
and history ownership, helpers retain name collisions, and no persistent alias
or background service is added. See [ADR 0062](adr/0062-explicit-google-search-command.md).

Supported shell integration is session-local and keeps the shell's own editor,
history, completion, quoting, and pipeline semantics authoritative. Prompt
metadata is bounded, route-scoped, and treated as untrusted.

Enhanced listings decorate interactive output without changing objects or bytes
sent through pipelines. Missing integration resources degrade to an ordinary
shell rather than blocking startup.

## Image protocol and quick-look boundaries

Sixel, Kitty, and iTerm2 image data is decoded with byte, pixel, dimension,
frame, and cache limits. Images are owned by terminal state and released when
cleared, evicted, or closed.

Local raster preview requires an explicit path already visible to the user. The
preview validates identity and file type, avoids following links, bounds decoded
dimensions, and rejects replacement or stale results before publication. It has
no remote-fetch authority.

## OpenSSH inventory and interoperability

Automexia can host the system OpenSSH client like any ordinary terminal.
Credential prompts, agents, host-key policy, configuration semantics, and
network behavior remain owned by OpenSSH and the operating system.

The public inventory path reads only explicitly reviewed local configuration
files within fixed limits. It extracts bounded public metadata, never credential
material, and preserves a last-known-good view on invalid or replaced input.
Opening or searching inventory performs no connection or authentication work.

## Capabilities

Sensitive operations require explicit, narrow capabilities. A capability binds
the caller, operation, scope, route or resource, generation, lifetime, and
revocation state. Unknown, stale, expired, widened, or mismatched requests fail
closed.

No optional package receives ambient terminal content, history, clipboard,
credentials, environment, filesystem, network, process, or PTY access by
default.

## Interactive performance invariants

The following paths must stay bounded and nonblocking:

- input dispatch;
- PTY read, write, and resize;
- VT parsing and terminal-state mutation;
- snapshot publication and renderer wake;
- focus and route changes; and
- startup of the basic local terminal.

Filesystem scans, persistence, network work, authentication, dependency loading,
and optional-component work run outside these paths. Queues, caches, images,
search results, history, and worker counts have enforced ceilings.

## Accessibility boundary

Renderer-neutral UI state defines role, name, value, state, relationships,
focus order, focus restoration, live announcements, and keyboard commands.
Native platform adapters translate that model without inventing product state.

Visible changes require layout/semantic tests, exact controlled raster evidence,
and native assistive-technology review for every platform claimed by a release.
High contrast, reduced motion, long/localized text, Unicode, IME, and high scale
are first-class cases.

## Persistence

Connection Library and managed receipts use the private application module
`connections/persistence_support.rs` for bounded in-memory serialization. The
stores retain their document limits, pretty-JSON formats, validation, errors and
recovery policy. Capacity requests are fallible and capped; memory-writer flush
does not imply file sync or crash durability. SSH metadata retains an
extension-local writer instead of depending on the application.

Every persisted format has one owner, a version, strict limits, private-data
rules, corruption behavior, recovery behavior, and uninstall policy. Writes do
not contain terminal output, command history, credentials, or machine-local
identifiers unless a documented user action explicitly requires and reviews the
data.

## Build artifact lifecycle

Build, test, fuzz, package, and release outputs use repository-owned bounded
directories. Cleanup verifies exact targets and never sweeps user work. Packages
carry the expected license notices, checksums, provenance, and platform signing
requirements.

## Repository enforcement boundary

Architecture and policy checks guard dependency direction, capability changes,
unsafe code, persistence owners, documentation integrity, confidential-data
leaks, and release evidence. Tests and checkers must fail closed when required
owners, limits, or evidence are removed or weakened.

A source test, cross-compile, or mocked platform result cannot replace native
runtime evidence. Documentation must distinguish implemented source, shipped
behavior, and external release prerequisites.

## Workspace dependency rules

`architecture/rules.toml` assigns every Cargo workspace member to one area:
foundation, engine, vendored, domain, adapters, embedding, app, test support or
tooling. Each area lists the areas its members may depend on, and a crate may
always depend on its own area. The engine and foundation areas depend on
nothing outside themselves, domain crates use only foundation crates, adapters
use domain and foundation crates, and nothing depends on the application.

`tools/ci/check_architecture.py` reads the Cargo manifests, without running
cargo, and fails the repository policy check when

- a workspace crate has no area, or an area lists a crate that does not exist;
- a normal, build or dev dependency, on any target, crosses areas the rules do
  not allow;
- the workspace dependency graph has a cycle;
- an engine crate names the product more often than the count recorded in the
  rules file;
- `Cargo.lock` holds more crates in several versions than the count recorded
  there. `cargo tree --duplicates` shows what brought a second version.

A version that more than one crate asks for belongs in
`[workspace.dependencies]` in the root manifest, and members inherit it.

Dependencies that break the rules today are listed as exceptions with the
cleanup step that removes each one. The list can only shrink, because an
exception that no longer matches a denied dependency also fails the check.
A new crate must be added to an area in the same pull request, and a new
cross-area dependency needs either a different design or an explicit,
reviewed exception. `python3 tools/ci/check_architecture.py --report` prints
the current graph by area.

## Current maintenance ownership

The existing Rust terminal/session, VT, renderer, platform and capability
boundaries remain authoritative. Fundamental input, PTY, reflow, focus and
rendering behavior belongs to core owners. Optional decoding and file
validation use the existing image owners, not the parser or paint hot path.

[Terminal maintenance status](TERMINAL-MAINTENANCE-REQUIREMENTS.md) and
[terminal interaction status](TERMINAL-INTERACTION-REQUIREMENTS.md) identify
existing source owners and known limitations. They are not implementation
plans or evidence that every native scenario has passed.

Dependencies, capabilities, persistence schemas, protocols and threading
boundaries remain subject to the existing ADR and architecture checks.

## Public architecture boundary

This page is not a complete inventory of private research or future products.
Detailed unreleased workflows, integrations, algorithms, schemas, commercial
packaging, and delivery plans must not be added to the public documentation
tree. See [Private documentation policy](PRIVATE-DOCUMENTATION-POLICY.md).

## Assurance evidence anchor compatibility

These headings preserve source-owned feature-matrix references after the
public documentation consolidation. They do not expand shipped behavior,
reintroduce private plans, or replace the current status stated above.

### Command Productivity Boundary

This compatibility anchor retains traceability to the current public
source, test, and evidence owner. Detailed future or commercial planning
remains private, and unavailable native evidence remains an explicit gate.

### Cp32 Static Devops Pack Boundary

This compatibility anchor retains traceability to the current public
source, test, and evidence owner. Detailed future or commercial planning
remains private, and unavailable native evidence remains an explicit gate.

### Cp33 Native Import And Trusted Workspace Boundary

This compatibility anchor retains traceability to the current public
source, test, and evidence owner. Detailed future or commercial planning
remains private, and unavailable native evidence remains an explicit gate.

### M10 Google Cloud Adapter Source Boundary

This compatibility anchor retains traceability to the current public
source, test, and evidence owner. Detailed future or commercial planning
remains private, and unavailable native evidence remains an explicit gate.

### M11 Kubernetes And Openshift Source Boundary

This compatibility anchor retains traceability to the current public
source, test, and evidence owner. Detailed future or commercial planning
remains private, and unavailable native evidence remains an explicit gate.

### M12 Teleport Organization Identity Source Boundary

This compatibility anchor retains traceability to the current public
source, test, and evidence owner. Detailed future or commercial planning
remains private, and unavailable native evidence remains an explicit gate.

### M13 Provider Aware Quick Actions Boundary

This compatibility anchor retains traceability to the current public
source, test, and evidence owner. Detailed future or commercial planning
remains private, and unavailable native evidence remains an explicit gate.

### M3 M4 Reviewed Openssh Route And Trust Boundary

This compatibility anchor retains traceability to the current public
source, test, and evidence owner. Detailed future or commercial planning
remains private, and unavailable native evidence remains an explicit gate.

### M5 Reviewed Openssh Tunnel And Native Evidence Boundary

This compatibility anchor retains traceability to the current public
source, test, and evidence owner. Detailed future or commercial planning
remains private, and unavailable native evidence remains an explicit gate.

### M6 Typed Automation And Declarative Workspace Boundary

This compatibility anchor retains traceability to the current public
source, test, and evidence owner. Detailed future or commercial planning
remains private, and unavailable native evidence remains an explicit gate.

### M7 Provider Neutral Authentication Capsule Boundary

This compatibility anchor retains traceability to the current public
source, test, and evidence owner. Detailed future or commercial planning
remains private, and unavailable native evidence remains an explicit gate.

### M8 Aws Adapter Source Boundary

This compatibility anchor retains traceability to the current public
source, test, and evidence owner. Detailed future or commercial planning
remains private, and unavailable native evidence remains an explicit gate.

### M9 Azure Adapter Source Boundary

This compatibility anchor retains traceability to the current public
source, test, and evidence owner. Detailed future or commercial planning
remains private, and unavailable native evidence remains an explicit gate.

## Command-productivity source boundaries

Quick Action scoring stays in the existing capability-free
`automexia-command-productivity::actions` model. It streams Unicode scalars rather
than materializing byte-offset tables; string-level lowercase, exact scores,
scope precedence and result limits remain unchanged. No retained cache, process,
thread, provider authority or new extension is added. Independent public-search
and maximum-input allocation oracles live in `tests/quick_action_activation.rs`
under that crate; the existing Quick Action benchmark checks scores and identities.

CP3.1 persists only reviewed opt-in aliases under the command-productivity
owner. CP3.2 adds static reviewed DevOps-pack candidates without activation or
provider authority. CP3.3 keeps native inventory and trusted workspace parsing
in capability-separated adapters; the pure compiler receives validated typed
records only. See [DEVOPS-ALIASES.md](DEVOPS-ALIASES.md).

## Session-launch source boundary

Focused table output follows [ADR 0060](adr/0060-focused-core-table-output.md):
the capability-free UI model recognizes bounded grid text, VT remains the only
terminal owner, and the application owns the route-scoped read-only snapshot,
input containment and drawing. It does not invoke provider extensions or mutate
normal scrollback. [ADR 0078](adr/0078-inline-header-table-presentation.md)
extends that model with conservative inline header-table recognition, bounded
cell wrapping and source-preserving pointer projection. Its extra display space
shares the existing pane row projection with command information. Sugarloaf
clips the emitted glyph quads before every backend consumes them; shared borders
remain geometry rather than terminal characters. Native program modes retain
ordinary VT presentation. The [guide](user-guide/table-output.md) describes limits.

D0 follows ADR 0012: the terminal owns the local session and PTY while system
OpenSSH owns networking, authentication, credentials, host trust, and proxy
behavior. Optional discovery or review cannot become a second launch owner.

## Update verification boundary

`automexia-update` owns the rules for in-app updates and performs no network, file,
process, clock or terminal I/O. A release exists to the product only after the
signature over `SHA256SUMS` verifies against a pinned key, the signed comment
names the version and source commit, the key may sign that version, and the
manifest agrees with both. Only strictly newer releases are updates.

`automexia-update-helper` is a separate process and the only owner of update
network access. It talks HTTPS to GitHub, checks certificates through the
operating system, checks every redirect before following it, bounds each answer
and the time it takes, and prints one versioned JSON report with no
server-supplied text. The terminal does not link the HTTP or TLS libraries. Every
package ships the helper beside the application, and only
`automexia update check` starts it. It gets 60 seconds and 4 KiB of output; a
report from another version is refused.

A check writes nothing. `automexia update install` runs the helper twice:
`stage` downloads one package and keeps it only if it has the signed size and
checksum, and `apply` verifies it again. For a portable installation it tries the
new program and replaces the installation's own files, behind a journal that
`rollback` and recovery read. For a Windows installer installation it starts a
copy of itself from a private folder, which holds the verified package open and
runs Windows Installer. For a DEB or RPM installation it has `pkexec` run the
packaged helper with administrator rights, which verifies a copy only an
administrator can change before the system's package tool installs it. The helper does not open the staging folder itself: the executable lends it
storage built on the terminal's private file adapter (`update_staging.rs`), so
links and permissions there are handled in one place. For a macOS application it
copies the bundle out of the mounted image into a hidden folder beside the
installed one and swaps the two, keeping the old one for `rollback`. See [ADR 0114](adr/0114-in-app-updates.md) and the
[updates guide](UPDATES.md).

## Untrusted text ownership

`automexia-text` holds the one rule for characters that text from outside
Automexia may not contain: controls, line and paragraph separators,
bidirectional marks, embeddings, overrides and isolates, zero-width and
invisible format characters, and the byte-order mark. A caller rejects, drops
or replaces such a character and does not define its own set.

There are two named relaxations:

- tabs and line feeds are kept for text that is laid out in lines;
- the zero-width joiner and non-joiner are kept for file paths and for text that
  is only shown to a person, because emoji and Persian and Indic words need
  them. Names, identities and commands do not keep them.

A caller that must also keep carriage returns says so where it calls the rule.

The vendored engine crates (`rio-vt`, `rio-backend`) keep their own filters,
because the engine does not depend on Automexia crates.

## SSH integration ownership

`automexia-ssh-integration` owns pure invocation, effective-config, bundled shell
and advisory metadata contracts. Read-only planning stays separate from the
explicit application-owned `+ssh` command. The latter reuses the tool/process
owner, inherited PTY and system OpenSSH; the managed launch gate stays disabled.
Each shell has one canonical resource. The VT owns bounded nested metadata
scopes and checks a locally retained random preimage before scope return. The
renderer projects remote display facts without invoking local providers or
promoting remote paths into local launch/clone authority. See
[ADR 0086](adr/0086-nonexecuting-ssh-planning-boundary.md).

Optional session-only helper upload keeps this boundary: pure versioned
request/upload contracts stay in the SSH crate; artifact IO and OpenSSH effects
stay in the application adapter. The `automexia-ssh-helper` binary reuses the
existing CLI process owner and passive `automexia-devops` detector. One bounded
scanner receives only the latest complete public snapshot. The zero-dependency
`automexia-terminal-protocol` crate owns the bounded revision codec shared by
the SSH contract and VT. VT scope state retains the accepted maximum and
revocation boundary across nested sessions and coalesced renders; the renderer
consumes that admission result. Terminal engines acquire no connectivity,
provider or process dependency. Shell hooks submit context through bounded local IPC;
they do not perform discovery or introduce a second PTY or SSH transport.

## Strict JSON ownership

`automexia-strict-json` is the one decoder for JSON that crosses a trust or
persistence boundary. It reads the whole document first and rejects duplicate
object member names at every depth, trailing data and non-finite numbers, then
applies optional bounds on source size, nesting depth and string length, and
only then converts to the caller's type. It owns no file, process, network or
environment access. The ecosystem crate fixes the manifest depth and string
bounds on top of it, and the connectivity crate re-exports the unbounded form
for connection records and provider adapters. A new strict decoder is not
written beside it.

## Color picker ownership

`automexia-ui-model::color` is the renderer-independent color model: parsing of
typed and pasted colors, HSV and HSL conversions that round-trip every byte
value, contrast over a surface, shades and spoken names. It performs no I/O and
holds no state. In the application, `settings_color_picker/` owns the picker's
state, layout, drawing and input. `settings_text_editor.rs` owns the plain text
dialog, which shares the modal card and the single modal editor, so every modal
guard covers both.

`settings_color_picker/` splits along those lines. `layout.rs` sizes one card
into two columns, one column or a compact fallback, and returns the controls in
their Tab order; pointer hit testing, keyboard focus, accessibility nodes and
drawing all read that one list. `value.rs` keeps the draft color, its picker
position and the field text consistent. `input.rs` handles keys, pointer drags
and paste. `draw.rs` only paints. The host supplies saved colors, recent colors
and the terminal palette before each frame, and collects intents afterwards:
save or forget a color, remember an applied one, and copy text. Preferences own
both color lists.

The live preview keeps the same direction. The editor only describes its draft
(`ColorPreview`); `application/color_preview.rs` turns it into the preferences
Apply would save, resolves them into a configuration for the one window that
shows the editor, and hands the resolved colors back for the editor's sample
(`settings_color_picker/sample.rs`). It runs before a redraw, so a drag costs at
most one resolve per frame. It applies appearance only: shell, keyboard and
extension settings are not republished, and no file is read or written. A tab
color preview sits beside the tab's saved color and is never serialized into a
recovery snapshot.
