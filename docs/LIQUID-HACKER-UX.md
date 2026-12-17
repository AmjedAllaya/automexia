# Liquid Hacker terminal experience

Liquid Hacker is Automexia's public visual language for the free terminal:
compact, readable, keyboard-first, and quiet enough to keep shell content
primary.

## Principles

- Terminal cells and the active prompt remain the visual priority.
- One pane has a clear active outline.
- Tabs, pane-local tabs, scrollbars, and passive status avoid covering PTY rows.
- One accent, taken from the active theme, marks focus, selection and the active
  tab. Status colors are redundant with text, shape and state; color alone never
  carries meaning.
- Chrome is flat: layered neutral surfaces and hairline edges, without glows,
  gradients or decorative highlights.
- Motion is brief, non-repeating, and removable with reduced motion.
- Narrow layouts hide or compact secondary chrome before shrinking the terminal
  below a usable size.

## Layout contract

### Shared chrome hierarchy

Current source distinguishes a quiet decorative border from the brighter focus
outline. Graphite card, inset and raised surfaces share readable cool text.
The palette uses one accent selection rail with a raised fill rather than both a
bright enclosure and a rail; its existing coloured vector icons remain intact.
Keycaps have quiet filled shapes, 11-pixel labels and bounded visual fitting.
The complete shortcut remains in the action model. Connection Hub body and
button labels use regular weight; headings retain emphasis. Quit confirmation
shares neutral surfaces while preserving its danger colours and explicit action.

This is application chrome, not a replacement for configured terminal fonts,
ANSI colours, user tab colours, grid spacing or shell output. Native title-bar
controls, hit targets, shortcuts and reduced-motion settings are unchanged.
No configuration migration is required.

The design review drew on the separation of GUI and terminal behavior in
[Ghostty](https://ghostty.org/docs/about), explicit active/inactive styling in
[WezTerm](https://wezterm.org/config/appearance.html), and user appearance control
in [Windows Terminal](https://learn.microsoft.com/en-us/windows/terminal/customize-settings/appearance).
Automexia uses its own tokens and icons, not their assets or colour schemes.

Tests independently verify 4.5:1 text contrast after byte quantization on shared
surfaces and 3:1 meaningful focus contrast, following
[W3C text contrast](https://www.w3.org/WAI/WCAG22/Understanding/contrast-minimum.html)
and [non-text contrast](https://www.w3.org/WAI/WCAG22/Understanding/non-text-contrast.html).
The controlled colour strip and real-font specimen are not native app captures.
Native CPU/GPU frames and screen-reader assessments remain separate evidence.

### Flat layered surfaces

The existing dark layout keeps its colored icons and terminal-first hierarchy.
Comfortable chrome uses a 44-pixel header, 7-pixel gaps between tab plates and
42-pixel action slots; compact and minimum windows retain density-specific
reservations. Drawing, pointer targets and terminal grid reservation share the
same viewport metrics. A tab or caption plate is one hairline edge and one opaque
fill, rendered with two bounded ordinary primitives. The active tab is a raised
plate marked by a two-pixel accent rule along its base; inactive tabs sit on the
surface tone. The finish is static and requires no backdrop capture, blur pass,
gradient, reflection or idle animation. Modal backplates remain opaque.

The single-pane footer uses a quiet dividing line; an active split pane retains
its brighter boundary. Footer values have wider spacing and shorter separators.
Default table rules use neutral blue-grey instead of focus cyan. Explicit table
colors/opacity, tag shapes, output/status colors, fonts and ANSI content remain
configuration-owned. There is no preference migration.

Controlled tests cover finite/tiny geometry, the absence of reflection layers on
caption plates, state/scale hit targets and explicit table colors. Native Windows
CPU/WGPU rendering is checked separately; other compositor and assistive-technology
combinations require their own evidence.

### Type and radius

Chrome labels use five steps in the configured font: 11 pixels for captions,
12 for field labels, 13.5 for body rows, 15 for input text and section titles,
and 17 for dialog headings. Cards use a 12-pixel radius, popovers 10, controls 8
and keycaps 5. Bold marks titles and the active item only. Uppercase is limited
to short status words and pane scope labels.

### Grid and interaction

Terminal content owns the available grid. Chrome uses bounded geometry, never
overlaps PTY rows, clips inside the viewport, and keeps focus, hit targets,
selection, scrollback, overlays, and resize handles route-local. Tiny through
high-resolution layouts preserve a usable terminal before optional decoration.

## Windows, tabs, and panes

Global tabs belong to a window. Pane-local tabs belong to a pane and own
independent PTYs. Splits preserve clear boundaries, focus, and resize handles.
Fresh and cloned sessions remain visibly and behaviorally distinct.

## Prompt and command output

### Per-pane operational context

Supported shell integration may show bounded pane-scoped path, Git, status, and
duration metadata. It never reconstructs a command from rendered cells or
changes the shell's input.

Completed output can use restrained spacing, tint, rule, timestamp, or status
cues, but terminal text remains unchanged and selectable. Silent commands do not
create invented output regions.

## Search and overlays

Search, command palette, diagnostics, compatibility inspection, appearance
controls, image preview, and quit confirmation are explicit overlays. They own
input while open, stay within the viewport, restore focus when closed, and keep
terminal content visible where safe.

## Selection, clipboard, and mouse

### Keyboard selection

Keyboard and pointer selection agree on terminal cells and grapheme boundaries.
Copy is explicit. Paste never adds Enter. Mouse-reporting applications keep
their documented ownership, and left click never becomes an implicit paste.

## Images

Inline protocol images move and clip with their terminal state. Local preview
uses a bounded card with filename, dimensions, and size text. Images never carry
the only required meaning.

## Accessibility

All public surfaces support keyboard operation, visible focus, semantic names
and states, high contrast, reduced motion, long text, Unicode/IME, and high
scale. Native screen-reader evidence remains platform-specific.

## Privacy

Public chrome and diagnostics avoid terminal history, credentials, private
paths, account data, and hidden environment values. Errors are actionable but
redacted.

Unreleased product surfaces and commercial visual systems are private.
