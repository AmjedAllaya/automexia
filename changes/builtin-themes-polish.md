Changed

- Polish **Aurora Night**, **Solar Dusk**, **Forest Operator**, **Arctic Glass**,
  **Arctic Day**, **Catppuccin Mocha** and **Catppuccin Latte** the way Obsidian Mist
  was polished. A search match no longer shares the selection's color (they were
  identical in every theme except Obsidian Mist), so the selection, a search
  match and the focused match are three different surfaces; pane separators are
  clearly visible (they were 1.05:1 to 1.17:1 against the background in four
  dark themes and 1.09:1 in Arctic Day); the ANSI black of Aurora Night and Solar Dusk
  and the ANSI white of Arctic Day no longer vanish into the background; Arctic
  Day's selection is easier to see (1.3:1 instead of 1.17:1). Solar Dusk's
  selection is now an ember red-brown and its search matches mustard gold.
- Space the accent colors of the five non-Catppuccin palettes, and their bright
  sets, so that no two accents collapse into one for readers with color vision
  differences: the closest pair is 1.5 to 5 times as far apart under deuteranopia,
  no palette's closest pair gets closer under protanopia, and the bright sets that
  were nearly identical under protanopia are three to eight times as far apart,
  with every ink still reading at 5.1:1 or better. The Catppuccin accents stay as
  the project publishes them.

Fixed

- Make error, warning and other output highlights readable on light backgrounds.
  The built-in highlight tints were tuned over dark backgrounds; on Arctic Day and
  Catppuccin Latte they turned error and warning lines into dark smudges with text
  at 2.4:1 to 3.6:1. On a light background a built-in tint is now painted at about a
  third of its strength, and a status text color is darkened only as far as needed
  to read at 4.6:1 on its own tint, for built-in and custom tints alike. Dark
  themes and tints you chose yourself are unchanged.
