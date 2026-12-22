Fixed

- Install the Fish, Bash and ImageMagick tools that the native macOS checks need
  from pinned prebuilt packages on Intel Macs, where Homebrew has no bottles and
  compiled from source until the job timed out. Apple Silicon keeps Homebrew.
  The Intel native shell, session and pixel checks can run again, so the
  first-alpha release gate can pass on every platform.
