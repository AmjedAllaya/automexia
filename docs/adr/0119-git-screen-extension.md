# ADR 0119: The Git screen is a first-party extension run by `git`

Status: Accepted. Builds on [ADR 0035](0035-core-domain-and-optional-extension-ownership.md)
and [ADR 0108](0108-agent-workspace-extension.md).

## Context

Reviewing changes is daily work, more so when agents write them. Doing it needs
status, diffs, staging, commits and a way back from a mistake, without leaving
the terminal and without knowing every Git command. The existing changed-files
marker (ADR 0105) only asks whether a folder has changes and is deliberately not
a general Git runner.

The feature reads and writes a user's repository and starts `git` and an editor.
That is optional behavior with its own authority, which ADR 0035 places in an
extension.

## Decision

1. **A terminal program, not an application panel.** The screen is the `git`
   command of the executable (`amx git`), drawn with text in the alternate
   screen. It runs wherever the shell runs, including WSL and SSH hosts with the
   command installed, and touches no input, PTY, resize or renderer path of the
   application.
2. **One extension crate.** `extensions/git-screen`
   (`automexia.git-screen`) offers only the command hosting point. Its manifest
   asks for `FilesystemRead` and `ProcessSpawn` and has no network authority.
3. **The installed Git does the work.** Every operation is a `git` process with
   typed arguments and no shell, found only in absolute `PATH` folders. Hooks,
   signing, credential helpers and configuration behave as on the command line.
   Commit, push, pull and revert get the terminal, so their prompts and output
   reach the person.
4. **Looking runs as little as Git allows.** Reads set
   `GIT_OPTIONAL_LOCKS=0`, `core.fsmonitor=false`, `--no-ext-diff` and
   `--no-textconv`, keep bounded output and never prompt. Clean filters that a
   repository's local configuration names can still run, as with `git status`
   itself. Names, diffs and messages are stripped of control and direction
   characters before they are shown. Paths are passed as literal pathspecs.
5. **Undo is recorded before anything changes.** Discarded content is written to
   the object store as a blob; staging records index entries; commits and pulls
   record the commit moved from; branch changes record where each branch
   pointed, what was checked out and which stash holds changes set aside. The journal is a bounded file in
   `.git/automexia`, written atomically, and a damaged one is set aside rather
   than replaced. Undo checks that the repository still looks as the step left
   it and says so when it does not. Restoring refuses paths that leave the
   working files or enter `.git`.
6. **Rewriting is asked for, and others' work is kept.** A pushed commit is
   reverted with a new commit, amend is refused once a commit is on a
   remote-tracking branch, and pull only fast-forwards. A rebase is asked for and
   recorded. A remote branch is only replaced after its lost commits are listed,
   with an explicit refspec and `--force-with-lease --force-if-includes`, when it
   has the same name, is followed and pushed to on one remote, and is not a main
   branch.
7. **On by default.** Unlike extensions that act on their own, this one does
   nothing until its command is typed, so starting it switched off would only
   add a step. The switch in the extension list turns the command off.
8. **Terminal control with existing dependencies.** Raw mode, size and input use
   `libc` on Unix and `windows-sys` on Windows, which the application already
   depends on. Windows is asked for the same byte sequences as Unix, so one
   parser serves both.
9. **Single lines are a smaller patch.** Marked lines are cut out of Git's own
   diff and given back to `git apply`, so line endings, filters and odd names
   stay Git's concern. The diff is read again first, and nothing happens when it
   differs from the one shown. A new file's patch comes from a throwaway index.
10. **Conflicts are read from the file's markers.** Taking a side rewrites that
    one block and keeps the rest byte for byte. The sides are named by branch or
    by role, honouring the repository's `conflict-marker-size`. Markers that
    cannot be told apart from content are left to the editor, and a file that
    changed after it was shown is left alone.
11. **Submodules are only reported until asked.** Looking compares
    `.gitmodules`, the index and each submodule's checked out commit. Updating
    lists the addresses it downloads from, then runs `git submodule update`,
    which keeps Git's own limits on protocols. Undo restores each checkout.
12. **Git LFS is used only where installed.** Keeping a file in it stages the
    pointer and checks that it is one. `git lfs install --local` adds its
    filters and hooks to that repository when they are not set up; undo leaves
    them there.

13. **A pull request is opened by the person's `gh`.** Automexia holds no token
    and calls no server itself. Nothing is asked until the person presses `o` on
    a branch the remote already has, and nothing is created until they submit the
    form. `gh` runs without prompts, with each value joined to its flag and a
    time limit. The template is read from the commit, so a link in the working
    folder cannot bring another file into the description.

## Alternatives considered

- *Drive an installed tool such as lazygit.* It would need another install, and
  its undo does not cover discarded work or carry Automexia's warnings.
- *A Git library instead of the `git` program.* It would not run the user's
  hooks, signing and credential helpers the way their command line does, and is
  a large new dependency.
- *A terminal UI framework.* It would add several third-party crates to review
  for a screen with two panels and a text box.
- *A panel drawn by the application window.* It would work only in that window,
  not over SSH, and would add code to the renderer's path.
- *A core command.* The feature is optional and writes to repositories, so it
  belongs outside the terminal core.

## Opening it from a shortcut

The shortcut and the command palette entry start `automexia git --wait` as the
program of a new tab, with a typed executable and arguments, in the folder the
pane's shell last reported. Nothing is typed into the person's shell. A pane in a
remote shell is refused, because its files are elsewhere. A Windows pane whose
shell reports a Linux distribution starts the system's `wsl.exe` with that
distribution and folder as separate arguments. A fixed script, which holds no
text from the pane, runs there under `sh -lc` so that a command installed for one
user is found and a missing or older Automexia is explained before the tab
closes. On Windows the console launcher `amx.exe` is started, since the desktop
program cannot use a pane's console.

## Consequences

- The application gains one binding file,
  `automexia/builtins/git_screen.rs`, and one dependency on the extension crate.
- `git` becomes a command name that no core command may take.
- Tidying commits hands Git its to-do list through `GIT_SEQUENCE_EDITOR`, the
  one place a command line is given to a shell, as Git runs its editors. It
  holds only a fixed `cp` and the quoted path of the list in `.git/automexia`.
- Reading and reviewing pull requests belongs to the reviews extension
  (ADR 0121).
- Copies kept for undo are unreferenced Git objects, which `git gc` prunes after
  its grace period. The guide says so.

## Evidence

Unit and property tests cover the readers, the key parser, the screen model and
the drawing. End-to-end tests drive the screen's keys against real repositories
with a local remote, and `apps/automexia-terminal/tests/git_command.rs` runs the
executable. Terminal modes on Windows and macOS are compiled by CI but have not
been exercised natively.
