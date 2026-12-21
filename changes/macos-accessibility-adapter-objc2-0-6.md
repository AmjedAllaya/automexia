Changed

- The vendored macOS accessibility adapter now uses the objc2 0.6, objc2-app-kit
  0.3 and objc2-foundation 0.3 bindings, the generation the window layer already
  used, so a view and the adapter that subclasses it share one set of
  Objective-C bindings. Class names, selectors, ownership and the bounded value,
  range and geometry checks are unchanged, and every node method still treats a
  panic as fatal instead of unwinding into AppKit. The `objc2` and
  `objc2-app-kit` Dependabot updates no longer wait for this migration.
