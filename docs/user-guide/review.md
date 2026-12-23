# Reviews

The review screen lists the pull requests waiting for you and reads them in
the terminal. It changes nothing on GitHub: commenting, approving and merging
are not part of it yet.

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
| `]` `[` | Next or previous file |
| `PageUp` `PageDown`, `Ctrl+U` `Ctrl+D` | Scroll |
| `Esc` | Go back |

Viewed marks last while the screen is open. A file that changes is marked as
not viewed again.

GitHub does not send the lines of a binary or very large change, and lists at
most 100 files at a time; `o` opens those on the web.

## Plain text

`amx review --plain` prints the inbox and exits, which also happens when the
output is not a terminal.
