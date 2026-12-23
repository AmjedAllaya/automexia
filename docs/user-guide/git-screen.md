# Git screen

The Git screen shows what changed in a repository and lets you stage, commit,
push, pull, rebase, look through the history, work with branches, solve
conflicts, set changes aside and undo from the keyboard. In a shell inside a repository, run:

```sh
amx git
```

Or press `Ctrl+Shift+G` (`Cmd+Shift+G` on macOS), or choose **Git screen** in
the command palette. That opens the screen in a new tab for the folder of the
pane you are in, without typing anything into its shell. With native macOS tabs
it opens beside the pane instead. In a WSL pane on Windows it runs inside that
distribution, which needs Automexia installed there. It does not open from an
SSH pane: run `amx git` in that shell. If it cannot open, the tab says why and
waits for `Enter`.

The standalone executable uses `automexia git`. On Windows use `amx git`, which
makes the shell wait for the screen. A folder argument opens another
repository: `amx git ../other-project`.

The screen is a program in your terminal, so it runs where your shell runs. In
WSL or over SSH it needs Automexia's command installed on that side. It uses the
`git` installed there, with your configuration, hooks, signing and credentials.

```text
my-app  fix-login  ↑1 to push
! possible secret: .env.local
──────────────────────────────────────────────────────────────
Staged (1)                      │ @@ -1,3 +1,3 @@
  + login.rs                 new│ -fn cached(id: u32) {
Changes (2)                     │ +fn refresh(id: u32) {
▸ ~ session.rs           changed│  }
  + .env.local         ! secret?│
──────────────────────────────────────────────────────────────

space stage   c commit   d discard   z undo   ? keys   q quit
```

A symbol and a word tell each file's state, so nothing depends on colour, and
`NO_COLOR` turns colour off. A pane narrower than 90 columns shows the list and
the change one at a time.

Press `|` to read changes side by side: what was there on the left, what is
there now on the right, with line numbers. It takes the whole pane while a
change is being read, in the changes, the history, the branches, the stashes and
a comparison, and needs 80 columns. Press `|` again for one column. Marking and
staging lines work the same in both.

## Trying the keys safely

`amx git --practice` opens the screen on a made-up repository. It has staged,
changed and new files, one the screen warns about, a commit waiting to be
pulled, a branch that conflicts when merged and an entry set aside. Press `?`
for eight short exercises that go through them.

Nothing of yours is read or changed. The repository, the "remote" it pushes to
and its Git settings are one new folder in Automexia's configuration folder, or
in the system's temporary folder without one. The repository, settings and
author that your shell names are left out, and nothing reaches the network. The
folder is removed when you leave. One left by a screen that was killed is
removed the next time, once it is a day old.

## All your repositories

`amx git --all` lists every Git repository in the current folder and up to four
folders below it, and `amx git --all ~/projects` looks somewhere else. Each row
says what is only on this computer or was left half done: files not committed,
commits that no remote has, on any branch, work set aside, a merge or rebase
that stopped, and how far the branch was behind at the last fetch. Those come
first. `j` `k` move, `Enter` opens the screen for that repository and `q` there
brings you back, `r` reads everything again and `q` leaves. In a pipe, or with
`--plain`, the list is printed.

Looking changes nothing and fetches nothing. Hidden folders, `node_modules` and
links are passed over, at most 200 repositories are listed, and a repository is
not looked into for more of them. A submodule is read only for the commit it is
at. A repository whose own settings name a filter program is listed without
being read, because reading it would run that program; `Enter` reads it, as
opening it by hand would.

## Keys

| Key | What it does | Git command |
|---|---|---|
| `1` `2` `3` `4` | Show the changes, the history, the branches or the stashes | |
| `j` `k`, arrows | Move through the files, or the lines of a change | |
| `Enter`, `Tab` | Read the change; `Esc` goes back | `git diff` |
| `PageUp` `PageDown`, `Ctrl+U` `Ctrl+D` | Scroll the change | |
| `Space` | Stage or unstage the file or the marked lines, or mark a conflict solved | `git add`, `git reset` |
| `v`, `a` | In a change: mark a range of lines, or a whole block | `git add --patch` |
| `a` | Stage every change, or unstage all | `git add`, `git reset` |
| `c` | Write a commit message | `git commit` |
| `A` | Change the last commit, before it is pushed | `git commit --amend` |
| `P` | Push; a new branch gets its remote branch; asks before replacing one | `git push` |
| `f` | Fetch what the remotes have | `git fetch --all --prune` |
| `p` | Pull; asks to rebase or merge when both sides have new commits | `git pull --ff-only` |
| `d` | Discard unstaged changes to the file or the marked lines, after asking | `git checkout -- <file>` |
| `z` | List what can be undone | |
| `e` | Open the file in your editor | |
| `\|` | Show a change being read as two columns, old and new | |
| `s` | Set changes aside: everything, or the selected file | `git stash push -u` |
| `Space`, `a` | In the stashes: restore one, or restore and keep it | `git stash apply` |
| `d` | In the stashes: drop one, after asking | `git stash drop` |
| `y` | In the history: copy the commit onto your branch, after asking | `git cherry-pick` |
| `b` | Show who last changed each line of the file | `git blame` |
| `i` | In the history: tidy your commits from the selected one | `git rebase -i` |
| `w` | In the branches: give the branch a folder of its own, or open it | `git worktree add` |
| `=` | In the branches: compare two of them | `git merge-base`, `git diff` |
| `u` | In the changes: download or reset submodules, after asking | `git submodule update --init --recursive` |
| `i` | Leave a new file out of Git | `git rm --cached`, `.gitignore` |
| `L` | Keep a file in Git LFS, after asking | `git lfs track` |
| `/` | In the history: search | `git log` |
| `a` | In the history: show every branch | `git log --all` |
| `t` | In the history: revert the commit, after asking | `git revert` |
| `n` | New branch here, or at the commit under the cursor | `git checkout -b` |
| `Space` | In the branches: switch to it | `git checkout` |
| `M` | In the branches: merge it into yours, after asking | `git merge` |
| `r` | In the branches: rebase yours onto it, after asking | `git rebase --autostash` |
| `u` | In the branches: update yours from the main branch | `git fetch`, `git rebase` or `git merge` |
| `o`, `t`, `b` | In a conflict: take the first side, the second or both | |
| `n`, `N` | In a conflict: go to the next or the previous one | |
| `C` | Go on with a merge, rebase, cherry-pick or revert | `git rebase --continue` |
| `X` | Give up a merge, rebase, cherry-pick, revert or bisect, after asking | `git merge --abort` |
| `d`, `D` | In the branches: delete one, or all merged ones, after asking | `git branch -D` |
| `o` | Open a pull request for the branch, or show the one it has | `gh pr create` |
| `R` | Read the repository again | `git status` |
| `?` | Show these keys | |
| `q` | Leave | |

In the message box, `Enter` adds a line and `Ctrl+S` commits (so does
`Ctrl+Enter` in terminals that report it). The first line is the title; a blank
line is added before the rest. `Esc` keeps the message for later, and so does a
commit that a hook refuses.

Pushing, pulling, committing and going on hand the terminal to Git, so hook output and
password or passphrase prompts appear as usual. When Git fails, press `Enter` to
return.

## Single lines

Press `Enter` on a file to read its change. A cursor marked `▸` starts on the
first changed line.

- `Space` stages that line, or unstages it when the file is under **Staged**.
- `v` starts a range; move to stretch it, then press `Space` or `d`. `Esc` or
  `v` drops the range.
- `a` marks the whole block around the cursor.
- `d` discards the marked lines of an unstaged change, after asking.

A changed line shows as a removed line and an added one, so mark both to take
the change as a whole. The lines you did not mark stay where they were.

Some changes only move as a whole file: binary files, links, submodules, a
renamed file, and changes too long to show. The screen also refuses when the
file changed after it was shown, or when Git stores a new file differently from
how it is on disk (as Git LFS does).

## History

Press `2` for the commits of this branch and of its remote branch, drawn as a
graph with each commit's author and age. The message, author and changes of the
commit under the cursor are shown beside the list; a merge shows what it
brought in. `Enter` reads them, `Esc` goes back, and `1` returns to the changes.

- `a` shows every local and remote branch.
- `/` searches. Plain words match the message, and the start of a commit's hash
  shows that commit. `author:dana` matches the author, `file:login` part of a
  path, and `line:ttl` commits that added or removed that text.
- `t` reverts the commit with a new one, after asking. It works for commits of
  the current branch, and `z` removes the revert again while it is not pushed.

To bring one commit from another branch into yours, press `a`, move to it and
press `y`. It is copied as a new commit; `z` takes the copy back while it is not
pushed. A copy that stops on a conflict is solved as in
[Conflicts](#conflicts), then `C` goes on.

The list reads 300 commits at a time and reads more as you near its end. A
search for changed lines looks at the newest 5,000 commits.

## Branches

Press `3` for your branches, the one you are on first and the others by their
last commit, followed by remote branches you have no local copy of. Each shows
how far it is ahead (`↑`) and behind (`↓`) the branch it follows, and whether it
is `merged`, `not pushed` or `gone` (deleted on the remote).

- `Space` switches to the branch. A remote one gets a local branch that follows
  it. With unsaved changes you choose: `c` takes them along, `s` sets them aside
  in a stash, `Esc` stays. Git refuses when taking them along would overwrite
  one, and nothing changes.
- `n` makes a branch where you are and switches to it; spaces become dashes. In
  the history, `n` makes it at the selected commit.
- `M` merges the branch into yours. If it stops on a conflict, solve it as in
  [Conflicts](#conflicts).
- `d` deletes a local branch and says how many commits exist only there. `D`
  deletes every merged branch after listing them; `main`, `master`, `trunk`,
  `develop`, `development` and the remote's default branch are kept. Remote
  branches are never deleted.
- `=` marks a branch; `=` on another sets the two
  [beside each other](#comparing-two-branches).

## Comparing two branches

Two people, or two AI agents, can each try the same task on a branch of their
own. To choose between the attempts, press `=` on one branch and then `=` on the
other. The first is **1** and the second is **2**.

- The top says how many commits, files and lines each one changed since the two
  went apart.
- Files both changed come first, marked `1 2`: that is where the attempts differ
  most and where merging both would collide. The files only one of them changed
  follow.
- `1` shows what the first did to the selected file, `2` what the second did, and
  `=` how the second's file differs from the first's.
- `Enter` reads the change; `Esc` goes back to the files, then to the branches.
  Before the second `=`, `Esc` takes the mark back.

Comparing only reads: nothing is checked out, merged or changed. A renamed file
is listed as one removed and one added. To keep an attempt, go back and merge its
branch with `M`.

## Conflicts

When a merge, rebase, cherry-pick or revert stops, the files it could not join
are listed under **Conflicts**, and the second line says what has not finished.
Press `Enter` on a file to see each conflict with a few lines around it. Both
sides are headed by name: the branches of a merge, or **the new base** and
**your commit** during a rebase, where Git's own "ours" and "theirs" swap
meaning. The key line repeats the names.

- `o` keeps the first side, `t` the second, and `b` both, first side first.
- `n` and `N` move between the conflicts of the file.
- `e` opens the file at the conflict, for anything a whole side cannot solve.
- `z` puts a taken conflict back.
- `Esc`, then `Space`, marks the file solved. If markers are left in it, the
  screen asks first.
- `C` goes on once no file is in conflict. A merge asks for its message, with
  the one Git prepared already filled in; the others run Git's `--continue`,
  which may open your editor.
- `X` gives the whole operation up, after asking. This drops what you solved.

Some conflicts have no sides to choose from here: one side removed the file, the
file is binary, a link or a submodule, or it is very large or its markers cannot
be told apart from its content. Edit such a file with `e`, or use `git`, and then
mark it solved.

## Updating a branch

- `f` reads what the remotes have. Branches deleted there show as `gone`.
- `p` pulls. When both your branch and its remote branch have new commits, it
  asks whether to rebase yours on them or merge them.
- `u` brings the newest main branch into yours: press `r` to rebase or `m` to
  merge. It fetches first. The main branch is the remote's default one, or
  `main`, `master` or `trunk`.
- `r` rebases your branch onto the selected one. Unsaved changes are set aside
  and put back by Git; if they no longer fit, they show as conflicts and
  `git stash` keeps a copy.
- A rebase that stops on a conflict is solved as above, then `C` goes on.
- `z` takes a rebase or merge back while its result is not pushed.

## Replacing a remote branch

After a rebase or an amend, the remote branch holds your old commits, so a plain
push is refused. `P` then lists what the remote has that your branch does not,
and asks before replacing it. It runs `git push --force-with-lease
--force-if-includes` for that one branch, so Git refuses when the remote holds
work your branch never had, such as someone else's commit; `p` brings it in. It needs Git 2.30 or
newer. The screen never force-pushes `main`, `master`, `trunk`, `develop`,
`development` or the remote's default branch, and leaves a branch that pushes
elsewhere or follows another name to `git`.

## Pull requests

Once a branch is pushed, press `o` to open a pull request for it. It needs the
[GitHub CLI](https://cli.github.com) installed and signed in with
`gh auth login`, and a remote on GitHub.

The form starts with what your commits already say. One commit gives the title
and the description; several give the branch's name as the title and a list of
their titles. A committed `pull_request_template.md` (in `.github`, the top
folder or `docs`) replaces the description, ready to fill in.

The first line is the title. `Tab` moves to the reviewers, separated by spaces
or commas, and `Ctrl+D` makes it a draft. `Ctrl+S` opens it and shows its
address. `Esc` keeps what you typed for the next time, and a request that GitHub
refuses leaves it on the screen with the reason.

When the branch already has an open pull request, `o` offers to show it in your
browser. It goes into the repository's default branch, or the one named by
`git config branch.<name>.gh-merge-base`. To read, review and merge pull
requests, use [`amx review`](review.md).

## Who changed a line

Press `b` on a changed file to see it with the commit, author and age beside
each run of lines; the line below the file names the selected line's commit.
`Enter` opens that commit in the history. Lines you have not committed show as
**you**.

In the history, `b` shows the file as it was at the selected commit: the first
one it changed, or the one you have scrolled to while reading the change.

## Tidying commits

Before you share a branch, select the oldest commit you want to change in the
history and press `i`. The commits from there to the newest are listed, oldest
first, as Git replays them.

- `p` keeps a commit, `s` joins it into the one above with both messages, `f`
  joins it and drops its message, `r` asks for a new message and `d` drops it.
- `J` and `K` move the selected commit down or up.
- `Enter` shows the history this would make, newest first, and asks. `n` goes
  back to the list.

Git opens your editor for the messages it needs. A clash stops the rebase: solve
it as in [Conflicts](#conflicts), then press `C`, or `X` to give up. `z` takes
the whole tidying back while it is not pushed. Lists with merges are refused,
and so are commits of `main` that are already shared. Tidying shared commits of
another branch makes `P` ask to replace its remote branch.

## Setting work aside

`s` in the changes puts them away for later: `a` takes every change, new files
included, and `f` only the selected file. Press `4` for what is set aside, the
newest first, with its files and changes beside it.

- `Space` brings an entry back and removes it from the list.
- `a` brings it back and keeps it in the list.
- `d` drops it, after asking.
- `z` undoes setting aside, restoring and dropping: the entry or the changes
  come back.

When an entry clashes with your files it stays in the list, and the files show
as conflicts.

## A folder per branch

A worktree is another folder of the same repository with another branch checked
out, so two pieces of work, yours and an agent's for example, do not disturb
each other.

- `w` on a branch makes a folder for it beside the main one, named after both,
  such as `shop-fix-login`. Your own files stay as they are.
- The branch list says `in shop-fix-login`. `Space` or `w` there shows that
  folder on this screen; the top line names the folder you are in.
- `d` on such a branch removes its folder and keeps the branch. Git refuses
  while the folder has changes that would be lost.
- `z` removes a folder you made, or makes a removed one again.

## Submodules

A submodule's row says `submodule`, and reading it lists the commits it gained
(`>`) and lost (`<`). Git leaves submodules as they are when branches change, so
one can be missing or behind, and the second line says so.

- `u` downloads the missing ones and puts changed ones at the commit your branch
  records. It first lists each one, the address it downloads from and the commits
  of its own that would be left out.
- `z` puts them back: a new one is emptied again, and a moved one returns to its
  branch or commit.
- `Space` records a submodule's new commit. Edits not committed inside it are
  not part of your repository; commit them there first.
- `a` does not stage a submodule that is behind, which would take back commits.

## Large files and secrets

A file over 5 MB, or one that looks like it holds a secret, is worth a second
look before it is committed.

- `i` takes a new file out of the commit and names it in `.gitignore`. The file
  stays on disk. It is refused for a file Git already tracks.
- `L` keeps a file in [Git LFS](https://git-lfs.com/), when Git LFS is
  installed: it adds a line to `.gitattributes`, stages both and, where needed,
  runs `git lfs install` for this repository. The content is uploaded on push.
  Commits already made keep theirs.
- `z` takes either back.

## Warnings

The second line lists what deserves a look before you commit or push:

- files in conflict, or a merge or rebase that has not finished;
- a possible secret: a key or `.env` file, or a staged line shaped like a
  private key or access token;
- a changed file over 5 MB;
- a submodule that is not downloaded or is behind;
- no branch checked out;
- commits on the remote that you do not have yet.

The warnings are a safety net for common accidents, not a secret scanner. A
commit that contains a possible secret asks first.

## Undo

Press `z`, choose a step and press `Enter` to see what would change, then `y`.

| Step | Undone by |
|---|---|
| Stage or unstage | Restoring what was staged before |
| Discard, of a file or of lines | Restoring the saved copy of the file |
| Take a side of a conflict | Restoring the file with that conflict in it |
| Commit not yet pushed | Removing it and keeping its changes staged |
| Pushed commit | A new commit that reverses it (`git revert`) |
| Pull | Moving the branch back, keeping unsaved changes |
| Switch or new branch | Going back, deleting the new branch and restoring changes set aside |
| Delete a branch | Making it again where it pointed |
| Leave a file out, or give it to Git LFS | Restoring the list and what was staged |
| Update submodules | Emptying new ones and returning moved ones |
| Copy a commit, not yet pushed | Moving the branch back, keeping unsaved changes |
| Set changes aside | Bringing them back |
| Restore or drop a stash | Putting it back on the list; dropped ones last about two weeks |
| Merge or rebase not yet pushed | Moving the branch back, keeping unsaved changes |

The journal holds the last 100 steps and survives closing the screen. It lives
in the repository's `.git/automexia` folder, together with a kept commit
message, and is never committed or pushed. Press `x` in the list and then `y` to
forget both; your files, commits and branches stay as they are. Before a
discard, the file is saved in the repository's local object store. Git
removes such unreferenced copies after its usual two weeks, so undo is for
recent mistakes, not a backup.

Undo covers only what was done on this screen. A push cannot be taken back, and
neither can a commit that finished a merge or rebase. When a file changed after
the step, the screen says so before replacing it, and keeps what was there.

## Editor

`e` uses the editor named for Git (`GIT_EDITOR`, `core.editor`, `VISUAL` or
`EDITOR`) in this terminal, at the first changed line where the editor allows
it. Without one, it uses the same editor as [`amx edit`](edit-file.md).

## Plain text and turning it off

`amx git --plain` prints the branch, warnings and changed files and exits, which
also happens when the output is not a terminal.

The Git screen is an extension that does nothing until you run it. Turn it off
under Extensions in the command palette.

## Not on this screen yet

Pull requests are opened here only for GitHub. Other hosts, several pull request
templates to choose from and labels are left to their own tools.
