Added

- The Git tag can now mark uncommitted changes. It is off by default because it
  runs `git status`; choose **Git tag marks changes** on the Information tags
  page (**Tracked files** or **Tracked and new files**), or `git-changes` under
  `presentation.tags`, and the branch gains a `*` when the working tree has
  uncommitted changes. The check runs in the background for a repository
  Automexia already found, is read-only, never prompts, and is stopped after
  1.5 seconds. If Git is missing or cannot answer, the tag shows the plain
  branch, and the accessible name always says whether there are uncommitted
  changes.
