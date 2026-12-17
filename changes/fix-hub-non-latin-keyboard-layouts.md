Fixed

- The Connection Hub's single-letter keys now work on keyboard layouts that do not
  print Latin letters, such as Arabic, Russian, Greek and Hebrew. The grouping,
  favorites, recent, source, clear and tag keys, the section keys (`C`, `W`, `P`,
  `K`, `N`), host entry (`L`), file choice (`F`), `Insert command` (`I`), `Copy
  command` (`C`) and the review's back key (`D`), `/`, `Ctrl/Cmd+F`, `Ctrl/Cmd+V`
  and `Ctrl/Cmd+A` in the editors matched only an ASCII letter, so on those layouts
  the keyboard did nothing and only the pointer could drive the Hub. A key whose
  layout character is not ASCII now counts as the letter at the same position of a
  US keyboard; Latin layouts such as AZERTY and Dvorak keep following the letter on
  the key, text fields keep your layout's characters, and an approval still needs a
  real character, never an unidentified key. Regression tests cover Russian and
  Arabic samples for every shortcut and the cases that must stay unchanged.
