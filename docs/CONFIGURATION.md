# Configuration reference

Automexia is usable with zero configuration. `config.toml` contains only the
values a user wants to override; omitted keys use tested defaults. This page is
the canonical v0.4 schema reference.

## File location and precedence

Automexia uses one writable product root:

| Platform | Default root |
|---|---|
| Windows | `%LOCALAPPDATA%\Automexia\Terminal` |
| macOS | `~/Library/Application Support/io.github.AmjedAllaya.AutomexiaTerminal` |
| Linux | `$XDG_CONFIG_HOME/automexia`, or `~/.config/automexia` |

The root contains `config.toml`, `themes/`, `extensions/`, `logs/`, and
application-owned `state/`. Runtime font, appearance, shortcut and supported
Settings choices use the private, versioned `state/user-preferences-v19.toml`
overlay. It contains explicit UI overrides, not a second general configuration.
Version-12 preferences import only when both version-13 snapshots are absent;
older versions import only when every newer snapshot pair is absent.
Version 19 adds up to 16 recently applied colors and imports version 18 without rewriting it. Version 18 adds command spacing and imports version 17 without rewriting it. Version 17 adds the table overflow and value-color choices and imports version 16 without rewriting it. Version 16 adds typed, sparse core Settings overrides and imports version 15 without rewriting it. Version 15 adds bounded shared/per-tag information-bar styles and imports version 14 without rewriting it. Version 14 adds header height and imports version 13 without rewriting it. Version 13 added bounded terminal interface overrides. Version 12 added up to 16 shared color favorites. Version 11 added independent window-control style profiles. Version 10 added the
selected theme name and validated palette. Version 9 added font and terminal palette overrides. Version 8 added command
timestamp appearance; version 7 added inline table appearance.
Version 6 added connected tag shapes. Older files remain unchanged
for rollback; corrupt or future current snapshots do not fall back to older files.
`AUTOMEXIA_CONFIG_HOME` replaces the complete root. `AUTOMEXIA_LOG_LEVEL`
overrides the configured log level. For v0.4 only, `RIO_CONFIG_HOME` is a
read-only migration source and `RIO_LOG_LEVEL` is a deprecated value fallback;
both warn once per start and are removed in v0.5.

Create a starter file containing the canonical reference pointer without overwriting an existing file:

```text
automexia --write-config
automexia --write-config D:\configs\automexia.toml
```

Creation stages and synchronizes the complete starter file in the destination
directory, then publishes without replacing an existing ordinary file. Links,
reparse points, directory destinations and I/O failures are reported; CLI failure
returns a nonzero status. Explicit paths require their parent directory to exist.
File synchronization does not promise recovery from every filesystem or power-loss
failure; see [ADR 0070](adr/0070-validated-startup-configuration.md).

The main file must be a regular UTF-8 file no larger than 4 MiB. Each theme
must be a regular UTF-8 file no larger than 1 MiB. Parse/read/theme failure is
reported and runtime reload keeps the last known-good configuration. The warning
is drawn as soon as the file is saved, even in a window where nothing else is
happening.

At startup there is no earlier configuration to keep, so a theme that cannot be
used costs only its colors: the shell, keys, fonts and every other setting still
apply, with the colors the configuration has without that theme. The same holds
for an unreadable `[colors]` table. The report names the theme, the line and the
color to fix. An error anywhere else in `config.toml` still starts Automexia with
default settings.

## Settings coverage and ownership

Open Settings from the command palette. Search stays at the top; the catalog groups
controls into Appearance, Terminal, Keyboard, Window, Profiles, Shell and Advanced.
These are application defaults. Named profile launch settings belong to the Profiles
editor and apply when creating a terminal with that profile.

In the search box of Settings or Customizations, **Enter** goes to the highlighted
result. A page, list or value editor opens. A switch, choice or action is only
highlighted, so a search never changes a value by itself, and a second **Enter**
changes or runs it. With no result, **Enter** does nothing.

Every value control displays its owner and when a change takes effect:

| Owner | Meaning |
|---|---|
| Default | No explicit configuration or UI override owns this value. |
| config.toml | The file explicitly supplies it, even if it equals the built-in default. |
| Profile | The named profile supplies the launch value or theme. |
| UI override | A saved Settings choice overrides the inherited value. |

Runtime controls include cursor shape/blink, selection behavior, scrolling, keyboard
and IME behavior, tab presentation and background-rendering policy. History limits
and directory inheritance apply to new terminals; initial window dimensions apply
to new windows. CPU renderer and recovery policy changes require restart. Existing
processes and history are not recreated by changing a launch setting.

**Reset to inherit** removes the selected UI override. It follows the current
configuration, including future file changes, instead of writing a built-in default.
Reset all in Customizations resets visual choices; it preserves general behavior
and keyboard shortcut choices. Version 16 stores the additional typed overrides in
the same transactional preferences owner. Prior snapshots remain read-only migration
sources; malformed current snapshots cannot silently revive an older preference set.

Structural controls marked **TOML** use the existing configuration parser. Edit the
bounded fragment, choose **Export patch**, then review and merge the clipboard text
in config.toml. Export does not write the file, so comments, ordering and concurrent
external edits remain untouched. Reset on an export control produces field-removal
instructions. A configuration reload invalidates an open draft's revision; reopen
Settings before exporting again. The fragment excludes fields owned by the matching
runtime controls.

Executable/argument arrays, environment settings, platform overrides and advanced
font/theme structures open the existing configuration editor rather than copying
those values into UI preferences or clipboard exports. **Open complete config.toml**
provides access to optional fields not present in the bounded fragment. Never put
credentials in configuration; use the existing connection credential source.

## Explicit command preferences

Optional `amx.toml` beside `config.toml` configures only the explicit `amx edit`
desktop handoff and the places of `amx cd`. It is not loaded at terminal startup
and does not replace the terminal settings editor. Use `version = 1`, an optional
`editor = "vscode"`, `"vscode-insiders"` or `"disabled"`, and an optional
`[places]` table of names and folders. The strict regular-file limit is 16 KiB;
unknown/invalid fields fail closed. Automexia never writes this file. See
[editor configuration, overrides and rollback](user-guide/edit-file.md) and
[your own places](user-guide/places.md#your-own-places).

## Minimal example

```toml
line-height = 1.22
confirm-before-quit = true
copy-on-select = false
paste-images = true
scrollback-history-limit = 10000

[shell]
program = "pwsh"
args = ["-NoLogo"]

[window]
width = 1280
height = 760
mode = "Windowed"
opacity = 1.0

[navigation]
mode = "Tab"
hide-if-single = false
vertical-tabs = false
max-tab-width = 184

[fonts]
size = 18.0
family = "Cascadia Code"

[cursor]
shape = "Block"
blinking = false
```

## Top-level settings

| Key | Type / default | Behavior |
|---|---|---|
| `working-dir` | path / unset | Initial directory. A leading `~` is the home folder of the computer running Automexia; for a folder inside WSL, pass `--cd` as a WSL argument. A folder that is missing or cannot be entered does not stop a session: it starts in the default folder and a warning names the folder once. |
| `line-height` | float / `1.22` | Shared cell-line metric across every shell and OS; it does not insert blank PTY rows. To space commands apart instead, see [command spacing](#command-spacing). |
| `theme` | string / empty | Loads `themes/<name>.toml`, or the built-in theme of that name (such as `obsidian-mist` or `catppuccin-mocha`) when no such file exists. |
| `adaptive-theme` | `{ dark, light }` / unset | Names two themes selected by appearance, each a theme file or a built-in theme name. Both must load successfully. |
| `force-theme` | `dark` or `light` / unset | Force appearance instead of following the host. |
| `margin` | 1, 2, or 4 floats / `[2]` | CSS-like terminal content margin. Two values mean vertical/horizontal. |
| `env-vars` | string array / `[]` | Extra `NAME=VALUE` entries for child sessions. Names are trimmed; values may be empty or contain additional equals signs. Platform entries append. Missing separators, empty names or NUL reject the whole candidate before application. Do not store secrets in committed config. |
| `option-as-alt` | string / `"none"` | macOS Option-key behavior inherited from the engine. |
| `use-fork` | bool / true except macOS | Unix process-launch compatibility control; leave default unless diagnosing platform launch behavior. |
| `ignore-selection-foreground-color` | bool / `false` | Keep cell foreground instead of the selection foreground. |
| `confirm-before-quit` | bool / `true` | Confirm destructive application quit when required; intermediate OS-window close remains window-scoped. |
| `confirm-before-close` | bool / `true` | Ask before closing a pane or tab that is still running something. See [closing something that is still running](user-guide/workspace.md#closing-something-that-is-still-running). |
| `copy-on-select` | bool / `false` | Copy a mouse selection to the clipboard when you release it. On Linux the primary selection gets it either way, so a middle click pastes it. Selection-aware `Ctrl+C` works independently. |
| `paste-images` | bool / `true` | When the clipboard holds a picture and no text, save it on this computer and paste its path. See [pasting a screenshot](user-guide/files-and-images.md#paste-a-screenshot-into-a-program-or-agent). |
| `right-click-menu` | bool / `true` | Right-click opens the [terminal menu](user-guide/shortcuts.md#terminal-menu). Off, it copies the selection or pastes. |
| `program-clipboard-write` | bool / `false` | Let programs replace the clipboard with OSC 52; they can never read it. See [Terminal output permissions](#terminal-output-permissions). |
| `keep-shell-prompt` | bool / `false` | Show your shell's own prompt instead of Automexia's in Bash, Zsh, PowerShell and Command Prompt. Applies to new sessions. See [Keeping your own prompt](user-guide/commands-and-shell.md#keeping-your-own-prompt). |
| `hide-mouse-cursor-when-typing` | bool / `false` | Hide pointer during keyboard input. Legacy `hide-cursor-when-typing` is accepted. |
| `draw-bold-text-with-light-colors` | bool / `false` | Map bold ANSI colors to the bright palette. |
| `minimum-contrast` | number / `1.0` | Lowest contrast terminal text may have against its own background, from 1 (off) to 21. Fainter text is lightened or darkened until it reaches it; 4.5 suits reading. |
| `enable-scroll-bar` | bool / `true` | Show the renderer scrollbar. |
| `scrollback-history-limit` | integer / `10000` | Maximum retained history rows per terminal. |

## Shell and editor

```toml
[shell]
program = "pwsh"
args = ["-NoLogo"]

[editor]
program = "code"
args = ["--wait"]
```

`shell.program` unset/empty selects the user's default shell (PowerShell on
Windows; login shell on Unix). `shell.args` is an exact argument vector—no
shell-string parsing. The editor defaults to Notepad on Windows and `vi` on
Unix and is used by the open-config action.

## Cursor, scroll, bell, and effects

| Table/key | Type / default | Behavior |
|---|---|---|
| `cursor.shape` | cursor shape / `Block` | Terminal cursor shape. |
| `cursor.blinking` | bool / `false` | Enable cursor blink. |
| `cursor.blinking-interval` | milliseconds / `800` | Blink interval. |
| `scroll.multiplier` | float / `3.0` | Wheel/trackpad scale numerator. Values outside `0.01` to `10000` are clamped to that range (a warning is logged); `nan` falls back to the default. |
| `scroll.divider` | float / `1.0` | Wheel/trackpad scale divisor. Same range and clamping as `scroll.multiplier`, so a hand-edited `0`, negative or non-finite value cannot divide by zero, reverse the scroll direction or freeze scrolling. A key left out of `[scroll]` keeps its own default. |
| `bell.audio` | bool / Windows/macOS true, Linux false | Use the native/system audio bell. Bursts of BEL output ring at most once per 200 ms per pane. |
| `notifications.from-output` | bool / `true` | Let programs show desktop notifications (OSC 9 and OSC 777) while their window is unfocused. See [Terminal output permissions](#terminal-output-permissions). |
| `notifications.command-finished` | bool / `true` | Mark a pane you are not looking at, and notify while its window is unfocused, when a long shell-integrated command ends. |
| `notifications.command-finished-after-seconds` | seconds / `30` | How long a command must run for its end to raise an alert. |
| `agents.enabled` | bool / `false` | Let AI coding agents started in new panes report to the agent workspace. See [Agent workspace](#agent-workspace). |
| `agents.on-error` | `"defer"` or `"deny"` / `"defer"` | What an agent's hook does when Automexia cannot be asked: `defer` lets the agent show its own prompt, `deny` blocks the call. See [Agent workspace](#agent-workspace). |
| `agents.checkpoints` | bool / `true` | While the agent workspace is on, save a copy of the project's files before each prompt an agent works on. See [Checkpoints](user-guide/agent-workspace.md#checkpoints). |
| `effects.custom-mouse-cursor` | bool / `false` | Enable renderer custom pointer effect. |
| `effects.trail-cursor` | bool / `false` | Enable cursor trail animation. Resize/layout changes snap rather than animate from stale geometry. |

`cursor.shape` and `cursor.blinking` are the default cursor style. A program can
change the style while it runs (`DECSCUSR`, `CSI ? 12 h/l`, `OSC 50`), and
`CSI 0 SP q` or a reset returns to the default, blinking included. Reloading the
configuration changes the cursor right away in terminals where no program chose a
style, and leaves a style a program chose alone until the program selects the
default again, so saving the configuration does not undo an editor's insert-mode
beam.

## Window

```toml
[window]
width = 1280
height = 760
columns = 120
rows = 30
mode = "Windowed"
opacity = 1.0
opacity-cells = false
blur = false
decorations = "Disabled"
colorspace = "Srgb"
quake-width-percentage = 1.0
quake-height-percentage = 0.4
background-image = { path = "D:/wallpaper.png", opacity = 0.25 }
```

| Key | Values / default | Notes |
|---|---|---|
| `width`, `height` | integer pixels / `1280`, `760` | Initial logical window size. |
| `columns`, `rows` | optional integer | Initial grid target when supplied. |
| `mode` | `Windowed`, `Maximized`, `Fullscreen` / `Windowed` | Initial mode. |
| `opacity` | float / `1.0` | Window/default-background opacity: `1.0` is opaque. CPU rendering remains opaque and retains this choice for GPU use. |
| `opacity-cells` | bool / `false` | Apply opacity to explicitly colored cells too; off preserves TUI status/syntax contrast. |
| `blur` | bool or `macos-glass-regular`, `macos-glass-clear` / `false` | Unsupported glass styles degrade to system blur with a warning. |
| `background-image` | `{ path, opacity }` / unset | Local background image; opacity is clamped to 0…1. This is separate from terminal image preview. |
| `decorations` | `Enabled`, `Disabled`, `Transparent`, `Buttonless` | Default: `Disabled` on Windows/Linux and `Buttonless` on macOS; all use Automexia caption controls. Native decoration changes apply to new windows. |
| `colorspace` | `Srgb`, `DisplayP3`, `Rec2020` / `Srgb` | Interpretation of configured colors; Windows fullscreen remains SDR sRGB. |
| `initial-title` | string / unset | Initial title before terminal title metadata. |
| `macos-use-unified-titlebar` | bool / `false` | macOS titlebar style. |
| `macos-use-shadow` | bool / `true` | macOS window shadow. |
| `macos-traffic-light-position-x` | float / unset | Horizontal macOS traffic-light offset. |
| `macos-traffic-light-position-y` | float / unset | Vertical macOS traffic-light offset. |
| `windows-use-undecorated-shadow` | bool / unset | Windows custom-frame shadow override. |
| `windows-use-no-redirection-bitmap` | bool / unset | Advanced Windows compositor flag; use only for measured compatibility. |
| `windows-corner-preference` | `Default`, `DoNotRound`, `Round`, `RoundSmall` / unset | Windows DWM corner hint. |
| `quake-width-percentage` | float / `1.0` | Quake window monitor-width fraction. |
| `quake-height-percentage` | float / `0.4` | Quake window monitor-height fraction. |

## Navigation and panes

```toml
[navigation]
mode = "Tab"
current-working-directory = true
use-terminal-title = false
hide-if-single = false
use-split = true
open-config-with-split = true
unfocused-split-opacity = 0.7
unfocused-split-fill = "#00111f"
max-tab-width = 184

[panel]
margin = [2]
padding = [5]
row-gap = 0
column-gap = 0
border-width = 2
border-radius = 0
```

| Key | Type / default | Notes |
|---|---|---|
| `navigation.mode` | `Plain`, `Tab`; macOS also `NativeTab` / `Tab` | `Tab` enables renderer-owned product chrome. |
| `current-working-directory` | bool / `true` | New sessions may inherit validated directory metadata. Alias: `cwd`. |
| `use-terminal-title` | bool / `false` | Legacy parser compatibility only; the current tab title pipeline does not consume this field. |
| `hide-if-single` | bool / `false` | Hide global tab chrome only when one tab exists. |
| `vertical-tabs` | bool / `false` | List tabs, and the programs in them that report a status, down the left side. Windows narrower than 640 logical pixels keep tabs on top. |
| `use-split` | bool / `true` | Enable split actions/default bindings. |
| `open-config-with-split` | bool / `true` | Open configuration using the split-aware workflow. |
| `unfocused-split-opacity` | float / `0.7` | Clamped to `0.15…1.0`; `1.0` disables dimming. |
| `unfocused-split-fill` | hex color / theme background | Optional inactive-pane tint. |
| `max-tab-width` | float / `184` | Clamped to `80…280` logical pixels. |
| `color-automation` | array / `[]` | Program/path-specific tab colors; retained for inherited compatibility. |
| `clickable` | bool / `false` | Legacy parser compatibility only; Automexia tabs remain interactive through native routing. |
| `panel.margin`, `panel.padding` | 1/2/4 floats / `[2]`, `[5]` | Per-pane inner spacing. |
| `panel.row-gap`, `column-gap` | float / `0` | Space between split panes. |
| `panel.border-width`, `border-radius` | float / `2`, `0` | Split border geometry. |

**Customizations → Terminal Appearance** groups Header & Tabs, Footer, Panes &
Borders, Background & Spacing, Theme, Window controls and Fonts. Existing window,
margin, navigation and panel fields remain the owners of geometry and native
effects; the UI stores only explicit bounded overrides. See the
[usage guide](user-guide/customization.md#choose-a-customization-section).

Header/footer paint fields are optional typed configuration values:

```toml
[presentation.interface.footer]
visible = true
height = 32                  # 24..72 logical px; text can require more room
padding = 14                 # 0..32 logical px
font-size = 12               # 8..24 logical px
bold = false
background = "#101A24FF"
text = "#E5EDF5"
muted-text = "#A7BAC9"
border = "#314553FF"
border-width = 1             # 0..4 logical px
show-clock = true
show-dimensions = true
show-encoding = true
show-line-ending = true
show-pane = true
show-tab = true
show-context = true
show-selection = true

[presentation.interface.header]
height = 44                # 32..96 logical px; omit for responsive sizing
background = "#101A24FF"
border = "#314553FF"
border-width = 1             # 0..4 logical px
text = "#E5EDF5"
inactive-text = "#A7BAC9"
active-tab = "#263D50FF"
inactive-tab = "#142330FF"
tab-radius = 9              # 0..24 logical px
tab-gap = 7                 # 0..20 logical px, bounded further by tab width
font-size = 14              # 10..20 logical px
```

Omitted colors follow the theme. Footer reservation, painting, input and
accessibility use one geometry calculation. Hiding it reclaims terminal rows;
very short panes suppress it automatically. Footer status labels progressively
hide when width is insufficient. Header/footer label colors receive contrast
correction; terminal application ANSI colors keep their existing precedence.
Unsupported native blur/transparency effects do not change terminal behavior.
The terminal body starts fully opaque (`window.opacity = 1.0`), including with
light themes and after Reset all. Window opacity is independent of the default
opaque tabs, menus and settings cards. Explicit header/footer RGBA overrides
retain their own alpha. On Linux, GPU windows reserve transparency capability at
creation so opacity edits can apply immediately on X11 as well as Wayland; the
actual appearance remains opaque until transparency is requested. Invalid window
opacity values (non-finite or outside 0…1) safely resolve to opaque without
rewriting the configuration. Valid saved transparency choices are preserved.
CPU rendering uses an opaque native window; opacity/blur preferences remain saved
for GPU use. Resetting a header/footer opacity control restores inherited alpha
without discarding its RGB override. Windows GPU rendering uses the compiled
WGPU backend by default; `renderer.use-cpu` still explicitly selects CPU.

Command information wraps automatically when the pane is too narrow for its
context badges and completion timestamp. No setting is required. Use scrolling
or keyboard paging to reach additional information lines in a short window;
typing returns to the live command. Widening restores a single row when it fits.
These display rows do not change the shell's dimensions or copied output.

## Fonts

```toml
[fonts]
size = 18.0
hinting = true
family = "Cascadia Code"
features = ["calt=1", "liga=1"]
use-drawable-chars = true
disable-warnings-not-found = false
additional-dirs = ["D:/fonts"]

[fonts.regular]
family = "Cascadia Code"
style = "default"
weight = 400
```

`regular`, `bold`, `italic`, and `bold-italic` each accept `family`, `style`,
and optional CSS-style `weight` (100…900). `style` is `"default"`, `false` to
reuse regular, or a named face style. On macOS a named style draws that exact
face, including a named instance of a variable font or a face inside a font
collection. `symbol-map` entries use `start`, `end`,
and `font-family` Unicode ranges. Text drawn with a fallback or mapped face, such
as emoji or CJK, sits on the primary family's baseline. The default family is Cascadia Code and the
default size is 18 pt. Runtime `Ctrl`/`Cmd` zoom applies to every open pane and
window and is restored on the next launch. Reset clears the saved font override
and returns to this configured size. The saved override has precedence during a
config reload until Reset is used.

## Saved runtime preferences

Automexia automatically saves the settings that can be changed directly from
the running UI:

- font size changed with `Ctrl`/`Cmd` plus `+`, `-`, or `0`;
- font family, weights, styles, spacing, features and terminal colors from Fonts;
- the forced light/dark appearance selected by the appearance shortcut;
- shortcut overrides saved by the existing palette shortcut editor;
- table formatting, status highlighting and command timestamp display;
- information-bar format, tag recipes, spacing and appearance;
- declared presentation features of installed built-in extensions, currently
  DevOps prompt context.

Writes are coalesced off the input/rendering path, bounded to 16 KiB, restricted
to the current user, and retain one last-known-good snapshot. A malformed,
oversized, linked, permission-denied, or contended file never replaces live
configuration; Automexia reports a warning and uses the recovered snapshot or
`config.toml` values. Invalid or newer current-version data is never replaced by an
automatic predecessor import. To clear individual choices, use Reset. To clear all
runtime overrides, close Automexia and move `user-preferences-v19.toml` and
`user-preferences-v19.previous.toml` from the configuration root's `state/`
directory to a backup, together with any retained older version pairs; leaving
older files would import their choices again. These files never store credentials, terminal contents,
history, paths, tabs, panes, sessions, or provider state.

## Runtime font and appearance

**Customizations → Terminal Appearance → Fonts** includes these controls:

- terminal size (6–100 points), installed family, regular/bold weights (100–900);
- bold and italic faces, line spacing (0.8–3 times), ligatures, hinting and box glyphs;
- OpenType features (up to 32 comma-separated four-character tags, optionally `=0`
  or `=1`, within 128 bytes); the Ligatures choice overrides `liga` and `calt`;
- default, bright and dim text, terminal background, cursor, selection colors,
  and the 16 normal/bright ANSI palette colors.

The Font family control opens a searchable native installed-font inventory.
Arrows or a row click preview the font in the terminal without saving; Enter or
Apply saves, and Escape restores the current choice. F5 refreshes the inventory.
Picker controls retain their current UI font until Apply. Discovery/loading uses
one background worker; newer selections supersede old work. No fonts are downloaded
or installed. The current configured family and bundled Cascadia Code remain
selectable even when absent from the system inventory.

Family names are limited to 128 bytes and cannot contain path separators or
control characters. Font family and faces are shared by terminal and interface
text. Settings text follows the terminal size within its existing 10–32 point
limits. Actual weights,
ligatures and hinting depend on the installed font and platform renderer.
Explicit application RGB and custom output/Kubernetes colors retain their owners.
Window transparency remains an appearance setting.

The font-size control uses the existing runtime range.
The arrow controls change one point while retaining fractional sizes; the center
field also accepts a typed value within the allowed range. Reset
clears the saved override and inherits the current configured size. An unsupported
configured size has an explanatory unavailable control; Customizations does not rewrite
or clamp the configuration file.

**Theme** opens a visual gallery, also available through **Ctrl+Shift+P**
(**Cmd+Shift+P** on macOS) → **Theme Gallery**. Arrow keys preview a palette in the current window without saving;
Enter or **Apply** saves it for all windows and the next launch. Escape restores
the applied palette. **Use configuration** removes both saved theme and legacy
light/dark appearance overrides. Explicit colors in **Fonts** still take
precedence. Output, table and Kubernetes customization remain independent.

Eight bundled palettes cover Aurora Night, Solar Dusk, Forest Operator, Arctic
Glass, Arctic Day (light), Obsidian Mist (true black with soft, muted colors),
Catppuccin Mocha (dark) and Catppuccin Latte (light). The two Catppuccin palettes
follow the official Catppuccin colors; Latte darkens the few accents that fall
below the 4.5:1 text floor on its light background, as its theme file lists.
**Customize** creates a named copy: select Name or a
palette role and press Enter to use the existing text/color editor, including
alpha where supported. **Save copy** creates a local file and applies it; Escape
returns without saving the draft. Bundled files are never changed.

**Import** validates a local UTF-8 TOML and copies its canonical palette into
`themes/`; it does not apply it until you choose Apply. **Export** writes canonical
TOML to the chosen destination. The gallery accepts `[colors]` only, with known
color keys, and shares the normal theme parser and partial-palette defaults.
It limits each file to 64 KiB, local inventory to 128 files, directory inspection
to 512 entries and aggregate reads to 4 MiB. Invalid files remain visible with an
explanation; a failed local library does not remove bundled themes. Linked files
and directories are refused. Low text contrast is reported before applying.
File work runs in one bounded background worker with cancellation and a 20-second
UI timeout; a timed-out worker retains cleanup ownership until it finishes.
Cancel preserves applied preferences; an already completed copy/export can remain
on disk. Refresh reloads the local inventory.

The UI stores the applied palette snapshot, so editing/removing a source file
does not silently change it. Refresh and Apply explicitly adopt source changes.
Configuration-owned adaptive palettes and the existing appearance shortcut remain
available when no gallery override is active. No theme browsing rewrites
`config.toml`, downloads assets, installs fonts or executes theme content.

Font and appearance edits update open windows, panes and inactive local tabs
through the existing preference owner. Resource changes prepare one font library
on a bounded background worker before publishing. Missing fonts, loading failures
or a 30-second timeout leave the current choices active and show an explanation.
Closing the editor, switching its pane or changing settings cancels stale results.
Size, spacing and palette edits reuse loaded fonts; adaptive palette overrides apply
to both loaded appearances. These changes never reload background images or rewrite
configuration. The existing asynchronous writer persists the overrides.

Reset default saves the configured Fonts values after confirmation; Restore saved
returns to the earlier choices. Individual value resets clear only that override.
Per-face named styles, symbol maps and additional font directories remain in
`config.toml`. No fonts are installed or downloaded by this page.

## Window controls

Open **Customizations → Terminal Appearance → Window controls** to change
**Button size** and **Button spacing** for the current style. These settings
apply to Automexia-owned minimize, maximize/restore and close buttons.
`[presentation.window-controls]` accepts `style = "soft"` (the default),
`"glass"`, `"outline"` or `"circles"`. Each style has its own optional profile,
such as `[presentation.window-controls.glass]`:

| Key | Default | Values / effect |
|---|---|---|
| `size` | `"standard"` | `"compact"`, `"standard"`, `"large"`; changes visible size within the existing click targets. |
| `spacing` | `"balanced"` | `"tight"`, `"balanced"`, `"airy"`; adjusts the horizontal gap at the selected button size. |
| `roundness` | `45` | Integer 0–100 percent; Circles always stays circular. |
| `icon-size` | `"standard"` | `"compact"`, `"standard"`, `"large"`; fits inside the chosen button size. |
| `icon-weight` | `"regular"` | `"fine"`, `"regular"`, `"bold"`. |
| `hover-strength` | `16` | Integer 0–100 percent; pressing adds stronger feedback. |
| `inactive-opacity` | `65` | Integer 0–100 percent; inactive surfaces dim while icons retain readable contrast. |
| `minimize`, `maximize`, `close` | Theme colors | Six-digit RGB icon colors. `maximize` also colors the restore icon. |
| `background`, `border` | Style and theme | RGB or RGBA hex colors; the alpha channel controls opacity. |

**Use config.toml for size** and **Use config.toml for spacing** each clear the
corresponding saved UI override for the current style. An action is available
when that field has a saved override. The field immediately inherits the current
configured value, or the built-in default if omitted, and follows later reloads
of `config.toml`.

Automexia caption controls are the default on Windows, Linux and macOS. On macOS,
`Buttonless` keeps the native resizable frame with its traffic lights hidden.
Explicit `Enabled` or `Transparent` decorations use system controls instead.
Decoration mode is chosen when a window is created; reloading the configuration
or previewing a theme keeps that window’s control ownership. Appearance settings
remain live and do not change platform-native decorations. The UI saves edits per
style, uses the same painter for previews, and never activates window actions from
a preview. Background and border opacity controls edit their RGBA alpha bytes.

## Output presentation

The command palette's **Customizations → Workflow & Output** opens a feature
list; each feature has a separate page for its supported switch and appearance
controls. The Settings shortcut opens the full categorized catalog.
Changes apply across windows, panes and tabs. **Reset all** or a feature's
**Reset to inherit** removes overrides in the selected scope. New themes and all other
customizations can be applied immediately. **Restore saved** optionally saves the
choices from before the most recent reset, replacing changes since then; this
undo point lasts until used or the application exits. Restart loads the latest
saved choices. Appearance resets restore configured colors and styles, or
built-in defaults where none are configured, including configured core switches.
Reset inside an individual value editor still clears that
value's UI override and inherits the current configuration.
**Edit Configuration File** and its existing
shortcut still open the external editor.

```toml
[presentation]
inline-tables = true
output-highlighting = true
output-structure = true
command-output-highlighting = true
kubernetes-highlighting = true
command-timestamps = true
```

| Key | Default | Effect |
|---|---|---|
| `presentation.inline-tables` | `true` | Add borders and compact, readable cells to recognized header tables. Disabled output uses the original terminal grid. |
| `presentation.command-output-highlighting` | `true` | Tint ordinary completed-command output by exit status in Customizations → Terminal output colors. |
| `presentation.output-highlighting` | `true` | Color detected logs, package progress and general statuses, independently of command backgrounds and Kubernetes. |
| `presentation.output-structure` | `true` | Color the shape of ordinary output (headings, facts, lists, action words, sizes, versions, paths, URLs, diffs, diagnostics, prompts) without changing any text. Requires `output-highlighting`. See [Readable output](user-guide/readable-output.md). |
| `presentation.kubernetes-highlighting` | `true` | Color recognized Kubernetes readiness and status rows in Customizations → Kubernetes status colors. |
| `presentation.command-timestamps` | `true` | Show completion timestamps. Disabling this keeps exit status, duration and terminal-owned command metadata. |

**Output structure groups.** `output-structure` can be tuned by group; every
key defaults to `true`, and unknown keys are rejected.

```toml
[presentation.structure]
headings = true
values = true
status = true
diffs = true
emphasis = true
dim-zero = true
icons = true
```

| Key | Effect |
|---|---|
| `presentation.structure.headings` | Headings, list items, labels, action words, subjects, confirmation prompts and the secret or account word of password and login prompts. |
| `presentation.structure.values` | Sizes, durations, versions, paths, URLs, addresses, identifiers, numbers and timestamps. |
| `presentation.structure.status` | `error`, `warning`, `ok`, `✓` and `✗` style status words and symbols. |
| `presentation.structure.diffs` | Added, removed and hunk lines of a unified diff. |
| `presentation.structure.emphasis` | Bold for headings, action words and statuses (never on cells a program already styled). |
| `presentation.structure.dim-zero` | Quiet zero counts (`0 failed`) so counts that matter stand out. |
| `presentation.structure.icons` | A lock, shield or person icon after a password, code or username prompt. Drawn over an empty cell, never part of the terminal's text. Needs `headings`. |

**Command timestamps** customizes the date, time and result independently. Each
can appear before/after the tags or on a row above/below them, aligned left or
right. Components in the same position follow the selected order and separators.
Verified command-information rows wrap without changing terminal text or copied
output. Legacy anchors without a verified blank row keep a safe right-hand lane;
if the clock cannot fit there, only the enabled result details are shown.

Optional overrides under `[presentation.timestamps]`:

| Key | Default | Values / effect |
|---|---|---|
| `date-format` | `"year-month-day"` | `"year-month-day"`, `"day-month-year"`, `"month-day-year"`, `"day-month-name"`, `"month-name-day"`, `"hidden"`. Named months use English. |
| `date-separator` | `"dash"` | `"dash"`, `"slash"`, `"dot"`, `"space"`; numeric dates only. |
| `time-format` | `"24-hour"` | `"24-hour"`, `"12-hour"` with AM/PM, or `"hidden"`. |
| `precision` | `"seconds"` | `"minutes"`, `"seconds"`, `"milliseconds"`. |
| `timezone` | `"recorded"` | Local calendar values captured at completion, or `"utc"` derived from that completion's epoch. No live timezone lookup. |
| `weekday` | `false` | Prefix the date with the English weekday. |
| `zone-label` | `false` | Append UTC or the captured local offset; follows the date if time is hidden. |
| `date-position`, `time-position`, `result-position` | `"right"` | Independently choose `"left"`, `"right"`, `"above-left"`, `"above-right"`, `"below-left"`, `"below-right"`. |
| `order` | `"result-date-time"` | Any of the six permutations of `result`, `date`, `time`, joined with hyphens. |
| `separator` | `"dot"` | `"dot"`, `"space"`, `"pipe"`, `"dash"` between result and clock components sharing a position. |
| `date-time-separator` | `"space"` | The same choices, between adjacent date and time. |
| `show-status`, `show-duration` | `true` | Independent visibility; unknown status uses a neutral symbol and missing duration reads `done`. |
| `show-exit-code` | `false` | Show the shell's reported numeric exit code for every command; `?` means unavailable. |
| `failure-exit-code` | `true` | Name the exit code of a failed command (`×  exit 127`) even while `show-exit-code` is off. It adds the code to a visible result and never shows one that `show-status` and `show-duration` hide; set `false` for the symbol alone. |
| `duration-format` | `"auto"` | `"auto"`, `"milliseconds"`, `"seconds"`, `"clock"` (hours:minutes:seconds.milliseconds). |
| `size` | `"normal"` | `"small"`, `"normal"`, `"large"`, relative to information-tag text. |
| `bold` | `false` | Emphasize completion text. |
| `status-colors` | `true` | Follow the theme's success/failure/unknown accents; false follows normal text. |
| `date-color`, `time-color`, `result-color` | inherited | Independent `#RRGGBB` overrides. Reset removes the UI override. |
| `background` | transparent | Label-only `#RRGGBBAA`; the UI also exposes opacity from 0% to 100%. |

Date/time visibility does not erase captured command metadata or appearance
choices. Result controls remain independent of the date/time switch. Label colors
and backgrounds do not change command-output, log, table or Kubernetes colors.
The live sample uses the terminal's formatter, layout and text styling.

### Command spacing

Add blank lines between commands, below the information bar and above the
completion time in **Customizations → Terminal Appearance → Background &
Spacing**, or in `config.toml`:

```toml
[presentation.spacing]
between-commands = 1          # 0..4 lines above each prompt
below-information-bar = 1     # 0..4 lines between the tags and the command line
above-timestamp = 1           # 0..4 lines above the completion time and result
```

| Key | Default | Effect |
|---|---|---|
| `presentation.spacing.between-commands` | `0` | Separate each prompt from the output above it. |
| `presentation.spacing.below-information-bar` | `0` | Separate the information tags from the path and input lines. Applies only while tags are shown. |
| `presentation.spacing.above-timestamp` | `0` | Separate the completion time and result from what is above them. |

The lines are only drawn. They change nothing the shell writes, sees or
receives, so copied text, scrollback and the terminal size are unaffected, and
full-screen programs are unchanged. Sizes are whole lines; `line-height` changes
the height of every line instead. Nothing is added above the first line in view.

By default the completion time shares the information bar's line, so
`between-commands` and `above-timestamp` describe the same gap and the larger
one applies. Set `time-position`, `date-position` and `result-position` under
`[presentation.timestamps]` to `"above-left"` or `"above-right"` to give the time
its own line with a gap on each side.

All three need prompt marks. Automexia's integration for PowerShell, CMD, Bash,
Zsh and Fish, including inside WSL, provides them. Other shells that emit OSC 133
prompt marks get the space between commands, and output without marks is
unchanged. These settings belong to Automexia; other terminal applications do
not read them.

Open **Inline tables** to choose solid, dashed, dotted, double or no borders,
adjust their weight, and toggle the outer frame, row separators, column separators
and header separator independently. Choose **Alternating backgrounds** for zebra
rows, alternating columns or a checkerboard. Wrapped lines retain their logical
row color. Header, ordinary and alternate cells have separate text/background
colors; border and background colors also have opacity controls. The sample
uses ordinary file data so status highlighting does not mask your choices.
Explicit terminal colors, selection and enabled semantic status colors keep
priority in real output. Disabling inline tables retains these appearance choices.

Configuration equivalents are optional overrides under `[presentation.tables]`:

| Key | Default | Values / effect |
|---|---|---|
| `border-style` | `"solid"` | `"none"`, `"solid"`, `"dashed"`, `"dotted"`, `"double"`. |
| `border-weight` | `"thin"` | `"thin"`, `"medium"`, `"thick"`. |
| `outer-border` | `true` | Draw the table frame. |
| `row-lines` | Follows `banding` | Draw hairlines between data rows. Unset, they are drawn only when `banding` is `"none"`, because alternating rows already separate the rows. |
| `column-lines` | `false` | Draw separators between columns. |
| `header-separator` | `true` | Draw the line beneath the header. |
| `header-bold` | `true` | Use bold header text. |
| `overflow` | `"smart"` | How a value that does not fit its column is shown. `"smart"` shows every value in full: words stay whole, a long word breaks at its natural separators (`/`, `,`, `:`, `-` and similar), and column widths keep the table short; `"wrap"` wraps every value between any two characters; `"truncate"` keeps one line per value and ends a clipped value with `…`. Also under Customizations → Inline tables → Long values. |
| `semantic-colors` | `true` | Tint a status cell and color identifiers, numbers, times, addresses and file paths by their shape. Set `false` for plain text. Explicit terminal colors and selection always win. Also under Customizations → Inline tables → Value colors. |
| `banding` | `"rows"` | `"none"`, `"rows"`, `"columns"`, `"checkerboard"`. |
| `border-color` | Theme outline | `#RRGGBBAA`; alpha controls border opacity. |
| `header-foreground` | Terminal foreground | `#RRGGBB`. |
| `header-background` | Theme raised surface | `#RRGGBBAA`. |
| `body-foreground` | Terminal foreground | `#RRGGBB`. |
| `body-background` | Terminal background | `#RRGGBBAA`. |
| `alternate-foreground` | Body foreground | `#RRGGBB`. |
| `alternate-background` | Theme raised surface | `#RRGGBBAA`. |

`overflow` and `semantic-colors` change only how a table is drawn. The terminal
grid, copy, selection and scrollback keep the original text, so copied values
are never shortened or recolored. Set `overflow = "truncate"` for one compact line
per row, or `"wrap"` for the earlier layout that wraps between any two characters.

The default look is a bold header on a soft band with a clear rule beneath it,
softly alternating rows, a faint frame and no column rules. The rules and stripes
are derived from the active theme, so they stay quiet in light and dark themes.
For the earlier look, which has no alternating rows but draws every rule:

```toml
[presentation.tables]
banding = "none"
row-lines = true
column-lines = true
header-bold = false
```

For a striped table with a dotted frame and your own colors:

```toml
[presentation.tables]
banding = "rows"
row-lines = false
column-lines = false
border-style = "dotted"
border-color = "#60708080"
header-background = "#243848FF"
alternate-background = "#20304080"
```

Open **Information tags** in Customizations to show or hide the prompt tags,
choose one of twelve **Information-bar format** presets, adjust **Space between
tags** from 0% to 300% of the format's normal gap, and use **Context tag
style** and **Context tag background opacity** for shared appearance. Use the
preview's Edit button to select a tag or default role color. Disabling tags
leaves context detection and command metadata intact. Tinted tags use an integer opacity from
0 to 100 percent; Plain removes the tint while retaining readable text. User
colors take precedence over configured colors and built-in anchors. The sheet
checks text contrast against the rendered tag surface.

**Kubernetes tag shows** and **Cloud tags show** (Information tags) choose how
much of a two-part selection an information tag displays. A cloud tag has an
account (AWS profile, Azure subscription or Google Cloud project) and a region;
a Kubernetes tag has a context and a namespace. The default shows the
namespace for Kubernetes and both parts for a cloud tag. A provider's `default`
account is left out whenever a region is available. Each part is shortened on
its own, so a long account or context name never hides the region or namespace
beside it. The accessible name always keeps both parts, whichever the tag
shows, and the choice applies to local and SSH sessions alike. A selection with
only one part shows that part under every choice.

**Git tag marks changes** (Information tags) is off by default. Choose **Tracked
files** or **Tracked and new files** and Automexia runs `git status` for the
session's repository, in the background, and appends `*` to the branch when the
working tree has uncommitted changes. **Tracked files** ignores untracked files,
which keeps the check quick in a large repository. The accessible name always
says `uncommitted changes` or `no uncommitted changes`, so the tag never relies
on the symbol. The check starts only for a repository Automexia already found
and only while the Git branch tag is on. It runs Git read-only (it never writes
the index, never asks for a password and never starts a repository-configured
file-system monitor), is stopped after 1.5 seconds, and is reused for at least
a second, longer for a slow repository. If Git is missing or cannot answer, the
tag shows the plain branch. A WSL distribution's repository shows the plain
branch. Git is found in the absolute folders of `PATH`; Git's own refusal to
read a repository owned by someone else is respected. Design and limits are in
[ADR 0105](adr/0105-opt-in-git-changes-marker.md).

Open **Terminal output colors** in Customizations to enable command backgrounds
and the optional completion pulse. Select a successful, failed, or unknown-exit
sample to edit its RGBA background, including opacity. The separate recognized-output
switch and style control recognized text and backgrounds. Completion labels and
timestamps remain available when backgrounds are off.
Plain paths, empty-result notices and clean shell-exit messages use Information.
Edit its preview to customize text, background and opacity across shells, including
WSL. Explicit application ANSI colours retain priority; unrecognized prose stays neutral.

Detected-log highlighting also controls plain shell and CLI errors, including
`Error from server (NotFound)` from kubectl. These diagnostics use the general
error palette even when Kubernetes status colors are off. The Kubernetes
palette continues to own resource readiness, status and condition rows.

Recognized English APT, dpkg, and tzdata output uses the same general highlighting
in local, WSL, and SSH sessions. In the **Text** and **Text and background** styles,
phase labels use their status color. Package names use the theme's light blue and
incoming versions use light magenta. Repository URLs and previous versions use
a subtler accent, while transfer figures, disk-space figures, and reported times
use the Debug text color. Selection and application-provided ANSI styles take
precedence, and copied text keeps its original wording and spacing. The
**Background** style uses the row's status tint.

Open **Kubernetes status colors** for an independent switch, style and palette.
Select a sample status to edit its text or background. An incomplete `0/1 Running`
row remains a warning; `1/1 Running` is successful. Unknown recognized statuses
stay neutral instead of borrowing a command's successful exit color.

The recognized-output and Kubernetes styles select Text, Background, or Text and
background independently.
Recognized error, warning, success, info and debug text and RGBA background
colors can each be changed. Background style tints all five by default; Text
and background retains the original error/warning-only default backgrounds,
and applies any background colors you explicitly choose for the other three.
A background you have not chosen is a translucent tint in the hue of the theme color
that its status text uses, so it changes with the theme. A color or opacity you set stays as set
when you change theme, and **Reset** returns to the theme's tint.
Highlighting
uses the bounded core classifier; original ANSI colors, inverse video,
selection and hover keep their normal precedence. Command backgrounds never
overlay recognized status rows or inline tables, which own their cell colors.
Complete softwrapped rows share one classification; incomplete or oversized
rows remain neutral. Full-screen and mouse-reporting applications keep their
own colors. Turning a feature off retains its saved appearance choices.

For older configurations, omitted Kubernetes controls inherit the old
`output-highlighting` and `highlight` choices when loaded. Set the new Kubernetes
fields explicitly to make them independent. Private preference schema v5 imports
older choices once and leaves predecessor files unchanged for rollback.

```toml
[presentation.tags]
enabled = true
style = "tinted"
opacity = 12
kubernetes-label = "namespace"       # "context" or "context-and-namespace"
cloud-label = "account-and-region"   # "account" or "region"
git-changes = "off"   # "tracked" or "all" runs `git status` (ADR 0105)
[presentation.tags.colors]
kubernetes = "#48c7ef"

[presentation.highlight]
style = "both"
error-background = "#690c1956"
success-background = "#09572e4e"
[presentation.highlight.colors]
error = "#ff1261"
[presentation.command-output]
success = "#00d08019"
failure = "#f0406019"
neutral = "#5080d019"
pulse = true
[presentation.kubernetes]
style = "both"
[presentation.kubernetes.colors]
warning = "#ffd166"
success = "#06d6a0"
```

In Information tags or either output color page, choose the preview's Edit button,
then select a rendered tag or status directly in the sample. A selected tag's
own color and inherited role-default color have separate rows. Use **Show
hidden/other tags** in the preview when a tag is absent or disabled.
Enter an exact RGB hex
value (or RGBA for a background), then choose Apply, Cancel or Reset by mouse,
Tab/Shift+Tab and Enter; Escape cancels. Apply is unavailable for malformed
input. Reset inherits the current configuration or active palette. The color
editor shows current and draft graphics before saving. Escape returns one level
at a time through the element controls, shared feature controls and feature list.

The installed-extension list is loaded asynchronously. Supported built-in DevOps
controls appear from that inventory in Customizations; disabling a feature retains its
control, while removing the built-in extension removes the entry and its saved
feature override. Packages verified at install time with valid `settings.v1.json`
metadata add one package page, then a separate page for each declared feature.
The feature page saves its enabled preference and declared boolean, choice, and
integer options. Those choices are stored separately in the private, versioned
`state/package-preferences-v1.toml` snapshot. After a confirmed uninstall and
successful inventory refresh, its pages and saved choices disappear. An
unavailable inventory does not imply
uninstall. Package controls save preferences only: they do not execute package
components, grant provider permissions, or activate protected integrations.
On refresh, extracted content is checked against its stored receipt and content
digest; this does not renew publisher signature trust after local profile tampering.

## Renderer and keyboard

| Key | Values / default | Notes |
|---|---|---|
| `renderer.backend` | platform backend / native default | Metal on macOS, Vulkan on Linux, WGPU umbrella elsewhere. Availability depends on compiled features. |
| `renderer.strategy` | `Events` or `Game` / `Events` | Event-driven rendering avoids continuous idle work. |
| `renderer.disable-unfocused-render` | bool / `false` | Stop repainting unfocused windows; may delay purely visual idle updates. |
| `renderer.disable-occluded-render` | bool / `false` | Stop repainting fully occluded windows. A minimized window is not repainted on Windows, macOS or X11, whatever this says; Wayland does not tell an application that it is minimized. |
| `renderer.use-cpu` | bool / `false` | Experimental solid-quad/glyph fallback; image overlays, filters, advanced underlines, and rounded corners are not fully equivalent. Linux also switches to it on its own when Vulkan cannot start; see below. |
| `renderer.filters` | filter array / `[]` | WGPU-only shader filters. Treat third-party shader code as untrusted review input. |
| `keyboard.disable-ctlseqs-alt` | bool / macOS true, others false | Use conventional Alt/Option word sequences instead of modified control sequences. |
| `keyboard.ime-cursor-positioning` | bool / `true` | Place the Input Method Editor popup at the live cursor. |
| `keyboard.forward-to-ime-modifier-mask` | modifier array / all four | Modifier set eligible for macOS IME forwarding. |

### Linux without Vulkan 1.3

The native Linux renderer needs the Vulkan loader (`libvulkan.so.1`) and a driver
that offers Vulkan 1.3 for the window. Many virtual machines, containers, remote
desktop sessions and older GPUs have neither. Automexia then starts with the CPU
renderer, keeps the window opaque, and prints one line to standard error that
names the reason. Nothing in your configuration or system is changed.

To get GPU rendering back, install or update the Vulkan driver your distribution
ships for your GPU. To stay on the CPU renderer and skip the GPU check at
startup, set:

```toml
[renderer]
use-cpu = true
```

## Titles and developer logging

| Key | Type / default | Notes |
|---|---|---|
| `title.placeholder` | string/none / triangle marker | Initial/fallback tab title marker. |
| `title.content` | template string / platform-specific | Inherited title template using title/path/program data. |
| `developer.log-level` | string / `OFF` | Overridden by `AUTOMEXIA_LOG_LEVEL`. |
| `developer.enable-log-file` | bool / `false` | Persist logs under the product root. Logs can contain paths; redact before sharing. |
| `developer.enable-fps-counter` | bool / `false` | Diagnostic renderer counter. |

A title that a program sets is kept up to 1000 characters, and so is the title
built from `title.content`. The rest is dropped.

## Themes and colors

A named theme lives at `themes/<name>.toml`. The built-in themes need no file:
`aurora-night`, `solar-dusk`, `forest-operator`, `arctic-glass`, `arctic-day`,
`obsidian-mist`, `catppuccin-mocha` and `catppuccin-latte` load by name. A file
with one of those names in `themes/` takes their place, and a broken one is
reported instead of falling back to the bundled palette. `theme`,
`adaptive-theme`, platform overrides and named profiles all look a name up this
way. Dots are part of a name (`theme = "solar.v2"` reads `themes/solar.v2.toml`),
a trailing `.toml` is accepted, and `"team/dark"` reads a subfolder.

A theme may set only some colors. The others take the default dark palette, or,
when its `background` is light, the colors of `arctic-day`, so a small light
theme does not get white tab titles or near-white text. The `dim-*` colors and
`light-foreground` follow your own colors when left out.

```toml
[colors]
background = "#00111f"
foreground = "#d9e7f2"
cursor = "#2df0a0"
selection-background = "#164b70"
selection-foreground = "#ffffff"
```

Supported `[colors]` keys are:

```text
background, foreground, black, red, green, yellow, blue, magenta, cyan, white,
light-black, light-red, light-green, light-yellow, light-blue, light-magenta,
light-cyan, light-white, dim-black, dim-red, dim-green, dim-yellow, dim-blue,
dim-magenta, dim-cyan, dim-white, dim-foreground, light-foreground, cursor,
vi-cursor, tabs, tabs-active, selection-background, selection-foreground,
split, split-active, search-match-background, search-match-foreground,
search-focused-match-background, search-focused-match-foreground,
hint-foreground, hint-background
```

`cursor` colors the terminal cursor, unless a program sets its own with OSC 12.
`vi-cursor` colors it while that pane is in Vi mode (a program's OSC 12 colour
does not apply there), and it follows the pane: another tab or split that is not
in Vi mode keeps `cursor`. The trail cursor effect uses the same colour.

Colors accept six ASCII hexadecimal digits (`RRGGBB`) or eight (`RRGGBBAA`),
with an optional leading `#` and either letter case. Alpha defaults to opaque.
Whitespace, extra markers and Unicode lookalike digits are rejected. Conversion
inspects at most nine input bytes before rejecting oversized values; errors never
echo the input. Failed theme reload retains the last working configuration.
Semantic DevOps identities retain their distinct anchor
hues and apply contrast correction against the context background; user theme
colors still own terminal ANSI output, search, and selection precedence.

Some programs and themes paint text too faint to read, such as dark blue on
black or SGR 2 on a gray. `minimum-contrast = 4.5`, or **Settings > Appearance >
Minimum text contrast**, lightens or darkens such text and its underlines until
it reaches that ratio against its own cell, keeping the hue. Backgrounds, emoji,
box-drawing, block, braille and Powerline characters, and text painted in its
background's own color stay as they are. It is off (`1`) by default.

### Light or dark, as programs see it

Programs that pick their own palette, such as editors and TUIs, can ask the
terminal whether it is light or dark. Automexia answers `CSI ? 996 n` with
`CSI ? 997 ; 1 n` (dark) or `CSI ? 997 ; 2 n` (light), and a program that sets DEC
private mode 2031 (`CSI ? 2031 h`) is told again whenever a theme change moves the
window between the two. The answer comes from the default background of the theme
in effect, built in or your own, by the same rule the Theme Gallery uses for a
theme's light or dark label (Rec. 709 brightness above one half is light), so the
two always agree. It describes the window's palette: a program that changes its
own colors with OSC 11 does not change it, and with per-profile themes the answer
follows the theme currently shown. Nothing is sent unless a program asked.

### Size changes

A full-screen program can ask to be told when the terminal changes size, instead of
waiting for a signal or polling. `CSI ? 2048 h` turns on in-band size reports: the
terminal answers at once with `CSI 48 ; rows ; columns ; height ; width t`, where
the first pair counts cells and the second pair is the text area in pixels, and
sends the same report again whenever the grid or the font size changes while the
mode stays on. The pixel values are `0` before the cell size is known. `CSI ? 2048 l`
stops the reports, `CSI ? 2048 $ p` asks whether they are on, and a full reset turns
them off. Nothing is sent unless a program turned the mode on.

### Status reports

Programs that probe the terminal before relying on it get an answer instead of a
timeout. `CSI 6 n` reports the cursor position, relative to the top margin while
origin mode is set so the reply can be sent straight back as a cursor move, and
`CSI ? 6 n` (DECXCPR) reports the same position followed by the page, which is
always `1`. The other DEC private status requests describe hardware a terminal
window does not have: no printer (`CSI ? 15 n`), locked user-defined keys
(`CSI ? 25 n`), a keyboard of unknown language (`CSI ? 26 n`), no locator
(`CSI ? 55 n` and `CSI ? 56 n`), no macro space (`CSI ? 62 n`), a zero macro
checksum that echoes the request id (`CSI ? 63 ; id n`), no communication errors
(`CSI ? 75 n`) and a single session (`CSI ? 85 n`). Requests the terminal does not
know are ignored, and nothing is sent unless a program asked.

Two more questions are answered. `CSI 19 t` asks for the screen size in
characters and gets `CSI 9 ; rows ; columns t`. A terminal window cannot see the
monitor, so the numbers are the text area, the same as `CSI 18 t` reports with
`CSI 8`. `CSI ? 4 m` asks which `modifyOtherKeys` level is active and gets
`CSI > 4 ; level m`, the same shape as the command that sets it: `0` until a
program turns it on with `CSI > 4 ; 1 m` or `CSI > 4 ; 2 m`. The other key
modifier resources are not modelled and their queries are ignored.

## Hints

Hints discover URLs/paths without executing terminal text as a shell command.
The default rule recognizes hyperlinks, local-looking paths and file positions
such as `src/main.rs:42:7`, and opens them with `Ctrl+Alt+O`. URLs and plain
documents and folders go to the platform handler; code, scripts, programs and
positions go to an editor, so a clicked link never runs anything.
Keyboard labels now select for review; Enter performs the configured action.
Tab/Shift+Tab navigate, Ctrl+Shift+C copies, Left/Right inspect long destinations,
and Escape returns without shell input. See [keyboard hyperlinks](user-guide/hyperlinks.md)
for default-opener safety, stale-capture behavior and resource limits.

```toml
[hints]
alphabet = "jfkdls;ahgurieowpq"

[[hints.rules]]
regex = "https://[^ ]+"
hyperlinks = true
post-processing = true
persist = false
action = "Copy"
mouse = { enabled = true, mods = ["Alt"] }
binding = { key = "O", mods = ["Control", "Alt"], mode = [] }
```

Built-in actions are `Open`, `Copy`, `Paste`, `Select`, and
`MoveViModeCursor`. A command can be a string or `{ program, args }`, but matched
terminal content is hostile input: prefer `Open`, which uses exact platform
handler arguments without shell interpretation.

### Editor for file positions

`Open` sends a `file:line` link to the editor that
[`amx edit`](user-guide/edit-file.md) uses: VS Code, unless `editor` in
`amx.toml` names another or disables it. To use any other editor, set
`open-file` under `[hints]`:

```toml
[hints]
open-file = { program = "zed", args = ["{file}:{line}:{column}"] }
```

| Key | Meaning |
|---|---|
| `program` | A program name found on `PATH`, or a full path. A relative path is refused. |
| `args` | At most 16 arguments of up to 1,024 bytes. `{file}`, `{line}` and `{column}` are replaced in each one. When none contains `{file}`, the file is added last. |
| `terminal` | `true` for an editor that runs in the terminal. It opens in a new split. Defaults to `false`. |

```toml
[hints]
open-file = { program = "nvim", args = ["+{line}"], terminal = true }
```

The program is started with exactly these arguments, without a shell. Name the
editor itself rather than `sh`, `cmd` or `powershell`: a shell would read a file
name as code. On Windows, give a `.cmd` launcher with its extension (for example
`code.cmd`); it cannot be a `terminal = true` editor. In a WSL pane a terminal
editor runs inside that distribution with the Linux path, and a desktop editor
receives the Windows path. Give a full path when a desktop-launched Automexia
does not see your shell's `PATH`.

## Custom bindings

The classic `[bindings].keys` table remains supported. Typed compatibility
configuration selects a profile independently and layers exact entries after it:

```toml
[keyboard]
binding-profile = "ghostty-1.3"
binding-strict = true

[bindings]
keybinds = [
  "ctrl+shift+t=new_tab:inherit",
  "ctrl+x>ctrl+s=write_screen_file:copy,plain",
  "ctrl+u=unbind",
]
```

Profiles are `automexia` (the implicit default), `ghostty-1.3` (pinned), and
`ghostty` (a visible moving alias). Typed lines support logical, physical, and
named keys; sequences; tables; chains; scopes; performability; consumption; and
explicit unbinds. Compilation is bounded and atomic. Strict errors reject the
candidate registry, so reload keeps the complete last-known-good profile,
shortcuts, palette hints, and OS global hotkeys.

Legacy `[bindings].keys` entries still accept `key`, `with`, `action`, `esc`,
and `mode`. A valid legacy user entry replaces its exact classic trigger;
invalid or unknown actions are reported and do not erase a default. Full syntax,
limits, migration, rollback, and generated inventories are in
[Ghostty keyboard compatibility](GHOSTTY-KEYBOARD-COMPATIBILITY.md) and
[Keyboard and input reference](KEYBOARD.md).
## Platform-specific overrides

Base settings load first; the active platform table selectively overrides
`shell`, `theme`, supported `window`, `navigation`, and `renderer` fields and
appends `env-vars`:

```toml
[platform.windows.shell]
program = "pwsh"
args = ["-NoLogo"]

[platform.linux.window]
decorations = "Enabled"

[platform.macos.renderer]
backend = "Metal"
```

Only fields represented by the platform override schema are accepted there.
Top-level cursor, fonts, bindings, hints, panel, and developer settings remain
shared. Navigation safety clamps run after the platform merge.

A value that only macOS has, such as the `Metal` backend or the `NativeTab`
navigation mode, may be named in a `[platform]` table of a file that is shared
between computers. Other systems ignore it.

## Session recovery

`[session-recovery]` accepts `enabled` (default `true`), `startup-prompt`
(`smart`, `always`, or `never`; default `smart`), `save-history` (default `true`), and
`excluded-profiles` (default `[]`). Workspace snapshots use a separate private
versioned store, not the preferences file. See [session recovery](user-guide/session-recovery.md)
for profile keys, startup choices, limits and SSH behavior.

## WSL

`[wsl]` accepts `keep-warm` (default `true`) and
`keep-warm-after-close-minutes` (unset by default), both for Windows only. WSL
stops a distribution seconds after its last process exits, and starting it again waits
for its init system and your login session. With keep-warm on, Automexia keeps
one distribution running in the background, so `wsl` skips that wait, including
the first time and after you close and reopen Automexia:

- As soon as Automexia opens, it starts the distribution you used in Automexia
  in the last 14 days, or else WSL's default distribution. Opening a WSL profile
  or tab, or running a plain `wsl` at an integrated PowerShell or CMD prompt,
  switches it to the distribution you used.
- A small background helper, `automexia.exe --automexia-wsl-warm-up`, keeps that
  distribution running after Automexia closes. It runs at low priority and
  ends when you sign out, run `wsl --shutdown`, turn keep-warm off, or reach
  the [time after closing](#time-after-closing), if you chose one. It closes
  for Automexia upgrades and starts again afterwards. A `wsl --shutdown` typed at an integrated PowerShell prompt ends it, and the
  hidden `wsl.exe` process it keeps, before the command runs, and nothing warms
  WSL again until you next use WSL in Automexia.
- The installed version also starts the helper when you sign in to Windows, if
  you opened Automexia with keep-warm on in the last 14 days.

Nothing starts when no WSL distribution is registered.

```toml
[wsl]
keep-warm = false
```

Setting `keep-warm = false` stops the helper and Automexia's own keep-alive
process when the configuration reloads, and stops recording WSL use. A running distribution
keeps using memory, so turn this off if you prefer WSL to stop when idle. See
[slow `wsl` launches](TROUBLESHOOTING.md#wsl-takes-a-long-time-to-open) for
what keep-warm does and does not change.

### Time after closing

By default WSL stays ready until you sign out. If you would rather have its
memory back some time after you close Automexia, choose **Keep WSL running
after closing** in **Settings > Shell**: until sign-out, 4 hours, 1 hour,
15 minutes, 5 minutes or stop on close. For another time, set the minutes:

```toml
[wsl]
keep-warm-after-close-minutes = 30
```

- The time starts when no Automexia is open, and starts over if you open one.
  The helper looks once a minute, or every ten seconds for `0` (stop on
  close), so it can take that much longer.
- Automexia then lets go of WSL and does nothing else. WSL stops on its own
  soon after unless another program uses it, such as another terminal. Linux
  programs you left running in the background stop with it, and the next `wsl`
  waits for WSL to start.
- When the helper starts at Windows sign-in, the time counts from sign-in.
  With `0`, nothing is warmed at sign-in.
- A choice made in Settings is saved in `state/wsl-after-close-v1` under the
  Automexia root and wins over `config.toml`. **Reset** removes it.
- A version of Automexia without this key cannot read a `config.toml` that
  sets it, so remove the key before you go back to one.

### WSL resource profiles

On Windows, **Settings > Shell** shows the WSL version, how many distributions
are running and what keep-warm does, and offers three profiles for the memory
WSL holds while it runs. No profile stops WSL or changes keep-warm, so
`wsl` opens as quickly as before. These are not keys of `config.toml`: a
profile writes WSL's own settings to `%UserProfile%\.wslconfig`, which apply to
every WSL 2 distribution you have, Docker Desktop's included.

| Profile | What it writes | Choose it when |
|---|---|---|
| Balanced | `autoMemoryReclaim=dropCache` under `[experimental]` | You want WSL to give cached memory back when idle. Recent WSL does this by default, so it changes little there. |
| Fast | `autoMemoryReclaim=disabled` under `[experimental]` | You repeat builds or searches and have memory to spare. |
| Low memory | As Balanced, and `memory` under `[wsl2]`: the size in **Low memory limit** | WSL takes memory your Windows programs need. |

**Low memory limit** is that size, in whole gigabytes from 1 GB to the PC's
memory. Automexia reads the memory of the PC it runs on and suggests a quarter
of it, at least 2 GB: 2 GB on an 8 GB PC, 4 GB on a 16 GB PC, 16 GB on a 64 GB
PC. Use `-` and `+` or type a number. Picking a size writes nothing until you
apply the profile, and **Reset** goes back to the suggestion. On a PC with less
than 6 GB a quarter is no lower than WSL's own limit, half of the memory, so
pick a size before applying Low memory.

A memory limit that is too low for your builds or containers makes them swap,
or Linux stops them. A picked size replaces the limit in the file. Without one,
Low memory keeps a lower limit that you set yourself. Balanced and Fast take
back only a limit that a profile wrote, and restore the one it replaced.

- Automexia shows what a profile writes and waits for you to confirm it. It
  changes only those settings and keeps comments, other settings, line endings
  and encoding as they were.
- **Undo** puts the file back exactly, as long as it has not been edited since.
  The earlier contents are kept in `state/wsl-profile-v1.json` under the
  Automexia root.
- A change applies when WSL next starts. With keep-warm on, WSL keeps running,
  so run `wsl --shutdown` to apply it now; that closes your running WSL
  programs. Automexia never restarts WSL for a profile.

A greyed row says why profiles cannot be used: the computer does not run
Windows, no distribution is installed, WSL is older than 2.0.0 (run
`wsl --update`), or Automexia cannot rewrite `.wslconfig` safely, for example
because it is a link, is not UTF-8 or UTF-16 text, or is larger than 64 KiB.
Nothing about profiles runs until you open Settings. See
[ADR 0116](adr/0116-wsl-resource-profiles.md).

## Check a configuration file

`automexia config check` says whether a configuration file loads. It opens no
window, imports no legacy configuration and writes nothing, so it is safe to
run before copying a file into place or after editing one:

```text
$ automexia config check
Checking /home/example/.config/automexia/config.toml
warning: `window.opactiy` is not a setting this version reads
Result: Automexia loads this file, with 1 warning.
```

Without a file name it checks the file Automexia loads. With
`automexia config check <FILE>` it checks another file, looking up named themes
in the configuration directory as loading that file there would.

It reports:

- an error when Automexia would not load the file: TOML that does not parse, a
  value of the wrong type or outside its range, an invalid `env-vars` entry or
  key binding, or a named theme that is missing;
- a warning for each setting that nothing reads, such as a misspelt key, which
  loading otherwise ignores. Entries inside lists, such as `[[hints.rules]]`,
  are not examined;
- a warning when the [agent workspace](user-guide/agent-workspace.md) would not
  use its `[agents]` table.

The exit status is `0` when the file loads, or when there is none, and `1` when
it would not load. `--strict` also exits with `1` when there is a warning, for
use in scripts.

## Runtime reload

Bind the stable `ReloadConfig` action if you want an explicit reload shortcut:

```toml
[bindings]
keys = [
  { key = "F5", with = "control | shift", action = "ReloadConfig" },
]
```

Reload parses and prepares a complete replacement before swapping it into the
application. A malformed, unreadable, oversized, or invalid-theme candidate is
reported while every window keeps the last known-good configuration. Some
launch-only settings affect newly created sessions/windows rather than a live
PTY.

## Migration and coexistence

If no Automexia config exists on v0.4 startup, bounded migration can import
Rio's `config.toml`, custom themes, and known extension activation markers.
Automexia never modifies Rio data, copies logs/caches/executable content, or
installs a `rio` alias. Existing Automexia files win. See
[Rio configuration migration](MIGRATION.md).

## Related references

- [Keyboard and input](KEYBOARD.md)
- [CLI and automation](CLI-REFERENCE.md)
- [Shell integration](SHELL-INTEGRATION.md)
- [Liquid Hacker UX](LIQUID-HACKER-UX.md)
- [Architecture](ARCHITECTURE.md#configuration-transaction)

## Named terminal profiles

[Named Profiles](user-guide/profiles.md) layer typed launch and presentation
settings over configuration. The optional `[profiles]` table has `version = 1`
and `[[profiles.profiles]]` entries. Private visual overrides live separately in
`profiles/profiles-v1.toml`; they replace matching configuration IDs. Environment
entries are variable-name references and never contain saved values. See
[ADR 0093](adr/0093-named-terminal-profiles.md) for ownership and compatibility.

## Terminal output permissions

Terminal output cannot read or clear the desktop clipboard, and cannot replace
it unless you allow that. A program that asks to read it, such as Neovim's `"+p`
over SSH, gets an empty reply at once instead of waiting. Copy and paste with
the explicit actions or their keyboard shortcuts.

Programs such as tmux and Neovim, also over SSH, copy with a sequence called
OSC 52. To let them, turn on Settings > Terminal & Output > Let programs copy to
the clipboard, or set:

```toml
program-clipboard-write = true
```

The change applies to open terminals at once. While it is on:

- A program can only replace the clipboard with text. It cannot read it, so
  paste with Automexia's own action.
- Only the pane you are using counts: the active pane and tab of the focused
  window. Requests from other panes and from background windows are dropped, not
  queued.
- Empty or unreadable requests are ignored, so output cannot clear the
  clipboard. One request holds at most about 750 KB of text.
- The primary selection (`p` and `s` targets) exists on Linux only; those
  requests do nothing on Windows and macOS.

Anything that can print to the pane you are using can then replace your
clipboard, including a remote host or a file you `cat`. Check text before you
paste it into another application.

The device report (`CSI c`) lists clipboard access (`52`) only while this is on,
so programs that ask know whether copying works. Restart a program that asked
before you changed the setting. Automexia does not claim selective erase, which
it does not implement. In tmux, copy mode reaches the clipboard with tmux's
default `set-clipboard external`; programs running inside tmux also need
`set -g set-clipboard on`.

Unfinished Kitty image uploads share a per-terminal limit of eight transfers and
64 MiB of retained payload capacity. An upload idle for ten seconds expires even
without further output. Completion, rejection and terminal reset release its
retained input. Decoded images retain their separate storage limits.

Desktop notifications requested by output (OSC 9 and OSC 777) appear only
while the window that received the output is unfocused. Output in the focused
window never raises one, whichever tab or pane it comes from. An OSC 9 notification
body is everything after `9;`, semicolons included. ConEmu's numbered OSC 9
forms are not notifications: `9;4` is a progress report, and the others (for
example the `9;9` working-directory report some prompts send) are ignored
rather than shown as a notification whose text is a number. To turn
notifications off, use Settings > Terminal > Program notifications, or:

```toml
[notifications]
from-output = false
```

`from-output` also covers what a program says through
[program status](guide/terminal-experience.md#program-and-agent-status) and the
attention a bell asks for. Alerts about long commands come from Automexia's own
shell integration, so they have their own settings. They are also in Settings >
Terminal:

```toml
[notifications]
command-finished = true
command-finished-after-seconds = 30
```

Titles are limited to 256 characters and bodies to 2048, and control
characters are removed. Markup is shown as text: Windows toasts and Linux
notification servers that render body markup never interpret it. At most three
notifications are sent in any five-second window; further requests in that
window are dropped.

On Windows, notifications appear for installed copies. The installer's Start
menu shortcut registers the application ID that notifications use; a copy run
without installing has no registered ID, so Windows does not show them.
See [ADR 0111](adr/0111-output-desktop-notifications.md) for the policy and
its ownership.

## Automatic update checks

Automexia can ask once a day whether a newer release is published, and shows one
desktop notification when there is one. It installs nothing. It asks you once
whether to do this and stays off until you say yes. You can change the answer in
Settings > Advanced > Check for updates automatically, or set it here, which
also means you are not asked:

```toml
[updates]
check-automatically = true
```

While in-app updates are being completed, the check also needs
`AUTOMEXIA_UPDATE_PREVIEW=1`, and neither the question nor the setting is shown
without it. See
[Updating](UPDATES.md#checking-automatically).

## Agent workspace

Automexia can follow the AI coding agents that run in your panes (Claude Code
and Codex), show whether each one is working, waiting for you, finished or
failed, and let you approve or deny a risky command in one place. It is an
optional extension and is off until you turn it on, either in Extensions in the
command palette or here:

```toml
[agents]
enabled = true
on-error = "defer"
checkpoints = true
```

Your choice in Extensions wins. Until you use that switch, `enabled` decides, so
an existing configuration keeps working. If you turned it off in Extensions and
later want the file to decide again, remove the extension's `disabled` marker
from `extensions/automexia.agent-workspace/` in your configuration directory.

Turning it on adds five environment variables to panes that start afterwards.
It installs nothing into an agent's own settings: run
`automexia agent hooks install --agent claude-code` (or `codex`) for that, and
`automexia agent hooks uninstall` to remove exactly what it added. Panes that
were already open keep their old environment, so open a new pane after turning
the setting on.

The `[agents]` table belongs to the agent workspace extension. The terminal
keeps it as written and the extension reads it with its own strict schema, so a
misspelt key such as `on_error` is reported instead of silently ignored. A table
that does not fit leaves the workspace off, logs the reason, and shows it in
`automexia agent status`; the rest of your configuration still applies.

With `on-error = "defer"` an agent behaves as if Automexia were not there
whenever Automexia is not running, cannot be reached, or does not answer in
time. With `"deny"` every gated call is blocked in those cases, so a board must
be running whenever an agent works.

The rule file that answers approvals for you lives in the configuration
directory as `agents/rules.toml`; `automexia agent rules init` writes a
commented starter. The audit log (`audit/`) and the files hooks use to reach the
board (`spool/`) are runtime state in an `agents` folder of their own. On Linux
that is the XDG state directory (`~/.local/state/automexia/agents`), so dotfile
managers that track `~/.config` do not pick them up. On Windows and macOS it is
the per-user application folder that holds the configuration. With
`AUTOMEXIA_CONFIG_HOME` set, it is `agents` inside that directory. See the
[agent workspace guide](user-guide/agent-workspace.md) for use and the rule
reference, and [ADR 0102](adr/0102-agent-workspace.md) for the design.
