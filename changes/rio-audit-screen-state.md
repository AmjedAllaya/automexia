Fixed

- A full-screen program now gets keys encoded with its own kitty keyboard flags, and the shell gets its flags back when the program exits. Before, the flags from the other screen stayed in effect until something pushed or popped them.
- `ESC 7` and `ESC 8` (and mode 1048) save and restore origin mode with the cursor, and leaving the alternate screen restores the mode it was entered with, so a program that turns origin mode on no longer leaves the shell confined to a scrolling region.
- Back tab (`CSI Z`) now drops a pending line wrap, and goes to the first column when no tab stop comes before the cursor, as xterm does.
- Copying text that ends at a wide character wrapped onto the next row copies that character, not the first character of the row above.
