# Third-party notices

Automexia Terminal is MIT-licensed, but it includes the following separately
licensed components. Their licenses apply only to the identified files.

## Rio and inherited engine sources

The inherited Rio, Sugarloaf, Corcovado, Teletypewriter, and related engine
sources retain their upstream MIT notices. See `LICENSE`, `NOTICE.md`, and the
crate-local license files.

## Ghostty-derived code

Parts of the engine were ported from, or closely follow, Ghostty
(https://github.com/ghostty-org/ghostty), which is licensed under the MIT
license reproduced below. That license applies to the identified parts and to
nothing else in Automexia.

- `sugarloaf/src/grid/shaders/grid.metal` and `grid.wgsl`: the full-screen vertex,
  cell background and (Metal) cell text shader logic, ported from Ghostty's
  `src/renderer/shaders/shaders.metal`.
- `rio-fonts/src/nerd_font.rs`: the Nerd Font glyph constraint table and the
  scaling and alignment logic, ported from `src/font/nerd_font_attributes.zig` and
  `src/font/face.zig`. Ghostty generates that table from the `font-patcher`
  metadata of Nerd Fonts (https://github.com/ryanoasis/nerd-fonts), whose source
  code is licensed under the MIT license, Copyright (c) 2014 Ryan L McIntyre.
- `rio-backend/src/config/hints.rs`: the default URL and path matching pattern,
  derived from `src/config/url.zig`.
- Other files cite Ghostty in their comments where they follow its design, for
  example Kitty graphics placeholder placement in `rio-vt/src/ansi/kitty_virtual.rs`,
  font fallback and variation handling under `sugarloaf/src/font/`, and image
  layering in `sugarloaf/src/renderer/`. This notice applies to them as well.

```text
MIT License

Copyright (c) 2024 Mitchell Hashimoto, Ghostty contributors

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## RustCrypto InOut

`third-party/inout/` contains a modified copy of InOut 0.2.2, licensed under
MIT OR Apache-2.0. Both original licenses are included in that directory;
`UPSTREAM.md` records source provenance, the local correction and review policy.

## zbus

`third-party/zbus/` contains a modified copy of zbus 5.18.0 under the MIT license,
included in that directory. `UPSTREAM.md` records its origin and the backported
security fix.

## AccessKit native adapters

`third-party/accesskit-windows/` contains a modified AccessKit Windows 0.35.1,
licensed under MIT OR Apache-2.0, with Chromium-derived code under its included
BSD license. The directory preserves all three license texts and source notices.
`UPSTREAM.md` records the exact origin and local boundary corrections.

`third-party/accesskit-macos/` contains a modified AccessKit macOS 0.27.1 under
the same MIT OR Apache-2.0 terms and included Chromium BSD notice.
`third-party/accesskit-unix/` contains a modified AccessKit Unix 0.24.0 under
MIT OR Apache-2.0. Both directories retain their exact-source license texts and
document local changes in their own `UPSTREAM.md` files.

## Cascadia Code Nerd Font

`sugarloaf/src/font/resources/CascadiaCode/*.ttf` is distributed under the
SIL Open Font License 1.1. The complete license is preserved at
`sugarloaf/src/font/resources/CascadiaCode/LICENSE`.

## Nerd Fonts Symbols Only

`rio-fonts/resources/SymbolsNerdFontMono/SymbolsNerdFontMono-Regular.ttf` is
from the Nerd Fonts Symbols Only distribution and is distributed under the SIL
Open Font License 1.1. The complete applicable license is preserved beside the
font. Upstream: https://github.com/ryanoasis/nerd-fonts

## Catppuccin palettes

`themes/catppuccin-mocha.toml` and `themes/catppuccin-latte.toml` use the color
values of the Catppuccin Mocha and Latte flavors and the role mapping of the
official Catppuccin terminal ports, and are licensed under the MIT license below.
Their headers list the few values Automexia changed to meet its text-contrast
floor. Upstream: https://github.com/catppuccin/catppuccin

```text
MIT License

Copyright (c) 2021 Catppuccin

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## librashader-derived runtime files

Files under `sugarloaf/src/components/filters/runtime/` identify source adapted
from SnowflakePowered/librashader and remain subject to
Mozilla Public License 2.0. Each affected source file retains its MPL-2.0 notice. The license is
available at https://www.mozilla.org/MPL/2.0/ and the upstream source is
https://github.com/SnowflakePowered/librashader.

## NewPixie CRT shader bundle

The bundled NewPixie CRT shader sources contain their upstream permissive
MIT/Unlicense terms in the source files. Those notices must not be removed.

The former `fubax_vr` bundle was removed because some files used Creative
Commons NonCommercial terms that are incompatible with unrestricted Automexia
distribution. No GPL-derived manual scripts are distributed.


## Microsoft PSReadLine (Windows packages)

Windows packages also include Microsoft PSReadLine 2.4.5 under
`powershell-modules/PSReadLine/2.4.5`, with its original Microsoft signatures and
MIT license in that directory's `License.txt`. Its source, archive and file hashes
are pinned in `packaging/windows/powershell-editor.json` and the release SBOM.
Upstream: https://github.com/PowerShell/PSReadLine

## Microsoft Windows Console ConPTY (Windows packages)

Windows packages include the pinned `Microsoft.Windows.Console.ConPTY` runtime:
`conpty.dll`, `x64/OpenConsole.exe`, and `arm64/OpenConsole.exe`. These files keep
their original Microsoft signatures and MIT license. The exact NuGet version,
source and hashes are recorded in `packaging/windows/conpty-runtime.json` and
in the release SBOM. Upstream: https://github.com/microsoft/terminal

Copyright (c) Microsoft Corporation. All rights reserved.

MIT License

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED *AS IS*, WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
