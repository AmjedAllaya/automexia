Fixed

- A configuration file that names a macOS-only value in `[platform.macos]`, such
  as `backend = "Metal"` or `mode = "NativeTab"`, now loads on Windows and Linux
  instead of being replaced by the defaults.
