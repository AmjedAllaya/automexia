Added

- Stack traces are easier to scan. Frames such as `File "app.py", line 12, in
  main`, `at handler (/srv/app/index.js:14:22)` and `at pkg.Class.method
  (Main.java:42)` keep their marker quiet and show the function name, file and
  line in their own colors, whatever language printed them.
- Error types that open a report (`ValueError:`, `java.io.IOException:`,
  `AssertionError:`) are red instead of a muted label, warning types are amber,
  non-zero exit codes (`exit status 2`, `exited with code 127`) are red and zero
  is green, and rows such as `Segmentation fault (core dumped)`, `Killed`, a
  make failure (`*** … Error 2`) and a Rust `panicked at` are picked out.
  Ordinary sentences are left alone. See
  [Readable output](../docs/user-guide/readable-output.md).
