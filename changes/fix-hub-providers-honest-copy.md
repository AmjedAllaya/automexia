Fixed

- The Connection Hub's Providers section no longer invites an action that does not
  exist. An unconfigured provider used to read "Choose a public provider context"
  and announce a "Choose context" action to screen readers although nothing in the
  Hub can choose or publish a context. It now reads "No public context published",
  explains that you should sign in with the provider's own tool in a terminal, and
  announces "View requirements", which is what Review provider shows. The footer
  under Workspaces and Providers also stopped reporting SSH connection counts there
  and now describes the saved workspaces and provider tools being reviewed.
