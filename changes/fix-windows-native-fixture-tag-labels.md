Fixed

- Make the native Windows session tests expect the Kubernetes and cloud tags as
  the whole two-part labels the application publishes, so the shared colour
  picker and window opacity checks wait for the complete deterministic context
  again instead of timing out. Product behavior is unchanged.
