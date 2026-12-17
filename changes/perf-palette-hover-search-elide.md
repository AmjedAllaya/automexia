Changed

- Skip the command palette's list scoring for pointer movement outside the
  palette panel, and avoid a string allocation per probe when the search
  overlay shortens a long query. Behaviour is unchanged; a regression test
  covers pointer movement outside the panel.
