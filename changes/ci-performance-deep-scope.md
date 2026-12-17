Added

- Add a `performance` scope to the manual Deep assurance workflow. It runs only
  the hosted performance trend job (and the self-hosted performance jobs when
  their runners are configured), so the same-run speedup rules can be checked on
  any branch without also starting fuzzing, Miri, sanitizers or packaging. The
  default `all` scope and the `windows-packaging` scope run the same jobs as
  before.
