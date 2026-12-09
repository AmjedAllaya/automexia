Added

- Run the contribution policy on every pull request. The new `Pull request
  policy` check enforces the Conventional Commits title, a `Signed-off-by` line
  on every authored commit, a changelog fragment or exempt label, a documentation
  update with code changes, and a focused test for engine changes, none of which
  any workflow ran before. It also counts independent, exact-head approvals for
  protected paths. That review rule only reports by default, because a repository
  with one human collaborator cannot satisfy it; set the repository variable
  `AUTOMEXIA_PROTECTED_PATH_REVIEW=enforce` to block instead.
