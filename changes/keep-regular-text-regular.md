Fixed

- # Keep regular text regular after bold text

  A glyph first drawn in regular weight after a bold glyph could come out bold,
  because the rasterizer kept the previous glyph's weight settings. Bold table
  headers made the text around them look heavier. Glyphs are now rasterized with
  their own settings, and a regression test covers it.
