Fixed

- Run the CPU steal unit test on Windows. It patched `os.sysconf`, which Windows
  does not have, so the Windows controlled raster job in the native accessibility
  workflow failed before it reached the native UI Automation checks.
