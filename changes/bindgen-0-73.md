Changed

- Move the macOS window layer's build-time `bindgen` from 0.72 to 0.73 and
  `prettyplease` from 0.2 to 0.3. `bindgen` 0.73 accepts either `syn` generation
  but must share one with `prettyplease`, so the lockfiles now resolve both to
  `syn` 3. The generated libdispatch bindings use the same build-script calls.
  `bindgen` 0.73 also drops its `itertools` and `shlex` 1.x dependencies, which
  removes the duplicate `shlex` skip.
