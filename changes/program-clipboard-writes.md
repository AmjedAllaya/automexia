Added

- Programs can copy to the clipboard with OSC 52, for example tmux and Neovim
  over SSH, after you turn on Settings > Terminal & Output > Let programs copy to
  the clipboard (`program-clipboard-write`). It is off by default, works only
  from the pane you are using, and programs can never read the clipboard.

Fixed

- The terminal no longer tells programs that it supports selective erase or
  clipboard access when it does not, so they no longer fail silently.
