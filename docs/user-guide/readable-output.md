# Readable output

Most command output is plain text with no markup, yet nearly every tool lays it
out the same few ways: headings, `Label: value` facts, lists of names, status
lines such as `Compiling serde v1.0`, log lines, diagnostics and prompts, with
sizes, versions, paths and durations inside them. Automexia recognizes those
*shapes*, never a particular command, and colors them so a screen of output can
be scanned instead of read word by word.

It works the same for `apt`, `git`, `docker`, `cargo`, `npm`, `pip`, `kubectl`,
build and test logs, and for any tool Automexia has never heard of.

## What you see

| Shape | Look |
|---|---|
| Section headings (`Summary:`, `==> Installing`, `# Notes`, an underlined title) | Bold accent color |
| Names listed under a heading | Soft green |
| `Label: value` facts and `key=value` pairs | Quiet label, then the values |
| Leading action word (`Compiling`, `Unpacking`, `Get:1`) | Bold accent color |
| The thing acted on, beside its version (`tar (1.35)`, `serde v1.0`) | Blue name, purple version |
| Sizes, durations, counts, percentages, numbers | Blue |
| Zero (`0 failed`, `Removing: 0`) | Dimmed, so non-zero stands out |
| Paths, `file:line:col`, URLs | Path or accent color |
| Addresses, ports, hashes and ids | Purple or muted |
| Timestamps and separators | Muted |
| `error`, `warning`, `ok`, `✓`, `✗` | Bold red, amber, green |
| Unified diffs | Green added lines, red removed lines, accent hunk headers |
| Compiler and linter messages (`-->`, gutters, `^^^`, `main.c:12:5: error:`, `src/app.ts(12,5): error TS2322:`, `12:5  error  message  rule`) | Muted gutter, carets in the message's color, blue underline of related code, path and line colors, quiet codes and positions |
| Confirmation prompts (`Continue? [Y/n]`, `[y/d/N]`, `Do you want to continue?`) | Bold question, accent choice group |
| Requests and key presses (`Enter a value (default: 8080):`, `Press any key to continue`) | Bold verb, accent keys and choices, muted hints |
| Progress bars, spinners, rates (`[=====>    ] 45%`, `⠋ Installing…`, `3.2MB/s`, `[1/4] Resolving…`) | Colored bar fill with quiet brackets, accent action word, blue rates |
| Tables (`kubectl get pods`, `docker ps`, `helm list`, `systemctl list-units`) | Heading-colored column titles, green running, amber pending and red failed state cells |
| Git status, pushes and diffstats (`modified:   src/main.rs`, ` M src/main.rs`, `! [rejected]`, `1a2b3c4..5d6e7f8`, `12 ++++----`) | Amber modified, green new, red deleted and conflicts, per-letter short status codes, green and red diffstat bars |
| JSON, YAML and TOML (`"name": "widget"`, `enabled: true`, `host = "0.0.0.0"`) | Accent keys, quoted strings, blue numbers, and `true`, `false` and `null` in their own colors |
| Test and build results (`5 passed, 1 failed`, `..F.s..`, `ok 1 - adds`, `--- PASS: TestAdd`, `Failures: 1`) | Green passes, red failures, amber skips, dim zeros, one color per test in a progress run |
| Infrastructure plans (`# aws_instance.web will be created`, `+ resource "…" {`, `Plan: 1 to add, 0 to change, 1 to destroy.`) | Green creates, amber updates, red destroys and replacements, quiet placeholders, colored counts and apply progress |
| File listings and trees (`ls -l`, `tree`) | Quiet permissions, bold blue directories, green executables, purple links and quiet tree lines |
| Disk and socket tables (`df -h`, `lsblk`, `netstat -tulpn`) | Heading-colored column titles, amber usage from 75% and red from 90%, colored socket states |
| Environment variables and volume mappings (`HOME=/home/user`, `PATH=/usr/bin:/bin`, `-v /host:/data`) | Accent names, path colors for the values, one color for a whole `PATH` list |
| SQL, Markdown and box-drawing tables (` id \| name` over `----+----`, `+----+` borders, `\|---\|---\|`, `│`, `-[ RECORD 1 ]`) | Heading-colored column titles, quiet borders and separators, quiet `NULL`, labeled keys in expanded records |
| HTTP, ping and sockets (`HTTP/1.1 404 Not Found`, `GET /index.html HTTP/1.1`, `0% packet loss`, `ESTAB`, `TIME-WAIT`) | Status codes colored by class (green 2xx, blue 1xx and 3xx, amber 4xx, red 5xx), quiet protocol versions, packet loss and connection states colored by health |
| Stack traces and how a program ended (`at handler (index.js:14:22)`, `File "app.py", line 12`, `ValueError:`, `exit status 2`, `Killed`) | Quiet markers, blue function names, path colors, red error types and non-zero exit codes |
| Checkboxes and selection menus (`[x]`, `[ ]`, `❯ npm` with its options) | Green ticks, quiet empty boxes, accent highlighted entry |
| Password, passphrase, PIN, code and username prompts (`[sudo] password for alice:`) | Bold amber secret word, blue account name, and a lock, shield or person icon after the prompt |

Colors come from your active theme, so light and dark themes both stay
readable, and emphasis never relies on color alone: headings, actions and
statuses are also bold.

## Password and login prompts

When a program asks for a password, a passphrase, a PIN, a verification code or a
username (`sudo`, `ssh`, `git`, cloud and database tools), Automexia marks the
prompt so it stands out: the word it asks for is bold, the account it is for is
colored, and one small icon (a lock, a shield or a person) appears after it.

What you type is never touched. Automexia only looks at the prompt a program
printed, never at the answer, so a password you type is not read, recolored,
stored or logged by this feature, whether the program hides it or echoes it. The
icon is drawn over an empty cell in the picture Automexia paints; it is not part
of the terminal's text, so copying, searching and scrollback are unchanged. It
works the same inside `ssh`, containers and WSL, because it goes by the prompt's
wording. Turn the icon off with `icons = false` below.

## Prompts, confirmations and menus

Questions a program asks you get the same treatment: the question is bold, the
answers it offers (`[Y/n]`, `[1-4]`, `Ctrl-C`, `'yes'`) are in the accent color,
and hints such as `(default: 8080)` are quiet. Checkboxes show a green tick when
selected and a quiet box when not, and the highlighted entry of a selection menu
is picked out against its options.

Automexia only does this when the wording is plainly a request. A sentence that
happens to start with `Press` or `Enter`, a log line, or a reply you are reading
stays as it is. Answers you type are never recolored by this feature.

## Progress and long-running work

Bars are colored where they are filled and quiet where they are empty, so you see
how far along a download or build is at a glance, next to the `45%` that goes with
it. A spinner glyph is picked out, and the action word after it (`Installing`,
`Resolving`) is bold, as are step prefixes such as `[1/4]`, `Step 3/9` and
`[ 45%]`. Rates (`3.2MB/s`, `38.2it/s`) and `12.3MB/45.6MB` read as numbers
instead of file paths, and `Done in 3.4s.` or `Pull complete` turn green.

## Stack traces and exit states

Frames of a stack trace keep their `at` or `File` marker quiet, show the function
name in one color and the file and line in the path colors, so a long trace is a
column you can scan. The error type that opens a report (`ValueError:`,
`java.io.IOException:`) is red, a warning type is amber, a non-zero exit code
(`exit status 2`, `exited with code 127`) is red and `0` is green, and a program
that was stopped (`Segmentation fault (core dumped)`, `Killed`) is picked out.
Rows that are not shaped like these, including ordinary sentences, are left
alone.

## Test and build results

Test and build summaries color each count by what it counts: `5 passed` is green,
`1 failed` and `2 errors` are red, `3 skipped` and `1 warning` are amber, and a
zero (`0 failed`) is dimmed because nothing happened. The same goes for a banner
such as `=== 1 failed, 10 passed in 0.5s ===`, for a counted label (`Failures: 1`,
`errors=2`), and for a progress run like `..F.s...x`, where each dot, `F` and `s`
gets its own color. A test line that ends in `... ok`, a TAP `ok 3 - adds` or
`not ok`, a `--- PASS:` marker and a `test result: ok.` summary are picked out the
same way. Words that only look like a result in an ordinary sentence, and text
such as `x.x.x`, are left alone.

## Data formats

Configuration and API output is easier to scan when keys stand apart from values.
In JSON, quoted keys such as `"name":` get the label color while the string, number
and `true`, `false` or `null` after them keep their own. In YAML the `key:` already
did; a TOML or INI pair (`host = "0.0.0.0"`) now gets the same treatment. A quoted
word inside a sentence (`cat: '/etc/x': Permission denied`) is not mistaken for a
key, and the words `true` or `null` in ordinary prose are left alone.

## Version control

Changed files are colored by what happened to them: `modified:` is amber, `new file:`
is green, `deleted:` and merge conflicts (`both modified:`, `CONFLICT`) are red,
`renamed:` is blue, and the files themselves use the path colors. The short form
(` M src/main.rs`, `?? notes.md`) colors each status letter. A push or fetch row
marks `[rejected]` in red and `[new branch]` in green, a commit range such as
`1a2b3c4..5d6e7f8` reads as an identifier, and a diffstat shows its `+` run in green
and its `-` run in red, with the same colors in `12 insertions(+), 4 deletions(-)`.
Single letters in an ordinary sentence (`A README.md`) are left alone.

## Tables

Output printed as aligned columns gets its column titles picked out, and a cell
that opens with a state word is colored by what it says: `Running`, `Up`,
`Completed` and `Active` are green, `Pending`, `Terminating` and `Unknown` are
amber, and `CrashLoopBackOff`, `Failed`, `Exited` and `NotReady` are red. This
applies to `kubectl get`, `docker ps`, `helm list`, `systemctl list-units` and any
other tool that prints a titles row with rows lined up beneath it, including
listings with a dashed underline. The words are only colored inside such a table,
so a sentence like `The pod is Running` stays plain.

## Compiler and linter messages

Compiler output is mostly locations and severities, and both now stand out. A
location such as `main.c:12:5:`, `Widget.java:30:` or `src/app.ts(12,5):` gets the
path colors with the line and column as numbers, `error` and `warning` take their
colors even without a colon (`error TS2322:`), and the message code (`TS2322`,
`C0114`, `F401`) is picked out. Under a source excerpt, the carets of the problem
(`^^^`) take the color of the message above them and the dashes under related code
(`---`) are blue. Linter rows laid out in columns (`  12:5  error  'x' is not defined
no-undef`) quiet the position and the rule and color the severity. A file name
without a line (`see main.c for details`), a host and port (`example.com:443`) and a
row with single-space gaps are left alone.

## Infrastructure plans

A Terraform-style plan reads at a glance. The comment above each resource colors
what will happen (`will be created` green, `will be updated in-place` amber,
`will be destroyed` and `must be replaced` red), the `+`, `~`, `-` and `-/+`
symbols inside the plan take the same colors, `(known after apply)` is quiet, and
the summary colors each count by what it counts: `Plan: 2 to add, 1 to change, 2 to
destroy.` and `Resources: 2 added, 1 changed, 2 destroyed.` Apply progress names
the phase (`Creating...`) and marks `Creation complete after 12s` as done. The
symbols are only colored inside a plan, so ordinary `+` and `-` bullets and a
sentence like `3 added to the list` are left alone.

## HTTP, ping and sockets

An HTTP exchange shows its status by class: `HTTP/1.1 200 OK` is green,
`301` and `100` are blue, `404` is amber and `503` is red, and the same colors
apply to the code in an access log line (`"GET /index.html HTTP/1.1" 404 153`).
The protocol version (`HTTP/2`) is a version, not a path. In `ping`, the
`min/avg/max` values are timings and `0% packet loss` is green, `33.3%` amber and
`100%` red. In a socket table (`ss`, `netstat`), `ESTAB` is green, `LISTEN` is
quiet and the winding-down states (`TIME-WAIT`, `CLOSE-WAIT`) are amber. A number
in a sentence (`status 404 means not found`) and a state word outside a table are
left alone.

## SQL, Markdown and box-drawing tables

Tables that a database client or Markdown draws with separators read like the
aligned ones. The column titles are headings, the borders and the `|` or `│`
between cells are quiet, an empty value (`NULL`) is quiet, and in expanded
`psql` output each key is a label under its `-[ RECORD 1 ]` line. A row that
starts with a number (` 1 | alice`) is a data row, not a code excerpt. A pipe in a
shell command (`cat a | grep b`), a pipe in a sentence and a header with no
border under it are left alone.

## Disk and socket tables

Tables that right-align their numbers read like the others. In `df -h` the
column titles are headings and the usage column turns amber from 75% and red
from 90% (`95%` on `/data`), so a filling disk stands out. `lsblk` and
`netstat` get headings too, and `netstat` colors its states (`ESTABLISHED` green,
`TIME_WAIT` amber, `LISTEN` quiet). A percentage in another column and rows of
capitalised words that do not line up are left alone.

## File listings and trees

`ls -l` rows have quiet permission strings and names that show what they are:
directories are bold and colored, executables are green, links are purple with
their target as a path. A file name is never colored as a number or a version
(`2024`, `v1.2.3.tar.gz` stay plain). `tree` output has quiet connectors, and a
name with entries below it is a directory. A word like `drwxr-xr-x` in a
sentence, or `|--` with no tree above it, is left alone, and colors your own `ls`
already prints are kept.

## What it never does

* It never changes text. Selecting, copying, searching, scrollback and piped
  data always see exactly what the program printed.
* It never styles, stores or logs what you type at a password or login prompt.
* It never overrides a program's own colors, bold or dim, and selection and
  search highlights always win. Only text drawn in the default color is
  recolored.
* It never touches full-screen programs (editors, `htop`, `less`, `tmux`) or
  anything that captures the mouse, and it never colors your prompt or what you
  type.
* It does not guess: rows that are over budget, contain control characters, or
  are only partly on screen stay plain, and ordinary sentences are left alone.

## Turning it down or off

Everything is optional and lives in the configuration file:

```toml
[presentation]
output-structure = true   # false: no structural recoloring at all

[presentation.structure]
headings = true   # headings, list items, labels, action words, prompts
values = true     # sizes, versions, paths, URLs, addresses, numbers
status = true     # error / warning / success / info words and symbols
diffs = true      # added, removed and hunk lines of a diff
emphasis = true   # bold for headings, actions and statuses
dim-zero = true   # quiet zeroes so counts that matter stand out
icons = true      # lock, shield or person icon after password and login prompts
```

`presentation.output-highlighting = false` also turns structural recoloring off,
because it is the master switch for coloring detected output. The package
progress colors that existed before keep their own look and switches.

## If something looks wrong

Tell us the command and paste the row. Because rules are shape-based, a wrong
color is a rule to improve, not a command to special-case. The rule reference
([Output structure](../OUTPUT-STRUCTURE.md)) explains each rule and how to add
a regression fixture for it.
