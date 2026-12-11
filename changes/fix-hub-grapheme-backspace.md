Fixed

- Backspace in the Connection Hub search box and tag editor now removes one
  visible character instead of one code point. An accented letter typed with a
  combining mark, a flag, or an emoji with a skin-tone modifier is deleted whole,
  matching the saved-connection and credential-source editors, instead of leaving
  a stray mark that silently changed the search. A regression test covers each of
  these cases in both fields and fails on the previous behavior.
