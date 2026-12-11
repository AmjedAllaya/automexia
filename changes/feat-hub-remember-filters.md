Added

- The Connection Hub now remembers its view between launches. The grouping and the
  favorites, recent and source filters are saved when you close the Hub and restored
  the next time it opens; the library already stored these settings and the Hub
  already read them, but nothing ever wrote them, so every launch started from the
  default view. The search text and the SSH picker's own search are never remembered,
  nothing is written while you work or before the saved view has been read, and a
  view that did not change writes nothing. Saving the view does not touch your
  connections or invalidate any approval.
