Changed

- A program that asks to read the clipboard (OSC 52), such as Neovim's `"+p`
  over SSH, now gets an empty reply at once instead of waiting for one that
  never came. The clipboard is still never read for a program.
