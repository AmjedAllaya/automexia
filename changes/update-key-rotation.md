Fixed

- The update check still finds an update after the release signing key changes:
  a copy that does not know the new key is offered the newest release it can
  verify, which teaches it that key.
