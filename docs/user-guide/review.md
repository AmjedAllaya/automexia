# Reviews

The review screen lists the GitHub pull requests, GitLab merge requests and
Azure DevOps pull requests waiting for you, reads them in the terminal, sends
your review and merges. It also lists the issues assigned to you and the
deployments that wait for your approval. It changes something on those
services only when you ask: sending a review or a reply, resolving a
conversation, merging, running failed checks again, or approving or rejecting
a deployment.

## Set up

1. Install the command-line tool of each service you use and sign in. One is
   enough.

   | Service | Tool | Sign in |
   |---|---|---|
   | GitHub | [GitHub CLI](https://cli.github.com) | `gh auth login` |
   | GitLab | [GitLab CLI](https://gitlab.com/gitlab-org/cli) | `glab auth login` |
   | Azure DevOps | [Azure CLI](https://aka.ms/installazurecli) | `az login` |
2. In the command palette, open **Extensions** and turn on **Reviews**.
3. Press `Ctrl+Shift+R` (`Cmd+Shift+R` on macOS), or choose **Reviews** in the
   command palette. It opens in a new tab for the folder of the pane you are in,
   and types nothing into that pane. You can also run it in any shell:

```sh
amx review
```

To use another key, open the command palette, select **Reviews** and press `F2`
([shortcut editor](shortcuts.md#customize-a-shortcut-in-the-palette)). In a
pane in a remote shell the tab shows your reviews without a folder. In a WSL
pane it runs inside that Linux distribution.

The standalone executable uses `automexia review`. On Windows use `amx review`,
which makes the shell wait for the screen. It runs in your shell, so in WSL or
over SSH it needs Automexia's command and `gh`, `glab` or `az` installed on that
side.

## Comments drafted by AI apps

With the [AI app connector](connector.md), an AI app can draft comments on a
pull request. They appear on their lines, marked with the app's name, as part of
your review, and are sent only when you send it.

## Several accounts

Every account `gh` is signed in to and every GitLab `glab` is signed in to is
asked, so work and personal share one list. When there are several of a kind,
each line says which account found it. Add one with `gh auth login` or
`glab auth login`, with `--hostname <host>` for GitHub Enterprise or a GitLab
of your own. A pull request two accounts both know is listed once, and opened
with the account that listed it. If one account cannot be asked, the list says
why and shows the others.

On Azure DevOps, every organization of the account `az` is signed in to is
asked, up to ten. Azure DevOps personal access tokens given to
`az devops login` are not used; sign in with `az login`. Automexia never reads
the token: `az` signs each request itself. A service that is not signed in is
left out of the list, so run its sign-in command again if its requests are
missing.

Automexia changes nothing in `gh`'s settings for this and stores no token: for
an account that is not the one in use, it reads the token from
`gh auth token`, keeps it in memory, and passes it to that one `gh` run. A
version of `gh` that cannot list its accounts shows the account in use. `glab`
keeps one account for each GitLab and Automexia never reads its token.

## The inbox

Requests are listed in three groups: waiting for your review (the longest
waiting first), yours, and others you take part in (both newest first). On
GitLab, the last group is the merge requests assigned to you; on Azure DevOps,
the ones you are a reviewer of and have already voted on. A pull request is
written `owner/name#12`, a merge request `group/project!12` and an Azure DevOps
pull request `project/repository!12`. Each group shows up to 50 for an account;
the rest are on the web. Azure DevOps does not say when a pull request last
changed, so its age is from when it was opened.

| Key | What it does |
|---|---|
| `j` `k`, arrows | Move |
| `Enter` | Open the pull request |
| `/` | Search, or open a pull request by name |
| `i` | Show the [issues assigned to you](#issues-assigned-to-you) |
| `d` | Show the [deployments waiting for you](#deployments-waiting-for-you) |
| `o` | Open it in the web browser |
| `R` | Ask again |
| `?` | Show the keys |
| `q` | Leave |

## Search

Press `/`, type, and press `Enter`. The words are
[GitHub's own search words](https://docs.github.com/en/search-github/searching-on-github/searching-issues-and-pull-requests),
so `is:merged token` or `author:sam repo:acme/web` work, and closed and merged
pull requests are found too. Unless the search names where to look (`repo:`,
`org:`, `user:`, `author:`, `involves:` and the like), only pull requests that
involve you are searched. `Esc` goes back to the inbox.

GitLab is asked for the same words in titles and descriptions. It understands
`repo:group/project`, `author:name` and `is:open`, `is:merged` or `is:closed`,
and without `repo:` or `author:` it searches what you review, wrote or are
assigned to.

Azure DevOps is searched by title. It understands `repo:project/repository`,
`project:name`, `author:@me` and `is:open`, `is:merged` or `is:closed`, and
without the first three it searches what you review or wrote. A name with a
space cannot be given to `repo:` or `project:`.

To open one directly, give `/` its name, `acme/web#41`, `group/project!41` or
`project/repository!41`, or paste its web address.

The same search also looks in places that are on your computer, and lists what
holds every word under the pull requests, ten of each:

- **Commits in this folder:** the messages of commits on any branch of the
  clone you opened Reviews in.
- **Decisions in this folder:** its [recorded decisions](#decisions), as they
  are in your checkout.
- **Saved chats:** the chats you imported, while **Chats** is turned on under
  Extensions.

Words with a colon, such as `repo:acme/web`, are for the services and are left
out here. `Enter` on one of these reads it, and `Esc` goes back. What is on your
computer is still listed when no service can be asked.

## Issues assigned to you

Press `i` in the list for the open issues assigned to you on GitHub and GitLab
and the work items assigned to you on Azure DevOps, the newest change first. An
account shows up to 50. A work item is listed until it is Closed, Done or
Removed.

`Enter` reads one with its description and its first 100 comments, and `o`
opens it in the web browser. Nothing is written to the service.

`b` starts a branch for it in the folder you opened Reviews in, which has to be
a clone of its repository (for a work item, of any repository of its project).
The branch is named from the number and the title, such as
`12-fix-login-button`, and starts from the remote's default branch as last
fetched. The screen says both and waits for `y`, then creates the branch and
switches to it with `git switch`, so your Git hooks run as usual. It is not
pushed. When the name is taken, or your uncommitted changes are in the way,
Git refuses, nothing changes and the screen says why. To undo it, switch back
with `git switch -` and remove it with `git branch -d <name>`.

## Deployments waiting for you

Press `d` in the list for the deployments that wait for your approval, the
longest waiting first: GitHub Actions runs whose environment you may approve,
blocked GitLab deployments, and Azure Pipelines approvals assigned to you.

No service lists these across all your repositories, so up to ten per account
are looked at: the repository of the folder you opened Reviews in, those with
a pull request in your list, and on GitHub those an unread notification asks
you to approve a deployment in. The screen says how many it looked at. Open
Reviews inside a clone to include its repository.

`a` approves the one under the cursor and `x` rejects it. Each asks for `y`
first, because a deployment cannot be taken back by rejecting it afterwards.
No comment is sent with it. Automexia sends only that decision; the service
checks whether you may make it and says so when you may not. GitLab lists
every blocked deployment of a project, and approving one needs GitLab Premium
or Ultimate.

## A pull request

Before the code comes what it is for and how it fares: its size and a rough
reading time, checks that failed or are still running, what reviewers decided,
its files, the description and the discussion. A file is marked when it
deserves a closer look: it changes what CI runs, dependencies or a database
migration, touches sign-in or secrets, or takes tests away. These marks come
from the file's path and size of change, so they are hints, not a review.

Descriptions and comments are shown as text. HTML tags and hidden
`<!-- -->` comments are left out, and code is kept as written. `o` shows
the page as GitHub draws it.

`Enter` reads the changes, one file at a time, with line numbers and the
comments on those lines. Shapes and contracts come first, then code, tests,
documentation and generated files.

| Key | What it does |
|---|---|
| `Space` | Mark the file viewed and go to the next one not viewed |
| `c` | Comment on the line, or edit your comment |
| `S` | Write the summary and send your review |
| `]` `[` | Next or previous file |
| `PageUp` `PageDown`, `Ctrl+U` `Ctrl+D` | Scroll |
| `Esc` | Go back |

Viewed marks last while the screen is open. A file that changes is marked as
not viewed again.

No service sends the lines of a binary or very large change, and at most 100
files are read; `o` opens those on the web.

Azure DevOps gives no diff, so both versions of each changed file are fetched
and compared on your computer. A large pull request takes longer to open there,
and a file over 512 KiB shows no lines.

## Security alerts

The summary of a pull request points out what deserves a look before it is
merged, and the merge screen reminds you:

- **A key or token on an added line**, on all three services. Automexia looks
  for common shapes, such as AWS, GitHub, GitLab, Slack and Google keys and
  private key blocks, in the lines the change adds. It catches common
  accidents and is not a full scanner: it does not search earlier commits or
  files too large to be shown. The value is not repeated, and the file and
  line are named. If it is real, treat it as leaked and replace it.
- **Added packages with known flaws**, on GitHub, from its dependency review.
- **Code scanning alerts on added lines**, on GitHub, from the results for the
  pull request.

GitHub gives the last two only where the repository has them turned on and
your account may read them; private repositories may need a paid plan. When it
does not answer, the summary says which was not checked. GitLab's and Azure
DevOps' own security findings are read on the web. A short list of alerts is
shown, the worst first.

## Stacked pull requests

A pull request that goes into the branch of another open one, or that others
are built on, shows the whole stack under its title, the bottom first, with a
pointer at the one you are reading. When a request is still open below it,
the merge screen says that merging puts the change into that branch, not past
it.

The stack is worked out from branch names, so it needs no tool that made it and
is the same on GitHub, GitLab and Azure DevOps. The 100 most recently changed
open requests of the repository are looked at, up to 20 below and 20 above. A
branch in someone's copy of the repository is never taken for one of yours,
and nothing is stacked on the default branch.

## Commit by commit

Press `H` on the summary to read a change the way it was built, which helps when
one pull request holds many steps, as work by an AI agent often does. The commits
are listed oldest first; `Enter` shows what one changed, `n` and `p` go to the
next and the previous commit, `]` and `[` to another file of it, and `Esc` goes
back. Commits are only read here: comments, viewed marks and your review belong
to the whole change. The first 100 commits are listed, and Azure DevOps commits
are read on the web (`o`).

## Trying a change

Reading a change does not show that it works. Start `automexia review` inside a
clone of the repository, press `t` on the summary and type the command that
tries it, such as `cargo test`. The screen shows the command, who wrote the
code and which commit it is, and warns when it comes from a copy of the
repository. Only `y` starts it.

Automexia then makes a fresh copy of exactly the commit you are reading, as a
Git worktree, runs the command there and removes the copy afterwards. Your own
files and branches are not touched. The output appears as it arrives; `x` stops
the program and everything it started, `Esc` leaves it running while you read,
and leaving the screen ends it. The result shows on the summary, and `t` on the
screen that sends your review adds it to your words. The command is remembered
for each repository.

> **This runs someone else's code on your computer, as you.** It can read your
> files and use your network. Variables whose names look like secrets, such as
> `GH_TOKEN`, `AWS_SECRET_ACCESS_KEY` or `SSH_AUTH_SOCK`, are not passed on,
> but the copy is not a sandbox. Read the change first, above all when you do
> not know who wrote it.

The command is one program with its arguments. Quotes keep words together, and
there is no shell, so put several steps in a script and run that. The program
gets no input. The copy holds only what Git holds: nothing is installed, and
submodules are not fetched. Your clone's Git hooks do not run for the copy.

## Conversations

Comments on lines show under their line, with the replies under each; a
resolved conversation takes one line. With the cursor on one:

| Key | What it does |
|---|---|
| `r` | Write a reply; `Esc` or `Ctrl+S`, then `y`, sends it |
| `v` | Resolve it, or open it again, after `y` |
| `a` | Commit the change it suggests to the pull request's branch, after `y` |

A reply you did not send is kept while the screen is open. On GitHub, which
conversations are resolved comes from its GraphQL API; where that is not
available, everything still reads and only resolving is missing.

## Suggested changes

A comment can propose new text for the lines it is on, in a `suggestion` code
block, as GitHub and GitLab do. With the cursor on such a conversation, `a` asks
to commit the last one suggested in it, and `y` commits it to the pull request's
branch as "Apply a suggested change to" and the file's name. Read the block and
the lines above it first: that is what gets committed. The question also says
when the file is one the summary marks, such as one that changes what CI runs.

Nothing is committed when new commits arrived since you read the pull request,
when the lines it was written for have changed, when the comment holds two
suggestions, or when it holds characters that would not show, such as ones that
reorder text. Those are for the web (`o`). On GitLab, a comment written before
the newest commit is also left to the web.

The commit is made by your GitHub or GitLab account, which needs the right to
push to that branch, also when it is in someone's copy of the repository. It is
not signed and has no `Signed-off-by` line, so a repository that requires either
may refuse it. Azure DevOps has no suggested changes.

## Decisions

When a review settles something that should be remembered, such as "use
passkeys, keep e-mail as a fallback", press `D` on the summary or while reading.
The first line says what was decided and the rest why. `Esc` or `Ctrl+S`, then
`y`, commits it to the pull request's branch as a small Markdown file, so it is
merged with the change it is about:

```text
docs/decisions/2026-12-23-use-passkeys-keep-e-mail-as-a-fallback.md

# Use passkeys, keep e-mail as a fallback

- Date: 2026-12-23
- Pull request: acme/web#41
- Files: src/auth/token.rs, docs/login.md

Fewer support requests.
```

The date is the UTC day, the files are the first 20 the pull request changes,
and Git records who committed it. Nothing is committed when new commits arrived
since you read the pull request. The words stay while the screen is open if you
answer `n` or the commit is refused. As with suggested changes, the commit is
not signed or signed off, and Azure DevOps is not offered it.

A later pull request that changes a file a decision names shows that decision
on its summary, so it is not undone by accident. The newest 30 records on the
base branch are read, and only file names are compared: a decision about an
idea that now lives in another file is not found.

## Checks

`C` on the summary lists the checks, failures first. `Enter` on a GitHub
Actions job shows its log where the first error is, and on a GitLab pipeline
job shows how its log ends. On Azure DevOps the checks are the builds that
branch policies run and the statuses other systems post; `Enter` on a build
shows its log where the first error is, and `r` queues the failed builds
again. `r` asks `y / n` first. Checks from other services, and pipelines
started by a pipeline, are read on the web (`o`).

## Merging

`m` on the summary reads the pull request again and shows what stands in the
way: conflicts, a base branch with newer commits, approvals or checks the
rules require. Only the ways of merging the repository and branch allow are
offered. `Enter` on one asks `y / n`. You can also delete the branch, when it
is in the repository and GitHub does not delete it by itself, and, where the
repository allows auto-merge, have GitHub merge once its checks and rules
allow.

What is merged is what you read: if new commits arrived, nothing is offered
until `R` has read them, and the service is told which commit you mean.

On GitLab, the project decides whether squashing is offered and how merge
commits are made, and it can merge once the pipeline succeeds.

On Azure DevOps, the branch's merge strategy policy decides what is offered,
and "once checks and rules allow" turns on auto-complete. Completing happens
after it is asked for, so the screen looks a few times and says if it is not
done yet.

## Your review

Press `c` on a line of a change to comment on it. `Esc` or `Ctrl+S` keeps what
you wrote, and clearing the words removes the comment. Nothing is sent yet:
comments wait, shown under their lines.

`S`, from the summary or while reading, shows what would be sent: your
comments, the summary (`e` writes it) and the files you have not viewed.
Choose **Comment only**, **Approve** or **Request changes** and press `Enter`.
Only an approval can be sent without a summary. After sending, the next pull
request waiting for you opens.

| Key | What it does |
|---|---|
| `j` `k` | Move between the decisions and your comments |
| `Enter` | Send with the decision, or edit the comment |
| `e` | Write the summary |
| `x` | Delete the comment |
| `Esc` | Go back without sending |

The review is of the commit you read. If new commits arrived, nothing is sent:
`R` reads them, and your comments move with their lines. A comment whose line
is gone can be moved into the summary. If no answer comes, the screen says so;
check on the web before sending again.

On GitLab, comments are first saved as unsent comments and then published
together. Publishing sends every unsent comment you have on that merge request,
so if you wrote some on the web, nothing is sent until you send or delete them
there. GitLab versions that cannot record a request for changes publish your
words, and the screen says the request was not recorded.

On Azure DevOps there are no unsent comments: each comment is posted as its own
conversation, in order, and then your vote. If one is refused, the ones already
posted are deleted. Azure DevOps tells others about each comment, and a deleted
one stays visible as deleted. **Approve** votes "Approved" and **Request
changes** votes "Waiting for the author". A summary sent with an approval is
posted as a closed conversation, so that a rule about open comments does not
hold the merge.

What you wrote lasts while the screen is open, and leaving with words not sent
asks first.

## Plain text

`amx review --plain` prints the inbox and exits, which also happens when the
output is not a terminal.
