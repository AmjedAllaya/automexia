# Keyboard hyperlinks

Status: implemented in source. Native desktop, browser-handler latency and
screen-reader verification remain separate platform gates.

Press **Ctrl+Alt+O** to review links in the selected pane's visible output,
including scrolled history. This uses the existing configured hint rule.

| Key | Action while reviewing links |
|---|---|
| Tab / Shift+Tab or Down / Up | Select the next / previous link, wrapping at the ends |
| Displayed letter or number label | Select that link without opening it |
| Enter | Perform the selected rule's action; the default opens the link, in the editor for code and scripts |
| Left / Right | Inspect successive portions of a long destination |
| Ctrl+Shift+C; Command+C on macOS | Copy the exact destination without closing the review |
| Backspace | Remove a partial label |
| Escape or Ctrl+C | Return to the shell without sending input |

The destination card shows the actual URI, not only its displayed label. The
focused link is underlined; short keyboard labels stay within the pane without
overlapping. Where a complete label cannot fit, Tab still reaches its link and
the destination card shows the selected label. The
card moves between the top and bottom to avoid the selected rows where space
permits. Narrow windows shorten labels visually; Left/Right inspect the target
and copying retains its full value. A very short window cannot display the full
card; Escape remains available. No animation is needed.

Output changes, pane changes, scrolling, resizing or losing focus dismiss the
captured review rather than reassigning a label to a new target. Reopen it with
Ctrl+Alt+O. A mouse click/wheel dismisses review and is consumed, so it cannot
accidentally paste or activate a covered pane. Normal modifier-click opening is
unchanged outside keyboard review. Table/image/search surfaces retain their
own input; this feature does not rewrite terminal cells or selection.

## See where a link goes

A hyperlink can print any text, so Automexia shows its address while the pointer
rests on it, on one line at the bottom left of the pane (at the top left when the
pointer is near the bottom). The line also names the click that opens it, or says
that the address is not opened because it is unsafe.

Addresses that are written out on screen, such as a plain URL or a file path,
show the same line while you hold the keys that highlight them: **Alt**, or
**Command** on macOS.

The address is shown as it is. Characters that cannot be seen, or that reorder
the text around them, appear as percent escapes. An address too long for the
pane keeps its host; a host that is too long keeps its end, which is the part
that says who owns it.

To turn this off, set `mouse.enabled = false` on the rule, or `rules = []` under
`[hints]`, which also turns off mouse and keyboard link opening.

## What the default rule matches

Outside OSC 8 links, the default rule finds URLs with a known scheme and local
file paths (`/abs`, `./rel`, `../rel`, `~/x`, `$VAR/x`, `.hidden/x`, and bare
relative paths such as `src/main.rs`). Text around a match is not part of it:

- A URL does not end in `.` or `,`, and unbalanced closing brackets are left out.
- A path does not end in sentence punctuation (`:` `.` `;` `!` `?`), so
  `See /etc/hosts.` opens `/etc/hosts`. The dots of a final `.` or `..` segment
  are kept, so `cd ../..` still matches in full.
- A path does not include trailing spaces. Full-screen programs often leave blank
  cells after a path, and those cells are no longer opened as part of its name.
- A path may contain single spaces (`/tmp/my notes/a.txt`), but a space that
  follows `:` `;` `!` or `?` ends it.

The pattern follows the one in Ghostty's `src/config/url.zig` and is kept in step
with it, apart from the file positions below. Rules you list under
`[[hints.rules]]` replace the default rule.

## Open a file at a line

Compilers, test runners, linters and `grep -n` print positions. Activating one
opens that file at that line in your editor:

- `path:line` and `path:line:column`, such as `src/main.rs:42:7`,
  `./main.c:3` or `main_test.go:12`. Text after a further `:` is ignored.
- `path(line)` and `path(line,column)`, such as `src/app.ts(3,9)`.

A file name without a folder is recognised when it has an extension. The
`name(line)` form of such a name needs `: message` after it, so that code such as
`console.log(1)` is left alone.

The editor is the one [`amx edit`](edit-file.md) uses, VS Code by default, or
your own `open-file` command. See
[configuration](../CONFIGURATION.md#editor-for-file-positions).

A position opens only an existing regular file on this computer:

- A relative path is looked up in the folder the shell reports. Without shell
  integration, Linux and macOS use the running program's folder, and otherwise
  the folder the pane started in. A compiler that prints paths relative to
  another folder, such as a workspace root, is not guessed at.
- Positions never go to the platform's default handler, which would run a script.
- Nothing is opened for a remote or nested remote shell, or for a path on
  another computer such as a Windows network share.
- In a WSL pane the Linux path is translated for Windows. `~` and `$VAR` are not
  expanded there.

If nothing can be opened, Automexia says so in a warning. Linux and macOS report
a missing editor only when the desktop returns an error. Formats that do not put
the line beside the path, such as Python's `File "name.py", line 3`, are not
recognised.

## What opening a path does

Activating a link never runs a program or a script that the output names.

| The link names | What opens |
|---|---|
| A folder | Your file manager (Finder reveals it) |
| A document: text, log, Markdown, JSON, YAML, TOML, XML, a web page, picture, PDF, audio, video, or a `.docx`, `.xlsx`, `.pptx` or OpenDocument file | The system's default application |
| Any other file, such as source code, `.bat`, `.exe`, `.ps1`, `.py`, `.sh`, a file without an extension | Your [editor](../CONFIGURATION.md#editor-for-file-positions); with file opening disabled, its folder |
| A name that does not exist here | Nothing; a warning says so |

This applies to plain paths and to `file://` links, including OSC 8 links. A
symbolic link counts as a document only when its target is one too. To run a
program, type its command.

## Safety and limits

Explicit OSC 8 destinations retain their punctuation exactly, including any `;`
in the URI, which the terminal keeps whole instead of cutting at the first one. The default opener
accepts recognized URL schemes, local-looking paths and file positions, rejects controls, bidi
formatting, credential-bearing URLs, unrecognized schemes, option-like targets
and nonlocal `file://` authorities. Rejected destinations are marked copy-only.
Remote file links are not interpreted as local paths; use the remote tool itself.
Configured custom handlers retain their explicit authority: review them before
using untrusted output. No key in review adds Enter to the shell.

Opening uses the existing host OS handler: Windows ShellExecuteW, macOS `open`,
or Linux/BSD `xdg-open`. WSL runs inside the Windows host and uses its handler;
there is no automatic guest-file download. Paths printed in a WSL pane are
translated to their Windows spelling. Launch failures
remain content-free diagnostics, not a guaranteed success notification. Copy
does not invent a success badge when the platform clipboard returns no status.

Capture is limited to 256 links, 4 KiB per destination, 256 KiB destination
payload and 256 Ki visible cells. An exact cell snapshot retains at most 2 MiB
of packed cells plus 256 KiB of extras payload and bounded container overhead.
Logical regex buffers are limited to 16 KiB; matches exceeding limits are
omitted. Regex matching has retry and stack ceilings. There is no idle scan,
background service, persistence, network prefetch or added dependency.

## Customize or disable

Edit the existing `[hints]` rule's `binding` to change Ctrl+Alt+O; set its
`binding` to none by omitting the field from an explicit rule to keep only mouse
interaction. `rules = []` under `[hints]` disables hints. See
[configuration](../CONFIGURATION.md#hints) for exact syntax and custom actions.
Keyboard label selection now requires Enter before action; this intentional
change prevents a typed label from silently opening a misleading destination.

See [ADR 0061](../adr/0061-keyboard-hyperlink-review.md) for ownership and tests.
