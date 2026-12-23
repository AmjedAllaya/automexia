Fixed

- On Windows, closing a pane can no longer leave its cleanup waiting forever on
  the console pipes. A blocked input write, and an output read that began just
  after the first cancel, are now cancelled until they end.
- On Windows, input that crosses the internal 64 KiB buffer boundary now reaches
  the console in one piece instead of being cut, which could type part of a
  mouse report as text.
