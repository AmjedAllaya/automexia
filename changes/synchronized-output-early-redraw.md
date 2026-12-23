Fixed

- Programs that hold the screen while they redraw (synchronized output) no longer
  show a half-drawn frame when other output arrives together with the request to
  hold it.
- A program that exits while it is still holding the screen no longer loses its
  last output.
