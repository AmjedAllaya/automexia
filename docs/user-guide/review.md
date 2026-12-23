# Reviews

The review screen lists the pull requests waiting for you, reads them in the
terminal, sends your review and merges. It changes something on GitHub only
when you ask: sending a review or a reply, resolving a conversation, merging,
or running failed checks again.
Replying and resolving conversations are part of it too.

## Set up

1. Install the [GitHub CLI](https://cli.github.com) and run `gh auth login`.
2. In the command palette, open **Extensions** and turn on **Reviews**.
3. Run it in any shell:

```sh
amx review
```

The standalone executable uses `automexia review`. On Windows use `amx review`,
which makes the shell wait for the screen. It runs in your shell, so in WSL or
over SSH it needs Automexia's command and `gh` installed on that side.

## Several accounts

Every account `gh` is signed in to is asked, so work and personal share one
list, and each line says which account found it. Add one with `gh auth login`,
with `--hostname <host>` for GitHub Enterprise. A pull request two accounts
both know is listed once, and opened with the account that listed it. If one
account cannot be asked, the list says why and shows the others.

Automexia changes nothing in `gh`'s settings for this and stores no token: for
an account that is not the one in use, it reads the token from
`gh auth token`, keeps it in memory, and passes it to that one `gh` run. A
version of `gh` that cannot list its accounts shows the account in use.

## The inbox

Pull requests are listed in three groups: waiting for your review (the longest
waiting first), yours, and others you take part in (both newest first). Each
group shows up to 50; the rest are on the web.

| Key | What it does |
|---|---|
| `j` `k`, arrows | Move |
| `Enter` | Open the pull request |
| `/` | Search, or open a pull request by name |
| `o` | Open it in the web browser |
| `R` | Ask GitHub again |
| `?` | Show the keys |
| `q` | Leave |

## Search

Press `/`, type, and press `Enter`. The words are
[GitHub's own search words](https://docs.github.com/en/search-github/searching-on-github/searching-issues-and-pull-requests),
so `is:merged token` or `author:sam repo:acme/web` work, and closed and merged
pull requests are found too. Unless the search names where to look (`repo:`,
`org:`, `user:`, `author:`, `involves:` and the like), only pull requests that
involve you are searched. `Esc` goes back to the inbox.

To open one pull request directly, give `/` its name, `acme/web#41`, or paste
its web address.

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

GitHub does not send the lines of a binary or very large change, and lists at
most 100 files at a time; `o` opens those on the web.

## Conversations

Comments on lines show under their line, with the replies under each; a
resolved conversation takes one line. With the cursor on one:

| Key | What it does |
|---|---|
| `r` | Write a reply; `Esc` or `Ctrl+S`, then `y`, sends it |
| `v` | Resolve it, or open it again, after `y` |

A reply you did not send is kept while the screen is open. Which
conversations are resolved comes from GitHub's GraphQL API; where that is not
available, everything still reads and only resolving is missing.

## Checks

`C` on the summary lists the checks, failures first. `Enter` on a GitHub
Actions job shows its log where the first error is. `r` runs the failed jobs
of the failed runs again, after you answer `y`. Checks from other services
are read on the web (`o`).

## Merging

`m` on the summary reads the pull request again and shows what stands in the
way: conflicts, a base branch with newer commits, approvals or checks the
rules require. Only the ways of merging the repository and branch allow are
offered. `Enter` on one asks `y / n`. You can also delete the branch, when it
is in the repository and GitHub does not delete it by itself, and, where the
repository allows auto-merge, have GitHub merge once its checks and rules
allow.

What is merged is what you read: if new commits arrived, nothing is offered
until `R` has read them, and GitHub is told which commit you mean.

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
is gone can be moved into the summary. If GitHub does not answer, the screen
says so; check on the web before sending again.

What you wrote lasts while the screen is open, and leaving with words not sent
asks first.

## Plain text

`amx review --plain` prints the inbox and exits, which also happens when the
output is not a terminal.
