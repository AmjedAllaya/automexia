Added

- Add `tools/ci/github_state_audit.py`, a read-only audit of the repository's
  real GitHub settings that sends GET requests only, needs only Python, and
  lists setting names and states without tokens, secrets or variable values.
- Correct the governance guides and the protection contract, which still
  described a private repository: the controls they called paid are free on
  the public repository and are now listed as not adopted yet.
