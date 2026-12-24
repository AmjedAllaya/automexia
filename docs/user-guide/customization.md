# Configuration and customization

Automexia works without a configuration file. Change only the settings you need.

## Choose the right kind of customization

| Need | Best approach |
|---|---|
| Different directory for one launch | `automexia --working-dir <PATH>` |
| Different shell/program for one launch | `automexia ... -e <PROGRAM> [ARGS...]` |
| Permanent declarative terminal preference | `config.toml` |
| Font size, appearance, shortcuts or supported customization choices changed in the running UI | Saved automatically for the next launch |
| Turn table formatting, output highlighting or timestamps on or off | Open the feature page under **Customizations → Workflow & Output** |
| Turn an installed extension feature on or off | Open its feature page under **Customizations → Workflow & Output** |
| Show, hide or style information tags | Open **Information tags** under **Customizations → Workflow & Output** |
| Change command backgrounds or log colors | Open **Terminal output colors** under **Customizations → Workflow & Output** |
| Change Kubernetes status colors | Open **Kubernetes status colors** under **Customizations → Workflow & Output** |
| Different preferences by platform | Platform-specific config override tables |
| Temporary diagnostic logging | `--enable-log-file` or log environment override |
| Frequent UI action on another key | Double-click its palette badge or select it and press F2; use `[bindings]` for advanced mappings |
| Occasional UI action | Command palette instead of adding a binding |
| Different project launcher | Desktop/script launcher with CLI options rather than global config |

Keep one-off project settings in launchers instead of global configuration.

See [Customize a shortcut](shortcuts.md#customize-a-shortcut-in-the-palette) for
recording, conflict checks, Save/Reset, persistence and recovery. UI shortcuts use
the same private preference store as font size and appearance, without rewriting
your declarative configuration. Advanced bindings remain configuration-owned.

## Choose a customization section

Open the command palette, choose **Customizations**, then choose a section:

- **Terminal Appearance** contains Header & Tabs, Footer, Panes & Borders,
  Background & Spacing, Theme, Window controls and Fonts.
- **Workflow & Output** contains information tags, output and Kubernetes colors,
  inline tables, command timestamps, profiles and installed extension controls.

Theme, Window controls and Fonts appear only in Terminal Appearance. Existing
shortcuts for opening Customizations still open Workflow & Output. Select either
palette action and press **F2** to assign your preferred shortcut.

In **Terminal Appearance → Footer**, **Show Footer** switches the entire footer
on or off and returns its space to terminal content. Its remaining controls hide
while off; their values remain available when you turn it back on. Choose height,
horizontal padding, text size and weight, background/opacity, text colors and
border color/width. Choose which status items appear: clock, grid dimensions,
encoding, line ending, pane position, local tab position, session indicators,
selection and history state. Items still adapt to available width and context;
for example, pane position appears only when there are multiple panes. Very short
panes suppress the footer to preserve usable terminal space. It remains read-only.

**Header & Tabs** controls header/background opacity and border, active/inactive
tab colors, title colors and size, tab corner radius, spacing and maximum width.
**Panes & Borders** controls pane padding/margins, row/column gaps, divider color
and width, and inactive-pane intensity. **Background & Spacing** controls window
opacity, transparent application cell backgrounds, system blur, four outer
padding edges and the space between commands. Window opacity is **100% by default**: 100% is opaque, while lower
values reveal the desktop without fading terminal text. Header/footer opacity
controls affect only their own surfaces; resetting opacity retains their chosen
RGB color. Native transparency and blur depend on the system compositor. The CPU
renderer keeps an opaque window and explains this limitation beside transparency
controls; saved opacity and blur choices remain available when using the GPU.
Global font family and terminal foreground/background colors remain in **Fonts**;
Theme supplies inherited colors. Explicit surface choices override those colors.
Text contrast guards keep header/footer labels legible over chosen surfaces.

Changes preview on the live terminal behind the settings panel and save through
the existing preference store. Color fields share one color editor with saved and
recent colors. Use Tab and arrows to focus controls, Enter to edit, and Esc,
Backspace or Alt+Left to go back. Resetting an individual control inherits its
configured value; section reset saves inherited values for that section only.
No appearance control changes shell commands, authentication or terminal history.

## Understand what controls the appearance

Fonts and line height control text density; themes control colors; window and
navigation settings control the surrounding terminal chrome. Cursor settings
control the insertion indicator. Start with a readable font and a solid
background, then adjust one of these groups at a time. Check both a narrow split
and a full-size pane before keeping a change.

The [visual language](../LIQUID-HACKER-UX.md) explains the existing hierarchy:
terminal content first, a clear active pane, restrained accents and compact
supporting controls. Appearance controls do not rewrite retained output or grant
execution authority. Platform-specific effects and unsupported settings must not be
assumed available merely because a theme looks similar on another system.

Application dialogs follow the selected palette's light/dark character with
opaque surfaces and brighter focus cues. The palette, Connection Hub and quit confirmation use quieter borders and
clearer label hierarchy; palette shortcut badges are visually shortened when
space is limited. This does not change a binding or your terminal font, ANSI
colours, tab colour, line height or saved settings. No reset or migration is needed.

The terminal stays visible and continues updating around every dialog. Settings,
customization pages and the theme gallery keep their panels opaque for readability,
without covering or dimming the rest of the window. Runtime appearance changes
preview immediately in the visible terminal. Keyboard and pointer input still
belong to the open dialog; close it to interact with the terminal again.

Menus and dialogs take their colors from the active theme, including how strong
their shadow is: light themes get a much softer one. The shell prompt, the
colored folder listing and PowerShell's typing colors use the theme's ANSI
palette instead of fixed RGB values, so they change with the theme and stay
readable on light backgrounds. To recolor one of them, change the matching ANSI
color in your theme. An `EZA_COLORS` value you set yourself still takes
priority.

Controls appear only while their options can affect the result. Turning a feature
off hides its dependent controls and preview editing targets. Turn it back on to
restore them with their saved values and value sources unchanged. The enabling
switch remains reachable. Search, keyboard focus and accessibility follow the
visible controls; hiding a control also closes an unfinished editor for it.

## 1. Create a starter config

Run:

```text
automexia --write-config
```

This creates a starter at the platform configuration root without overwriting an existing file.

Default roots:

| Platform | Root |
|---|---|
| Windows | `%LOCALAPPDATA%\Automexia\Terminal` |
| macOS | `~/Library/Application Support/io.github.AmjedAllaya.AutomexiaTerminal` |
| Linux | `$XDG_CONFIG_HOME/automexia` or `~/.config/automexia` |

The root can contain `config.toml`, `themes/`, `extensions/`, `logs/`, and the
application-owned `state/` directory.

## 2. Open the config from Automexia

Use:

- Windows: `Ctrl+,`
- Linux/BSD: `Ctrl+Shift+,`
- macOS: `Cmd+,`

These shortcuts retain the external configuration editor. The palette calls it
**Edit Configuration File**. By default the reference defines Notepad on Windows
and `vi` on Unix unless you override `[editor]`.

To change supported feature switches inside Automexia, open **Customizations
→ Workflow & Output**, or press **Ctrl+Shift+S** (**Cmd+Shift+S** on macOS). The
shortcut opens the same feature list. It shows separate pages for Information tags,
Terminal output colors, Kubernetes status colors, Inline tables, Command timestamps, Profiles,
and features of installed extensions. The **Information tags** page keeps shared
controls such as visibility, format, shape and spacing. Click a tag in the
sample or its button in the list below. Its enabled state, text,
icon, position and appearance controls open in the left half of the same sheet.
The tag's own color and its inherited role color are separate controls. Use
the tag list to select disabled tags too. **On** and **Off** describe each tag's
visibility setting. Turning **DevOps detection** off hides its tags in the preview,
tag list and terminal, including custom tags using DevOps sources. OS, Git, user
and independent custom-text tags remain. Turning it on restores your saved tag
choices; real terminal tags still require detected context. Uninstalling the
DevOps extension also removes its Git tag, preview samples, tag editors and
context-source choices, even if discovery was On. Pending discovery is cancelled;
old results cannot return after reinstall. OS/user tags, independent custom text
and core output coloring remain available. Saved tag styles and layouts are
retained for reinstall; extension feature switches return to their defaults after
a confirmed uninstall. Turning only Git off keeps an **Off · Git** entry; open
it to turn Git back on. Its inactive styling controls stay hidden. **E** or the preview's **Edit** button enables stable selection through
the same list, including **Add custom tag**. **Terminal output colors** controls
ordinary command backgrounds and the separate **Highlight recognized output** switch.
Recognized output includes plain command diagnostics such as Bash/Fish
command-not-found messages and kubectl server errors. These follow the general
error color, independently of the Kubernetes status switch.
Plain paths (`pwd`), Kubernetes "No resources found" notices, and clean shell-exit
messages use **Information**. Edit that preview row to choose its text colour,
background and opacity. The style and switch also apply to already visible output;
commands need not run again. Explicit application colours remain unchanged, and
unrecognized prose stays neutral.
**Kubernetes status colors** controls Kubernetes readiness and status colors
independently. Recognized tables include pods, deployments, StatefulSets,
ReplicaSets, DaemonSets, jobs, CronJobs, nodes, volumes, namespaces, services,
events, autoscalers, certificates and API services. Colors follow status fields
through wrapping; resource names do not decide health. Unknown states stay
neutral, and resources without health evidence are informational. Custom output
needs recognizable headers, resource prefixes or condition fields; arbitrary
JSON/YAML and custom-resource semantics are not inferred.
**Inline tables** has separate controls for border style (solid, dashed, dotted,
double or none), thickness, outer frame and row/column/header separators.
**Long values** chooses to show every value in full (the default), wrap between
any two characters, or keep one clipped line per row, and **Value colors** turns the
per-value colors on or off; copying and selecting always use the original text.
See [table output](table-output.md). Soft alternating rows are the default; choose
**Alternating backgrounds → None** to get hairlines between rows instead, or
select alternating columns or a checkerboard. Header, cell and
alternate text/background colors are independent; border and background opacity
can be adjusted from 0% to 100%. Wrapped cells keep the same stripe. These
controls update the file-table sample immediately. Source ANSI colors, selections
and enabled Kubernetes status colors keep priority in actual terminal output.
Automatic header and stripe backgrounds use subtle theme tints. Inherited text
adapts for contrast against the final cell background; explicitly chosen text
colors and source ANSI/status colors keep their existing precedence. Table text
uses the terminal font baseline, preserving descenders beside dense borders.
Turning inline tables off keeps your choices for when you enable them again.
The toggle also updates recognized output already on screen. Numeric tables with
an empty corner, such as `free -h` and some `lsblk` output, are supported across
platforms. Ordinary prose and unlabelled lists keep their original layout.

**Window controls** offers Soft, Glass, Outline and Circles for the title-bar
buttons. Under **Choose a style**, click a card or press **E**, move with the arrow
keys, and press **Enter**. The current style has a full-card highlight and a
checkmark; keyboard focus has a separate outline. The **Button style** setting
also remains available for keyboard selection.

The separate **Live preview** section shows the selected style in normal, hover,
pressed/restore and inactive states. These examples update with your edits;
they are not additional styles or working window buttons. Compact layouts retain
the style setting and fit as many state examples as space permits.

Use **Button size** for Compact, Standard, or Large buttons and **Button spacing**
for a Tight, Balanced, or Airy gap at that size. If you saved a size or spacing
choice, choose **Use config.toml for size** or **Use config.toml for spacing**
to clear that field's override for the current style. That field then follows
`config.toml`, including later edits when the file reloads.

Each style remembers its size, spacing, icon size and weight, colors, background
and border opacity, hover tint and inactive intensity. Soft, Glass and Outline
also offer corner roundness. Colors follow
the theme until edited, with readable icon contrast on custom fills. Reset default
resets and saves all four profiles; Restore saved can undo the last reset.
These options apply to Automexia's title bar, which is the default on Windows,
Linux and macOS. A configuration that explicitly selects native decorations
(`Enabled` or `Transparent`) leaves system buttons under operating-system
control. Changing decoration mode requires opening a new window; colors, heights
and other appearance edits still update live.

**Command timestamps** offers separate date and time formats, 12/24-hour clocks,
precision, weekday and time-zone labels. Choose where the date, time and result
appear independently: left/right of the tags, or above/below them. Change their
order and separators when they share a position. Status, duration and exit-code
visibility are separate choices, with automatic or fixed duration formats.
A failed command also names its exit code beside the failure symbol, for example
`×  exit 127`; turn **Exit code on failure** off for the symbol alone, or **Exit
code** on to see the code of every command.
Text size, bold, individual colors and a label background with opacity update the
live sample. **Use status colors** follows success/failure accents unless an
individual color overrides it. These settings do not alter output highlighting.
Turning **Show date and time** off keeps your choices and leaves the result controls
active. Reset and Restore saved require confirmation, as on the other pages.
Choosing **Hidden** for date or time hides its formatting, position and color
controls. Named-month dates do not offer a numeric separator. Order and joining
separators appear only when visible parts share a position. Duration formatting
appears only while duration is shown.

Each page keeps shared switches in the list; enabled features also show their
styles and interactive preview controls. The preview opens the selected sample's
colors, showing only the foreground or background controls used by its style. Disabling either feature
keeps its saved colors. Command backgrounds preserve ANSI text, explicit source
backgrounds and selections, and tint ordinary table data without changing headers
or borders. Kubernetes rows always keep their separate color ownership; recognized
logs use their own colors while log highlighting is on. Blank rows are not tinted.
When preview editing is available, the footer shows **E: edit preview**, including after saving and inside an
element's controls. Cyan keys distinguish shortcuts from actions; the compact
preview header turns green while editing. Press **E** outside a text
field or click **Edit** to select preview elements. **Tab / Shift+Tab**
cycles only those elements and wraps at either end; arrows, Home, End, PageUp
and PageDown also move selection. **Enter / Space** opens the selected element's
controls and leaves preview selection mode. From those controls, **E** returns
to preview selection with the same element selected; **Esc** returns to the
shared feature controls. **Done**, **Esc** or **Alt+Left** in preview selection leaves
that mode and focuses Edit. Search and value editors keep typed letters,
including E; Escape first cancels a draft or IME composition. Clicking another
control transfers focus out of preview selection. The mouse wheel scrolls the
sample in a short pane. Escape or Alt+Left returns from shared feature controls
to the feature list; Escape from the list closes the sheet. These routes use the
same saved preferences. Each feature page shows a
live sample beside its
controls on a wide window, or beneath them in a narrow one. The sample updates
when a choice is applied without closing the sheet; its fictional text never
runs an extension or queries a provider. In a feature page,
outside preview selection, Tab moves between search, the list, Edit,
Reset default, Restore saved when available, and Close; up/down selects a control,
left/right adjusts a number or choice, and Space changes a boolean. For a number,
press Enter or click its center value to type or paste the value directly. Enter
applies a valid value, Tab applies it and moves focus, and Escape cancels the
draft. The minus and plus buttons remain available. Values outside the control's
range or step cannot be applied. Select a color row in an item editor to open
the shared **Choose a color** editor, also used by themes, profiles, extension
color settings and tab accents.

The editor shows a color area (saturation across, brightness up), a hue slider,
an opacity slider where the setting supports opacity, and a preview that puts the
current color next to the new one. Click or drag on the area and sliders; a drag
keeps following the pointer outside the control, and clicking the current half of
the preview goes back to it. Settings that paint text or backgrounds also show a
contrast line, such as **Text contrast 7.2:1**, with its WCAG level.

While you edit, the window behind the editor shows the new color, and on screens
with room a **Preview** sample shows it where it is used: terminal text and the
palette, header, tabs and footer, window buttons, tables, timestamps, command
results or tags. A tab color previews on that tab. The preview is never saved:
**Cancel**, **Escape**, closing settings and closing the window all bring back
what you had, and nothing is written until you choose **Apply**. The label beside
the title says where the color comes from: **Following theme**, **From
config.toml**, **From profile** or **Custom color**, and **Preview, not saved**
while your draft differs.

The value field starts selected, so you can type or paste right away. **HEX**,
**RGB** and **HSL** change only how the value is written, never the color. A
second click places the caret. The copy button, or Ctrl+C (Cmd+C on macOS) with
no selection, copies the whole color in the shown notation. Paste also accepts
`#RGB`, hex without `#`, `rgb()`, `rgba()`, `hsl()` and `hsla()` with
surrounding spaces, from any control; a paste it cannot read leaves the color
unchanged and says so.

Four rows of swatches sit below:

- **Shades** of the current color, from light to dark.
- **Theme**, the 16 terminal colors in use.
- **Saved**, colors you chose to keep, up to 16. The save button or **S** (**F3**
  anywhere) adds or removes the current color; **Delete** removes a focused saved
  color. Nothing is saved automatically.
- **Recent**, the last 16 colors you applied.

An opaque swatch keeps the current opacity; a saved translucent color brings its
own. Settings without opacity hide translucent saved and recent colors. Pointing
at a swatch or focusing it shows its name and hex value.

**Pick from terminal** (**I** outside the value field, or the crosshair beside
the copy button in narrow windows) hides the editor so you can click a character
in the terminal and take its color. A click where there is no character takes the
cell's background. You can scroll first; **Escape** or a right-click goes back
without a change. The draft keeps its opacity, and nothing is saved until you
choose **Apply**. It reads the colors Automexia itself draws, so it needs no
screen capture permission and it cannot sample other applications, images or the
window frame.

Tab and Shift+Tab visit the color area, sliders, current-color preview,
notation, value field, copy button, swatches and buttons. Arrows adjust the area
and sliders in small steps, Shift+Arrow in larger ones, and Page Up/Down and
Home/End jump. Arrows also move within the swatches, and Down from the value
field enters them. **Enter** or Space on a swatch chooses it and focuses
**Apply** without saving it. Elsewhere **Enter** applies and **Escape** cancels
from any control; outside the value field **A** also applies, **R** requests
Reset and **I** picks from the terminal. Applying a color you did not change writes nothing, so an inherited color
stays inherited. Switching to another window keeps the editor and its draft.
Typing and IME input change the value only while the value field has focus.

In short or narrow windows the swatch rows wrap, then rows and the color area give
way so that the value field and buttons stay reachable.

Right-click a tab, or run **Set Tab Color** from the command palette
(`Ctrl+Shift+F11`, `Cmd+Shift+F11` on macOS), to open its menu. Click one of the
eight colors, or press **Alt** (**Cmd** on macOS) with its number, to color the
tab at once; **0** and the crossed circle go back to the theme. A ring marks the
color the tab has now. The number keys work by position on the top row, so they
need no Shift on any layout. The field below renames the tab: **Enter** applies,
**Escape** closes without renaming, and a field you did not change never becomes
the tab's title. **More colors…** or **F2** opens the editor above for any other
color; a tab that follows the theme opens there with no color selected. Where the
tab strip is hidden or the window has no room for the menu, **Set Tab Color**
opens the editor directly. Tab colors last for the session; saved and recent
colors are shared preferences.

Shift+Arrow/Home/End selects field text; Ctrl+C/X/V (Cmd+C/X/V on macOS) copies,
cuts, or pastes it. A clipboard failure keeps the draft and selection available
to retry. **Reset all** on a feature list saves
defaults for that section, enabling its core feature switches; installed
extension features use their declared defaults. **Reset default** on a feature
page saves that feature's defaults, and **Reset tag** affects only the
selected tag.
Appearance resets restore your configured colors and styles, or built-in defaults
where none are configured. Core feature switches are enabled in the affected scope.
You can immediately select a theme or edit any customization after resetting;
the reset and subsequent changes use the normal save path. **Restore saved** is
optional: it saves the choices from before the most recent reset, replacing any
changes since that reset. This undo point survives closing and reopening the sheet
until it is used or Automexia exits. Restarting loads your latest saved choices,
not the undo point. A failed save is reported as active for this session only;
change a value to retry. A Reset inside an
individual value or color editor still clears that value's override.

Buttons show their shortcuts: **R** resets, **S** restores saved customizations,
**C** closes the sheet, and **Esc** goes back. Reset and Restore open a confirmation
dialog naming the affected scope. **Cancel** is selected first; **Esc** or **N**
cancels, **Y** confirms, and **Tab** then **Enter** selects and activates the other
button. Cancel keeps the current draft and choices. Restore is disabled when no
reset undo point is available. Letters stay text in search and value fields;
outside the color field, **A** applies and **R** requests a reset. If the window
is too small to show the confirmation, enlarge it or press **Esc** to cancel.

The **Operating system** tag detects native Linux distributions (including
Linux Mint and LMDE), macOS and other Unix hosts. Linux uses the distribution's
`os-release` name, with a generic OS label when that metadata is unavailable.
Windows keeps its separate tag customization. Detection is cached when each shell
starts, and is independent of the optional DevOps extension. Bash, Zsh and Fish on Linux read the
file inside the shell without starting any helper program, so a new shell opens
faster, most noticeably in WSL. Fish does this for ordinary files (printable
ASCII lines); anything else is read by the helper, as before. Existing OS-tag
colors, visibility and layouts are preserved. Reopen a shell after a distribution
upgrade to refresh its label; previously displayed prompt tags keep their original
identity.

### Shared and individual tag typography

Tabs and OS tags share the detected operating system's logo and brand accent.
Linux Mint and LMDE use Mint green; Ubuntu, Debian, Fedora, Arch, Manjaro,
openSUSE, NixOS and other recognized distributions have their own branding.
Windows and macOS retain their platform logos. Logos ship with Automexia, so no
extra icon font is required. Unknown distributions retain their full accessible
name and use a generic Linux logo. While detection is pending, new independent
tabs inherit known display branding or show a neutral platform fallback; a Unix
path or Bash title never implies Ubuntu. Explicit profile icons and custom tag
or tab colors take precedence, and colors are adjusted for readable contrast.

Open **Customizations → Workflow & Output → Information tags**. The **Shared typography**, **Shared colors** and **Shared spacing** sections set defaults for
all tags. To style one tag, press **E** to edit the preview, choose a tag with the
arrows and press **Enter** (or click it). Its **This tag** sections override only
that tag; all other fields continue to inherit. The preview and existing terminal
prompt bars update as you edit; commands are never rerun.

| Control | Behavior |
|---|---|
| Text size | 50–150% of the automatic tag size; constrained to the prompt row so commands remain unobscured. |
| Font family | Search installed fonts, browse with arrows for a temporary preview, Enter to apply, Escape to cancel. Tag fonts leave terminal output and menu fonts unchanged. |
| Bold, Italic, Underline, Strike through | Shared defaults or individual On/Off overrides. An individual Off overrides a shared On. |
| Text, Background, Icon and Border colors | Use the shared color editor with its saved and recent colors. Reset inherits the shared or semantic tag color. Contrast correction preserves readable text and icons. |
| Background opacity | The existing shared context-background control affects all tags; each tag can override it from 0–100%. Text stays opaque. Hidden backgrounds hide these controls. |
| Border width | 0–3 logical pixels; zero removes the border. Reset follows the chosen shape. |
| Horizontal / Vertical padding | Extra room inside tags, up to 16 / 8 logical pixels. Shape connectors keep their reserved room; vertical padding fits the prompt row. |
| Icon size / Icon-to-text spacing | 50–150% of tag text size and 0–16 logical pixels of spacing. Hidden icons hide their related controls. |

An unmodified field says it inherits. **Inherit shared styling** removes all
appearance overrides for the selected tag (including its accent color), while
keeping its text, icon, order, side and visibility. A field's **Reset** removes
only that field's override. The tag page's **Reset default** also resets its
content/layout customization, so use **Inherit shared styling** to retain those.
Changing a layout preset keeps shared and individual styles. Removing a custom
tag removes its style; uninstalling an extension hides its tags without erasing
saved styling needed after reinstall.

Different-sized tags remain separate where their outlines cannot join cleanly.
Long labels retain the existing wrapping and clipping rules. Font preparation
runs in the background; unavailable fonts and cancelled previews preserve the
last working choice. Installed-font availability depends on the machine running
the renderer, including when its terminal connects to WSL or SSH.

Cloud and Kubernetes tags carry two parts. **Cloud tags show** chooses the
account (AWS profile, Azure subscription or Google Cloud project), the region or
both, and **Kubernetes tag shows** chooses the namespace, the context or both.
A long name is shortened on its own, so it never hides the other part, a
provider's `default` account is left out beside a region, and the accessible
name always keeps both parts. The choice applies to local and SSH sessions, and
the live preview shows it.

**Git tag marks changes** is off by default because it runs `git status`.
Choose **Tracked files** (fast, ignores untracked files) or **Tracked and new
files** and the Git tag shows `*` after the branch when the repository has
uncommitted changes. The accessible name says so in words. If Git is not
installed, cannot read the repository or takes longer than 1.5 seconds, the tag
shows the plain branch. It checks repositories on this machine, not one
inside a WSL distribution, and turning the Git tag off stops the check.

Turning Information tags off hides their prompt badges while retaining
context detection and the saved tag colors. The **Layout** control
offers twelve layouts; changing the format updates open terminal
panes and is saved for the next launch.
The Information tags page also controls the overall shape, arrangement, and
**Space between tags**
from 0% to 300% of the selected format's normal gap (100% is unchanged).
The shape choices include **Soft chevrons**, **Hexagonal chips**, **Puzzle joins**,
**Slanted tags**, **Pills and arrows**, **Folded ribbon**, **Cut corners**,
**Alternating triangles**, **Top notch**, and **Separator wedges**. Capsule,
Flat, Chevron, Card, and Underline remain available. Connected shapes have
matching joints at 0% spacing; increase **Space between tags** to separate them.
Each wrapped row or split group gets its own end caps. Click the colored tag
itself to edit it; empty corners and cutouts do not select the neighboring tag.
Plain tags keep a subtle outline of the selected shape without a background
tint; underline tags keep their colored bottom rule. The preview uses the same
shape and wrapping rules as the terminal, with fictional sample context.
Each **Tag slot:** page reached through the preview has controls for visibility,
text source, literal text,
icon source, icon context or fixed icon, side, order, color, prefix, and suffix.
The thirteen standard context slots can be hidden and reordered. **Add custom
tag** creates up to three additional display-only slots, each with its own
page and Remove action, within the 16-slot recipe limit. Imported recipe slots
with other IDs remain saved when these controls are changed, although they do
not receive a dedicated page.
Choosing a slot source or changing its appearance creates a custom copy of the
selected format; switching back to a preset keeps that copy available under
**Custom layout**. Text and icons can come from different context sources: for
example, choose **User** as the Windows slot's text source and **Windows** as
its fixed icon. Switching source modes retains the previous literal, context,
and fixed-icon choices so they can be selected again. Custom text is display-only
and never runs a command or provider.
The Azure, AWS and Google Cloud tags show their provider's logo, so a
subscription, profile or project name is never mistaken for a host name; any other
cloud keeps the generic cloud icon. The logo keeps the tag's provider color. To
keep the generic cloud icon on a provider's tag, open its **Tag slot** page and
choose the fixed **Cloud** icon.
Select a text row to open its bounded editor; it accepts keyboard, mouse,
clipboard, and IME input, with Apply, Cancel, and Reset controls.
Each recognized output status has its own text and translucent background color.
Background-only style tints all five status types, while Text and background
keeps the familiar default unless you choose more backgrounds. Type an RGB hex
color, or RGBA for an output background; compare current and valid draft
graphics before applying. Tab and Shift+Tab cycle the input, Apply, Cancel and Reset;
Enter activates the selected control. Mouse clicks work on the same controls.
Escape cancels the editor; in Customizations, subsequent Escape presses return
through the current page hierarchy. An invalid hex value cannot be
applied. Reset inherits current configuration or the active theme palette
instead of copying a default into the override file. Saving status appears in
the sheet.

Each command or status preview opens a **Background opacity (%)** control. Click
the number and type a value from **0** (transparent) to **100** (solid), or use
the step buttons. The preview and retained output update after applying the value;
zero opacity stays transparent during a completion pulse. Opacity uses the existing
background color setting. Resetting opacity restores the configured alpha while
keeping the chosen color; resetting the color restores both. Feature switches and
Text-only style keep those choices for later without displaying a background.

Installed built-in extensions add their supported feature pages to this list. Turning
off a feature keeps its control available to turn back on. Removing its
extension removes its entries. An unavailable integration explains why its
control cannot be changed.

Packages accepted by the installer that declare `settings.v1.json` add a package
category automatically. Open it to see a separate page for each declared
feature, then open a feature to save its enabled preference and supported
boolean, choice, or integer options. These are saved choices only; package
component execution is unavailable. After a confirmed uninstall and successful
inventory refresh, the package pages and saved choices disappear. If package
inventory cannot be read, Customizations
keeps its built-in controls available and does not treat the read failure as an
uninstall. The sheet reports the failure; reopen Customizations to retry.
An uninitialized package store also preserves saved choices. A confirmed uninstall
after a reset removes that package's choices from both saved preferences and the
undo snapshot. Reinstalling uses its declared defaults; Restore saved cannot
revive removed package choices.
Editing a new option at the saved-choice limit frees retired options from that
package only. Feature and package resets also clear their retired choices.

Example editor override:

```toml
[editor]
program = "code"
args = ["--wait"]
```

## 3. Start with a small config

A practical starting point is:

```toml
line-height = 1.22
confirm-before-quit = true
scrollback-history-limit = 10000

[window]
width = 1280
height = 760
mode = "Windowed"
opacity = 1.0

[navigation]
mode = "Tab"
hide-if-single = false
max-tab-width = 184

[fonts]
size = 18.0
family = "Cascadia Code"

[cursor]
shape = "Block"
blinking = false
```

Do not copy the entire schema into your personal file. A smaller file is easier to reason about and lets new defaults/improvements apply to settings you never intentionally changed.

## 4. Choose the default shell

Permanent shell selection lives under `[shell]`:

```toml
[shell]
program = "pwsh"
args = ["-NoLogo"]
```

If `shell.program` is unset/empty, Automexia selects the user's default shell.

Use this setting for your everyday default. Use `automexia -e ...` when you need a different shell for only one launch.

The argument list is an exact vector, not a shell command string. Avoid embedding pipelines/redirection there; those belong in an actual shell session.

## 5. Configure fonts and saved runtime zoom

Example:

```toml
[fonts]
size = 18.0
family = "Cascadia Code"
features = ["calt=1", "liga=1"]
```

Runtime zoom applies to all open panes and windows:

- Windows/Linux/BSD: `Ctrl+0`, `Ctrl+=`/`Ctrl++`, `Ctrl+-`
- macOS: `Cmd+0`, `Cmd+=`/`Cmd++`, `Cmd+-`

The chosen size is saved automatically and restored before the first window is
created on the next launch. Reset clears that saved override and returns every
pane to the current configured size.

**Customizations → Terminal Appearance → Fonts** includes terminal size, installed family, regular and
bold weights, bold/italic faces, line spacing, ligatures, hinting, box glyphs and
OpenType features. Text, selection, cursor, background and ANSI palette colors
have separate color controls. The live sample shows the active font and colors.
Use the search field to find a control, Tab to move focus, and Enter to edit.

Select **Font family** to open the installed-font picker. It discovers the host's
fonts through DirectWrite on Windows, CoreText on macOS and fontconfig on Linux.
The bundled Cascadia Code and the current configured family remain available.
Fonts installed only inside a remote machine or WSL distribution do not change
the local desktop's font inventory.

- Type in **Search installed fonts** to filter; Unicode input and paste work.
- Use arrows, Home/End or Page Up/Down to browse. Clicking a row also previews it.
- The highlighted family previews in the terminal behind the picker. The picker
  controls keep their current UI font so they stay readable while browsing.
- Press **Enter** or choose **Apply** to save. **Escape** or **Alt+Left** cancels
  and restores the current font. Tab moves between search, list and actions.
- **F5 / Refresh** detects fonts installed since opening the list.

Loading runs in the background. Rapid browsing keeps only the newest requested
preview; missing families or unavailable styles leave the previous preview active
and show an explanation. Nothing is saved while browsing. Applying updates the
shared terminal/interface font in all windows, panes and local tabs. Size and
color edits apply immediately. The picker lists up to 4,096 system families plus
the bundled/current choices. Additional-directory families are not enumerated;
the current configured family remains selectable.

This page does not download or install fonts. Install fonts using your OS's font
manager, then Refresh the list.

Reset default saves configured values after confirmation; Restore saved
returns to your earlier choices. Individual resets remove just that override.
Explicit application colors and separate output/Kubernetes highlight colors remain
in control. [The font reference](../CONFIGURATION.md#runtime-font-and-appearance)
lists limits and advanced options that remain in configuration.

Use runtime zoom for a convenient remembered preference and config for the
declarative default you want Reset to recover. The UI does not rewrite or
reformat `config.toml`.

## 6. Configure window appearance

A simple window section might be:

```toml
[window]
width = 1280
height = 760
mode = "Windowed"
opacity = 1.0
decorations = "Disabled"
```

Other supported controls include blur, background image, colorspace, initial title, platform-specific decoration options, and quake-window dimensions. Use [Configuration reference](../CONFIGURATION.md#window) before changing advanced compositor/renderer settings; some are intentionally platform-specific.

### Opacity or background image?

Use `window.opacity` to change the whole background transparency. Use `window.background-image` when you want a local image behind terminal content. These are separate from terminal **image previews**, which display paths/protocol graphics as terminal content/overlays.

### Space between commands

Open **Customizations → Terminal Appearance → Background & Spacing** and scroll
to **Command spacing**. Each control takes 0 to 4 blank lines and applies at
once:

- **Space between commands** separates each prompt from the output above it.
- **Space below the information bar** separates the tags from the command line.
- **Space above the completion time** separates the time and result from what is
  above them. While the time shares the tags' line, the larger of this and the
  space between commands applies.

The same choices can be set for every window in `config.toml`; see
[command spacing](../CONFIGURATION.md#command-spacing).

## 7. Configure navigation and pane appearance

Example:

```toml
[navigation]
mode = "Tab"
current-working-directory = true
hide-if-single = false
use-split = true
unfocused-split-opacity = 0.7
max-tab-width = 184
```

Use `current-working-directory = true` when new sessions should inherit validated directory metadata where the action supports it. Remember that a **clone split** is still the explicit workflow when you want the active launch context reproduced.

Pane-local tab rails and operational footers follow responsive product rules and do not have a general “turn every visual invariant into a setting” model. This keeps the terminal grid/layout contract predictable.

## Theme Gallery

Open **Ctrl+Shift+P** (**Cmd+Shift+P** on macOS), search for **Theme Gallery**, then press Enter. You can also
open **Customizations → Terminal Appearance → Theme**.

- Use the arrow keys or click a palette to preview it instantly. No settings are
  saved while browsing. Press Escape to return to the previous appearance.
- Press Enter or choose **Apply** to keep the selected theme.
- Choose **Customize** to create a copy. Select its name or a color, then press
  Enter to edit. **Save copy** adds your palette to the local library and applies it.
- **Import** adds a validated TOML palette to the library; **Export** saves the
  current palette as a TOML file. **Refresh** discovers local changes.
- **Delete** (or the Delete key) appears for your local themes and asks for a
  second press. The file is renamed to `<name>.toml.removed` in `themes/`, so
  renaming it back restores the theme. A theme that `config.toml` names is kept
  until you choose another there. Colors you have applied stay applied.
- **Use configuration** removes the UI theme override and follows `config.toml`.

The applied theme stays in its normal library position with a full-card highlight
and **Current theme** badge. Browsing moves the preview outline independently;
the badge changes only after you apply a theme. There is no duplicate saved-choice
row when the applied name and palette match a library entry. If the original
file changes or disappears, one **Saved palette** entry preserves your applied
colors until the matching palette returns or you choose another theme. Without
a UI override, **Use configuration** carries the current-theme badge.

Try **Aurora Night** for cyan/violet, **Solar Dusk** for amber/rose,
**Forest Operator** for green/mint, **Arctic Glass** for cool slate,
**Obsidian Mist** for a true black background (it lets an OLED display switch its
background pixels off) with soft, natural colors and gentler text contrast,
**Catppuccin Mocha** for the dark pastel Catppuccin look, **Catppuccin Latte** for
its light counterpart, or **Arctic Day** for a light background. Obsidian Mist is a
comfort theme, not a high-contrast one; every text color reads at 5.7:1 or better
on its black background, and the text on selections and search matches at 7:1 or
better. Its six accent hues are spaced and set at alternating lightness so red and
green, and blue and magenta, stay apart for readers with red-green or other color
vision differences; a selection, a search match and the focused match each have
their own surface. On its true-black canvas, cards, input borders and the
selected row in Settings sit a little farther above the canvas than they do in
the other themes, so the layers still read. Both Catppuccin themes use the official Catppuccin
colors. Latte was designed for softer contrast than this floor allows, so its
theme file darkens the few accents that fall below it (green, yellow, blue,
magenta, cyan and some bright variants) and lists each change; Mocha changes only
bright black, for the same reason. Both also paint search matches in yellow instead
of the selection's color, so a match never looks like a selection.

Every bundled theme follows the same rules, which the test suite checks for all
eight: the selection, a search match and the focused match are three different
surfaces (a search match used to share the selection's color in all but one theme);
pane separators, the selection and search matches are visible against the
background; the ANSI black of a dark theme and the ANSI white of a light one do not
vanish into the background; and every accent ink reads on the background. The five
non-Catppuccin palettes also space their six accents (and the bright set of each)
so that no two collapse into one for readers with deuteranopia or protanopia; the
Catppuccin accents stay as the project publishes them. Output highlights follow the
theme too: until you choose a background color, each one takes the hue of the color
its status text uses, painted more gently on light backgrounds, where a status text
color is also darkened only as far as needed to read on its own tint. Colors you
choose yourself are painted exactly as chosen. Preview labels identify built-in, local and
saved palettes; unreadable files and low contrast have visible explanations.
The header, tab titles, pane footers, menus and their categories, settings and
dialogs follow the previewed or applied theme. Tab labels remain readable even
with a custom tab color. Escape restores these surfaces along with the terminal.
Your explicit **Fonts** colors and separate output/Kubernetes/table choices remain
in effect. After Reset all you can apply a new theme immediately; restoring old
customizations is never required. Theme browsing still stays temporary until Apply.

## 8. Themes: fixed, adaptive, or forced

The top-level config supports:

- `theme = "name"` to load `themes/name.toml`, or the built-in theme of that
  name, such as `obsidian-mist`, when there is no such file;
- `adaptive-theme = { dark = "...", light = "..." }` to switch based on appearance;
- `force-theme = "dark"` or `"light"` to force one appearance.

Choose one approach deliberately:

- **Fixed theme** when you always want one palette.
- **Adaptive theme** when you follow OS light/dark appearance.
- **Force theme** when app appearance must be independent of the host.

Catppuccin Mocha and Latte make a matching dark and light pair. To follow the OS
appearance with them, use
`adaptive-theme = { dark = "catppuccin-mocha", light = "catppuccin-latte" }`.
Every built-in theme loads by its name in lower case with hyphens (`aurora-night`,
`solar-dusk`, `forest-operator`, `arctic-glass`, `arctic-day`, `obsidian-mist`,
`catppuccin-mocha`, `catppuccin-latte`). A file of the same name in `themes/`
takes precedence.

Both adaptive theme files must load successfully. Theme/config failures do not replace the current runtime state with partially parsed values; Automexia keeps the last known-good configuration.

**Theme Gallery → Use configuration** removes the saved palette and appearance
override, restoring the configured theme or adaptive pair. The appearance shortcut
can switch between Light and Dark when both adaptive palettes are loaded; a saved
gallery palette takes precedence until you choose **Use configuration**.

The appearance shortcut also saves the selected light/dark choice. To start fresh,
use **Reset all** in Terminal Appearance; **Restore saved** can undo your last
reset during the same app session. Resetting an individual value clears that
value's saved override. To try a theme without saving, browse Theme Gallery and
press Escape instead of Apply.

For manual recovery when the UI is unavailable, first close every Automexia instance. Back up
and move only these snapshots out of the configuration root's `state/` directory:

- `user-preferences-v19.toml` and `user-preferences-v19.previous.toml`;
- any retained `user-preferences-v17.toml`, `user-preferences-v16.toml`, `user-preferences-v15.toml`, `user-preferences-v14.toml`, `user-preferences-v13.toml`, `user-preferences-v12.toml`, `user-preferences-v11.toml`, `user-preferences-v10.toml`, `user-preferences-v9.toml`, `user-preferences-v8.toml`, `user-preferences-v7.toml`, `user-preferences-v6.toml`, `user-preferences-v5.toml`, `user-preferences-v4.toml`, `user-preferences-v3.toml`, `user-preferences-v2.toml`,
  `user-preferences-v1.toml`, and their matching `.previous.toml` files.

Moving both current and older snapshots prevents recovery or migration from
bringing those choices back. To also reset installed-package choices, back up
and move `package-preferences-v1.toml` and `package-preferences-v1.previous.toml`.
Keep `config.toml` and the rest of `state/` untouched. The next launch inherits
your configuration and declared feature defaults; appearance follows its
configured theme policy. Keep the backups if you want to restore your choices
while Automexia is closed.

## 9. Add a custom key binding

Bindings live under `[bindings]`:

```toml
[bindings]
keys = [
  { key = "F5", with = "control | shift", action = "ReloadConfig" },
  { key = "O", with = "control | alt", action = "OpenCommandPalette" },
]
```

Use custom bindings for frequent operations with a clear personal mnemonic. Do not assign a new shortcut just because an action exists; the command palette is a lower-maintenance choice for occasional actions.

Bindings are explicit overrides. Unknown action names are rejected rather than silently removing a matching default. The full stable action-name list is in [Keyboard and input reference](../KEYBOARD.md#custom-bindings).

## 10. Reload safely

Configuration is bounded and validated. If a runtime reload encounters malformed/oversized config or a theme error, the last known-good runtime configuration remains active.

Use one of these approaches:

- restart Automexia after a configuration edit;
- invoke the registered reload action where exposed;
- bind `ReloadConfig` to a shortcut you prefer.

This is safer than partially applying whatever happened to parse before an error.

## 11. Environment overrides are for environment-specific behavior

The configuration system also recognizes environment-level overrides such as:

- `AUTOMEXIA_CONFIG_HOME` — replaces the whole writable config root;
- `AUTOMEXIA_LOG_LEVEL` — overrides configured logging level.

Use these for controlled environments, test setups, portable launch scripts, or diagnostics. Prefer ordinary `config.toml` for normal personal preferences because it is easier to discover and maintain.

## 12. A maintainable customization workflow

1. Run Automexia with defaults first.
2. Identify one concrete friction point.
3. Decide whether it is temporary (CLI/runtime shortcut) or permanent (config).
4. Add the smallest possible override.
5. Reload/restart and verify only that behavior.
6. Keep comments explaining non-obvious platform workarounds.
7. Periodically remove overrides that no longer solve a real problem.

For every available key, type, range, default, and platform override, use [Configuration reference](../CONFIGURATION.md).

## Current implementation limits

The [terminal interaction status](../TERMINAL-INTERACTION-REQUIREMENTS.md)
identifies current UI and persistence owners. This guide describes only
settings supported by current source, not additional configuration options.

The Customizations sheet edits fonts and terminal colors, theme palettes and supported adaptive appearance,
output-presentation switches and declared built-in extension presentation controls.
It groups these controls by feature and does not expose every `config.toml` option.
It does not yet edit every setting in this guide. Existing font, appearance and
shortcut controls share the same application preference writer. Other
declarative preferences remain in `config.toml`. See
[runtime preference ownership](../adr/0036-application-owned-runtime-user-preferences.md)
for precedence, reset, recovery and storage limits. Existing configuration
support does not establish release or native evidence for every combination.


### Live header and footer adjustments

In **Terminal Appearance > Header & Tabs**, the **Header** and **Tabs** groups
separate the surrounding surface from individual tab styling. **Header height
(px)** accepts 32-96 logical pixels; tabs, titles, icons and buttons adapt without
restarting. Reset inherits the configured height, or responsive sizing when unset.
Small windows limit the height to retain room for terminal content.

In **Footer**, **Height (px)** accepts 24-72 logical pixels. Text size can impose a
larger minimum to avoid clipping. **Show Footer** reclaims the reserved space when
off. Header/footer colors, opacity, borders and status items apply immediately
while the settings panel remains open. Geometry changes resize existing panes;
color-only changes leave their PTYs at the same size. The terminal remains visible
around the opaque settings panel.


## General Settings and inheritance

Use the palette's **Settings** entry or **Ctrl+Shift+S** (**Cmd+Shift+S** on macOS)
for Appearance, Terminal, Keyboard, Window, Profiles, Shell and Advanced. Search
by setting name, configuration key, owner or application timing. The owner below
each value distinguishes a built-in default, config.toml, a profile and a saved
UI override. Profile launch fields remain in the existing Profiles editor.

Choose **Reset to inherit** to remove an override. A later config.toml change will
then supply the value. New-terminal, new-window and restart labels identify
changes that do not affect existing sessions. The visual customization routes
still offer detailed previews through the same preference owner.

For a control marked **TOML**, edit the fragment and choose **Export patch**.
Review the copied fragment before merging it into config.toml. Automexia does not
rewrite the file or its comments. Secret-capable and advanced optional fields
open the existing editor. See [coverage and ownership](../CONFIGURATION.md#settings-coverage-and-ownership)
for precedence, migration, reset and stale-draft behavior.
