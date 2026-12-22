Fixed

- Widening a window no longer glues a shell prompt onto the output above it when that output did not end in a newline, as happens with zsh. A prompt marked with `OSC 133;A` at the first column now ends the soft wrap from the row above.
