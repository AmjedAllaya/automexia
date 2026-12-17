Fixed

- # Keep regular text regular after bold text

  Text drawn by the interface (settings, tables, menus) could come out in bold
  when a regular glyph was drawn for the first time after a bold one, because the
  glyph rasterizer kept the previous glyph's weight settings. Setting
  descriptions and other secondary text looked heavier than intended. Each glyph
  is now rasterized with its own weight, and a regression test covers it. The
  terminal grid is unchanged by this fix.
