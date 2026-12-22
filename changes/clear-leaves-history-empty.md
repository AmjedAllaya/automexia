Fixed

- `clear` on macOS, and any program that erases the scrollback before the screen, no longer pushes the old screen back into the scrollback it just erased. Ctrl+L still keeps the screen in the scrollback as before.
