# Automexia brand

## Public product message

Automexia's public promise is:

> A flexible open-source terminal for focused command-line work.

Supporting language may describe current, verified terminal capabilities:

- windows, tabs, panes, and pane-local tabs;
- familiar shells and direct commands;
- search, selection, scrollback, and marked-command navigation;
- images, themes, fonts, shortcuts, and configuration;
- keyboard-first use and visible control;
- explicit security and recovery behavior.

## Voice

Use a simple, precise, and natural voice:

- explain current user value before implementation details;
- say “users” or “people” unless the text is contributor-specific;
- distinguish available, source-complete, release-gated, externally unverified,
  and not implemented;
- use concrete words such as terminal, shell, command, pane, tab, file, output,
  shortcut, and configuration;
- avoid universal claims about platforms, shells, tools, providers, or users;
- state that external tools and credential owners retain their authority;
- describe safety with exact behavior rather than superlatives.

## Public confidentiality boundary

Do not publish or hint at:

- advanced unreleased features;
- future specialist extensions or domain products;
- commercial editions, pricing, packaging, revenue, or market strategy;
- organization or hosted-service designs;
- unreleased provider workflows;
- private algorithms, schemas, state machines, resource limits, UX flows, or
  implementation phases;
- private plan names or links.

Do not use teaser language such as “coming soon,” “planned premium feature,” or
“future platform.” Public pages should simply describe current free
terminal behavior and ordinary open-source maintenance.

## Claims to avoid

Avoid:

- “AI terminal”;
- “one terminal for every environment”;
- “universal command center”;
- “automatic safest route”;
- “complete audit trail”;
- “replaces your shell, provider, credential store, or specialist tool”;
- “production ready” without exact release evidence;
- any price, revenue, customer, compliance, or availability claim that lacks
  published evidence.

## Application chrome

Application chrome is calm and flat: graphite surfaces, hairline borders, one
accent per context, and a single type scale. The terminal, its prompt and its
output remain the visual priority. The palette, tab bar, Connection Hub and quit
confirmation share one set of renderer tokens:

- surfaces step up in small, even increments (card, surface, raised) instead of
  heavy outlines or tinted panels;
- the accent comes from the active terminal palette, so focus, selection and the
  active tab follow the theme you choose; the fallback accent is a cool sky blue;
- success, warning and danger colors describe state only, and always appear with
  text or a symbol;
- radii follow four roles: cards 12 px, popovers 10 px, controls 8 px and keycaps
  5 px;
- type uses five steps (11, 12, 13.5, 15 and 17 logical pixels) in the configured
  font. Bold marks titles and the active item. Sentence case is the default;
  uppercase is kept for short status words and pane scope labels;
- floating surfaces cast one soft offset shadow, lighter for popovers than for
  dialogs;
- there are no gradients, glows, reflections, blur, or idle animation.

Palette key labels and the smallest captions (badges, counters, scope pills and
footers) share the 11-pixel step and fit within bounded areas. Text on filled
badges derives its colour from the fill, so light themes keep it readable.
Settings and Customizations use compact navigation rows with trailing chevrons,
inline controls that stack in narrow panes, and content-sized confirmations.
Repeated section/source labels stay out of the visual list; complete setting
descriptors and availability explanations remain available. Focus outlines and
shortcut keycaps distinguish interactive controls from passive structure.
See [visual language](LIQUID-HACKER-UX.md) for scope and validation limits.

Command boundaries use a short, inset status-coloured accent. Continuous
edge-to-edge rules remain structural pane/footer cues. Timestamp and status
symbols retain their meaning, so the distinction does not rely on hue alone.

## Visual asset workflow

The CLI artwork is the exact static text in
`apps/automexia-terminal/src/cli/ascii-brand.txt`. Interactive root help uses
only its compact wordmark. The full artwork is reserved for explicit `about`
and `logo` commands when the terminal can show it; redirected `logo` output is
plain full artwork. Version output, subcommand help, errors, status reports,
JSON, completion, and ordinary startup do not add a banner. CLI presentation
does not load image assets or initialize the application window.

The canonical source image is
`assets/brand/automexia-terminal-source-512.png`. Its provenance and digest are
recorded in `assets/brand/ASSET-MANIFEST.toml`.

On Windows with ImageMagick 7 installed:

```powershell
powershell -NoProfile -File tools/brand/generate-platform-assets.ps1
```

The generator produces the documented Linux PNG sizes, Windows ICO, and macOS
ICNS assets. Run `cargo ready` afterward.

Windows setup uses the same mark, a blue-black welcome panel, and cyan/violet
accents. Its instructions remain native text on white backgrounds. See
[`assets/brand/README.md`](../assets/brand/README.md) for the separate Windows
installer-artwork generator and safe text areas.

## Stable-release approval

Generated raster assets are development inputs, not automatic stable-release
approval. Stable publication additionally requires the editable sources,
platform variants, redistribution-rights evidence, named review, and the exact
release state required by `ASSET-MANIFEST.toml`.
