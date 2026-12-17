# Output structure engine

Automexia colors ordinary command output by *shape*, not by command. This page
is the rule reference for contributors. The user-facing description is
[Readable output](user-guide/readable-output.md); the decision record is
[ADR 0106](adr/0106-general-output-structure-engine.md).

## Ownership and eligibility

Per logical (soft-wrap-joined) row the classification pass applies, in order:

1. **Package-progress recognizer** (`operational_progress`) keeps its exact
   established colors and switches.
2. **Severity/domain classifier** (errors, warnings, Kubernetes rows). Any row it
   classifies keeps its row-wide treatment.
3. **Structure engine** (this page) only for rows neither of the above claimed.

The engine runs only when the pane is output-eligible (not on the alternate
screen, not mouse-captured), never on prompt or editable-input rows (a prompt
is a hard boundary for block context), and never on a row whose text is
incomplete (clipped first fragment, over the 32 KiB row ceiling or the 64 Ki
cell budget). It returns byte ranges tagged with a `FieldRole`; the terminal
text is never rewritten.

## Layers

The engine lives in `automexia-ui-model/src/output_structure*`. It is pure and
renderer-independent. Layers run in this order, and the first match wins:

| Layer | Module | Recognizes |
|---|---|---|
| Eligibility | `lexer` | Rows over budget or with control characters are opaque. Tabs are whitespace. |
| Lexing | `lexer` | Whitespace words, quoted spans kept whole (`'…'`, `"…"`, `` `…` ``), wrapping punctuation trimmed. At most 192 words per row. |
| Token shapes | `shapes` | URL, path (`rooted`, `relative`, Windows, UNC, `:line:col`, colon-joined rooted lists such as `PATH` and `/host:/container`), flag, network (IPv4/6, CIDR, MAC, `host:port`), timestamp (ISO, syslog, `date`, access-log, git), size, duration, percent, counter (`3/8`), identifier (hash, UUID, pointer), number and zero, version, architecture. |
| Adjacency | `lines` | A word beside a version is the *subject* (`tar (1.35)`, `lodash@4`, `name==1.2`, `tool-1.0.2`, optionally past an architecture). `key=value` yields a label, and its value is read on its own (`HOME=/home/user` is a label and a path; `--out-dir=/tmp/out` stays one flag). |
| Credential prompts | `credentials` | A short, request-shaped label that asks for a secret, a code or an account name (`[sudo] password for alice:`, `Enter passphrase for key '…':`, `Verification code:`, `Username for '…':`). See [Credential prompts](#credential-prompts). |
| Traces | `traces` | Stack frames (`File "app.py", line 12, in main`, `at handler (/srv/app/index.js:14:22)`, `at pkg.Class.method(Main.java:42)`), error type labels (`ValueError:`, `java.io.IOException:`), exit codes (`exit status 2`), signal deaths (`Segmentation fault (core dumped)`, `Killed`). See [Stack traces and exit states](#stack-traces-and-exit-states). |
| Tables | `tables` | Column titles over aligned rows (`NAME   READY   STATUS`, `CONTAINER ID   IMAGE`, a dashed underline), and state words in the cells (`Running`, `CrashLoopBackOff`, `Up`, `Exited`); titles whose numbers are right-aligned (`df`, `lsblk`, `netstat`) and the severity of a usage percentage. See [Tables](#tables). |
| Diagnostics | `diagnostics` | Compiler and linter locations (`main.c:12:5:`, `app.ts(12,5):`), severity and code (`error TS2322:`, `C0114:`), stylish linter rows (`12:5  error  message  rule`), and the underline runs of a source excerpt (`^^^`, `---`). See [Compiler and linter messages](#compiler-and-linter-messages). |
| Plans | `plans` | The outcome of a planned change (`# aws_instance.web will be created`), the symbols of a plan (`+`, `-`, `~`, `-/+`, `<=`), counted outcomes (`Plan: 1 to add, 0 to change, 1 to destroy.`, `Resources: 2 added, 1 changed`), placeholders (`(known after apply)`), and apply progress (`Creating...`, `Creation complete after 12s`). See [Infrastructure plans](#infrastructure-plans). |
| Separated tables | `pipes` | Tables drawn with separators: `psql` (` id \| name` over `----+----`), MySQL (`+----+` borders), Markdown (`\|---\|---\|`), box drawing (`│`, `├──┼──┤`), and the `-[ RECORD 1 ]` rows of expanded `psql` output. See [Separated tables](#separated-tables). |
| Listings | `listings` | The rows of `ls -l` (a permission string, then a name that is a directory, a link, an executable or a plain file) and of `tree` (trunks, a connector, a name). See [File listings](#file-listings). |
| Network | `network` | HTTP status lines (`HTTP/1.1 404 Not Found`), request lines (`GET /index.html HTTP/1.1`), the status in an access log (`"GET / HTTP/1.1" 200 1234`), ping statistics (`rtt min/avg/max = 12.1/12.4/12.8 ms`, `0% packet loss`), and connection states in a table (`ESTAB`, `TIME-WAIT`, `LISTEN`). See [HTTP and network output](#http-and-network-output). |
| Version control | `vcs` | Changed-file labels (`modified:   path`, `new file:`, `both modified:`), short status codes (` M path`, `?? path`, `UU path`), push and fetch results (`! [rejected]`, `[new branch]`), commit ranges (`1a2b3c4..5d6e7f8`), and diffstat bars and summaries. See [Version control](#version-control). |
| Data | `data` | Quoted keys (`"name": "widget"`), the literals `true`, `false` and `null` as values, and `key = value` pairs. See [Data formats](#data-formats). |
| Results | `results` | Counts beside a result word (`5 passed`, `1 failed`, `2 warnings`, `0 Error(s)`), test progress runs (`..F.s..x`), counted labels (`Failures: 1`, `errors=2`), and how a test or package ended (`... ok`, `ok 3 - adds`, `not ok`, `--- PASS:`, `test result: ok.`). See [Test and build results](#test-and-build-results). |
| Progress | `progress` | Progress bars (`[=====>    ] 45%`, `45%|████▌     |`, `████░░░░ 60%`, `[----->    ]`), spinner glyphs (`⠋`, `◐`), and the row shapes around them. See [Progress and status](#progress-and-status). |
| Interactive prompts | `prompts` | Confirmation groups (`[Y/n]`, `[y/d/N]`, `[y,n,q,/,?]`, `(yes/no/[fingerprint])`), requests (`Enter a value (default: 8080):`, `Select an option [1-4]:`), key presses (`Press any key to continue`), confirmation questions (`Do you want to continue?`), `? question (hint)` lines, checkbox and radio markers, and highlighted menu entries. See [Interactive prompts](#interactive-prompts). |
| Line shapes | `lines` | Rule lines, unified diffs, diagnostic locators/gutters/carets, list markers, heading markers (`#`, `==>`, `=== x ===`, `[section]`), `Label: value` facts, leading status verb, log lines (timestamp + level). |
| Block context | `output_structure` | A trailing-colon row followed by deeper indentation is a heading and its plain tokens are items; an underlined title is a heading; three or more consecutive rows of one shape share a leading action word. |

Every layer is bounded: 32 KiB per row, 192 words, 64 fields per row, 1024 rows
per pass. Scratch buffers are reused across frames, so a steady-state pass
allocates nothing.

## Roles and their look

Roles are semantic; `StructureInk` (terminal crate) maps them to the active
`UiTheme`, contrast-guarded against the terminal background (`4.55:1`, quiet
roles `3.6:1`). The `[presentation.structure]` switches group roles:

| Group | Roles | Bold with `emphasis` |
|---|---|---|
| `headings` | heading, label, item, marker, phase, subject, detail, prompt, muted, credential, identity | heading, phase, prompt, credential |
| `values` | version, counter, number, zero (`dim-zero`), size, duration, percent, timestamp, path, url, network, identifier, quoted, flag | none |
| `status` | success, warning, error, info, debug | success, warning, error |
| `diffs` | added, removed, hunk | none |

Only default-style cells are recolored; ANSI colors, dim, inverse, hidden,
hyperlinks, selection and search matches all take precedence.

## Credential prompts

A program that needs a secret prints a label (`[sudo] password for alice:`) and
waits. The rule recognizes the *label*, never the command: a credential word
(`password`, `passphrase`, `PIN`, `token`, `secret`, `API key`, a verification,
authentication or MFA code, `username`, `login`) in a short phrase that is worded
as a request, or a capitalized `Password:`. It refuses phrases that report
rather than ask (`password changed:`, `password policy:`, `using password:`,
`passwd: password updated`, `Tokens: 512`, `--password <PASSWORD>`).

What is styled: the credential word (`Credential`, or `Identity` for an account
name, bold), the program's own `[sudo]` tag (muted), and the account or path the
prompt is for (`alice`, a quoted path or URL, through the ordinary token rules).

**Typed secrets are never touched.** The label ends at the first colon after the
program's own tag, and the engine reports no field that reaches past it. A
program that hides the answer prints nothing there; one that echoes it prints the
answer after the label, and whatever it looks like (a number, a URL, a path) it
stays plain text. The engine keeps no text, logs none and returns only byte
ranges of the label, so the answer is not an input to anything it does. This is
property-tested for every label shape against arbitrary answers.

The recognizer works on what is printed, so it behaves the same through `ssh`,
containers, WSL and ConPTY, where the local terminal cannot see whether the
remote side turned echo off.

**Icon.** A prompt that is waiting (nothing after the label) or plainly worded as
a request also gets one icon: a lock for a secret, a shield for a code, a person
for a username. It is drawn in the frame the renderer paints, in an empty cell
three columns after the last printed character, with the label's ink. It is never
written to the terminal grid, so copy, search and scrollback are unchanged. It is
skipped when the cell is not empty (a program painted there, or the row is too
narrow) and when `[presentation.structure] icons = false` or `headings = false`.
A printed fact such as `Password: hunter2` is styled on its label only and gets no
icon.

## Interactive prompts

Prompts that are not credentials are recognized by the same rule: wording and
shape, never a command. A row is claimed only when it is a request, so a
sentence that merely contains the words stays plain.

| Shape | Rule | Styled |
|---|---|---|
| Confirmation group | A bracketed list of short answers that offers a yes and a no, in the last two words: `[Y/n]`, `(y/N)`, `[y/d/N]`, `[yes/no/all]`, `[y,n,q,a,d,j,J,g,/,e,?]`, `(yes/no/[fingerprint])` | question `phase`, group `prompt` |
| Request | Capitalized `Enter`, `Select`, `Choose`, `Type`, `Input`, `Provide`, `Specify`, `Pick`, `Paste`, `Confirm`, `Answer` (optionally after `Please`) opening a row of at most 18 words that ends in `:` or `?` with no other colon outside brackets | verb `phase`; `[1-4]` and choice groups `prompt`; `(default: 8080)`, `(empty for current)` `muted`; a quoted answer after `Type`/`Enter`/`Answer` (`'yes'`) `prompt` |
| Key press | `Press` or `Hit`, then a named key, then `to` (`any key`, `Enter`, `<Enter>`, `Ctrl-C`, `^C`, `q`), optionally repeated after `or` | `Press` `phase`, each key `prompt` |
| Confirmation question | A row ending in `?` that asks whether to go on: `Do you want/wish/accept…`, `Would you like…`, `Are you sure…`, `Should I…`, `Is this ok…`, `OK to…`, or a question opening with an action word (`Continue anyway?`, `Overwrite file?`) | whole question `phase` |
| Question list entry | `?` then a question that ends in `?` or `:` | `?` `prompt`, question `phase`, a trailing `(hint)` `muted`; an answer already given is left plain |
| Checkbox, radio | `[x]`, `[X]`, `[*]`, `(*)`, `◉`, `☑` ticked; `[ ]`, `( )`, `◯`, `☐` not, alone or after a bullet, with a label | ticked `success`, not ticked `muted` |
| Highlighted menu entry | `❯ ▸ ▶ ➜ ➤ »` (or `>`, `›` with two options) starting a row whose neighbours are other options one marker further in | marker and entry `prompt`, the options `item` |

Rows are left plain on purpose when the evidence is thin: `Press ENTER or type
command to continue` (a pager's hit-enter text), `Enter the matrix.`, `Type
checking passed.`, `Type mismatch: expected int` (a fact, so a label), `Why does
this happen?`, a quoted reply line (`> text`) with one indented continuation, and
`❯ cargo build` alone. A missed prompt costs a little color; a wrong one would
mislead.

The rules read only the wording a program printed. An answer typed after the
colon of a request is not part of it: once a request has an answer on its row it
reads as a `Label: value` fact, which keeps the label colored and the answer
plain.

## Progress and status

Long-running programs print the same few shapes, and none of them is tied to a
tool.

| Shape | Rule | Styled |
|---|---|---|
| Progress bar | A filled run of `=`, `#` or block glyphs, optionally ending in `>` (or dashes ending in `>`), then an empty run, inside `[ ]` or `\| \|`, optionally after a percent (`45%\|████▌`, `45%[===>`); block glyphs alone also count | fill `percent` (so it reads with the `45%` beside it), brackets and empty part `muted` |
| Spinner | A braille, quarter-circle or star glyph on its own at the start of a row | glyph `info`; the `-ing` word after it is the `phase` |
| Step prefix | A bracketed counter or percent at the start of a row (`[1/4]`, `(2/3)`, `[ 45%]`) or a `#5` step number | the capitalised `-ing`/`-ed` word, or the ALL-CAPS word (`RUN`, `CACHED`), after it is the `phase` without needing a value beside it |
| Step word | `Step`, `Stage`, `Phase`, `Task`, `Attempt`, `Pass`, `Round`, `Layer` or `Retry` before a counter (`Step 3/9`) | `phase` |
| Legacy builder arrow | `--->` | `marker` |
| Rate | A number and a unit per period: `3.2MB/s`, `38.2it/s`, `2000 req/s` | `size` for data units, otherwise `number` |
| Size ratio | One size over another: `12.3MB/45.6MB` | `size` |
| Elapsed and remaining | `00:12<00:14` (progress meters) | `duration` |
| Completion word | `Done` opening a row (`Done in 3.4s.`), `All done!`, `Pull complete`, `Installation complete`, `transferring context: 2B done` | `success` |

Rates and ratios are checked before paths, because `3.2MB/s` is otherwise
shaped like `a/b`. A bar needs at least three filled characters (or two in a long
body), so `[x]`, `[ ]`, `[INFO]`, `[***]`, table rules such as `|------|------|`
and an unclosed `[=====>` stay plain. `Complete the following steps:` and `Please
complete the form` are not completion words: `complete` only counts as the last
word of a short, capitalised phrase.

## Stack traces and exit states

A trace reads as a column of function names and places when each frame keeps its
marker quiet and names its parts. Frames are recognised by shape, not language.

| Shape | Rule | Styled |
|---|---|---|
| Python frame | `File "path", line N` with an optional `, in name` | `File`, `line`, `in` `muted`; path `path`; N `number`; name `subject` |
| `at` frame | `at` then a callee and a place: `callee (path:line:col)`, `pkg.Class.method(File.java:42)`, `callee (<anonymous>)`, `callee(Native Method)`, `callee in path:line N`, or a bare `path:line:col` | `at` `muted`; callee `subject`; path `path`; line and column `number` |
| Backtrace index | `N: sym::bol` | `N:` `muted`, symbol `subject` |
| Goroutine header | `goroutine N [state]:` | `heading` |
| Error type | A capitalised, dotted or camel-case name ending in `Error`, `Exception`, `Failure` or `Fault` before a colon in the first few words (`ValueError:`, `Caused by: java.io.IOException:`, `FAILED … - AssertionError:`) | `error`; `Warning` endings (`DeprecationWarning:`) `warning` |
| Exit code | An integer after `exit status`, `exit code` or `exited with code` | `0` `success`, any other `error` |
| Make failure | `*** … Error N` | stars and `Error N` `error` |
| Panic | `panicked` before `at` | `error` |
| Signal death | The whole row is `Killed`, `Terminated`, `Aborted`, `Hangup`, `Segmentation fault`, `Bus error`, `Illegal instruction` or `Broken pipe` (`error`), or `Cancelled`, `Canceled`, `Interrupted` (`warning`), optionally with a `(note)` or `by <who>` | phrase as listed; `(core dumped)` `muted` |

These are checked before the generic `Label: value` rule, so `ValueError:` is no
longer a muted label. Rows the severity classifier already owns (for example
lines containing `Traceback (most recent call last)`, `fatal:` or `panic:`) keep
that treatment. Ordinary text stays plain: `at the end of the day`, `at least 3
files`, `File "notes" is missing`, `Killed the process after 5s`, `Aborted merge`,
`[***]`, `Error 2 occurred`, and `The exit status is documented`.

## Test and build results

A test run reads at a glance when each count carries the color of what it counts.
Everything goes by the shape of the words, never by the runner that printed them.

| Shape | Rule | Styled |
|---|---|---|
| Counted result | A whole number, then `passed`, `passing` or `succeeded`; `failed`, `failing`, `failure(s)` or `error(s)`; `warning(s)`, `skipped`, `ignored`, `pending`, `deselected`, `xfailed`, `xpassed` or `flaky`, in any case, with an optional `(s)`. No comma or colon may sit between the two words. | The pair is one field: `success`, `error` or `warning`; a zero count is `zero` |
| Counted label | A label such as `Failures:`, `Errors:`, `Skipped:`, `failures=` or `errors=` directly before a number | The number takes the outcome's role; zero stays `zero` |
| Summary banner | `=== 1 failed, 10 passed in 0.5s ===` | Each count in its own role, durations as durations, the rest `heading` |
| Progress run | One word of at least three characters made of `.`, `F`, `E`, `s`, `S`, `x`, `X` and `*`, with a run of two dots or a failure in it (`..F.s...x..`) | `.` `success`; `F`, `E` `error`; the others `warning`. At most 48 runs per word |
| Test row | `... ok` or `... ignored` ending a row; `ok N` or `not ok N` (optionally followed by `-` or `#`); `ok` followed by a duration or `(cached)`; `test result: ok.` | `ok` `success`; `not ok` `error`; `ignored`, `skipped` `warning` |
| Package row | `?`, a name and `[no test files]` | `muted` |
| Test marker | `=== RUN`, `=== PAUSE`, `=== CONT`, `=== NAME`; `--- PASS:`, `--- FAIL:`, `--- SKIP:` | marker `muted`, `RUN` and the like `phase` |
| Capital level words | `SKIP`, `SKIPPED`, `XFAIL`, `XPASS` (`warning`); `SUCCESSFUL`, `SUCCEEDED` (`success`); `FAILURE` (`error`), joining `FAILED`, `PASSED` and `OK` | as listed |

The progress characters need a run of dots, or a failure among them, so `x.x.x`,
`S.S.`, `s.s.s.s`, `Wait...` and `E.g.` stay plain. `ok then`, `ok 1 second later`,
`not ok at all` and `test result is fine` are not results. A decimal, a comma or a
colon between the count and the word (`1.5 failed`, `5, Failures: 1`,
`3 failed: see the log`) keeps the words as they were. A sentence that happens to
read as a count, such as `3 passed through the gate`, is colored like one;
colors never change the text.

## Data formats

JSON, YAML, TOML and INI read better when the keys and the values look different.
The rules go by the shape of the words, not by the file type.

| Shape | Rule | Styled |
|---|---|---|
| Quoted key | A quoted word (`"` or `'`) of at most 64 bytes, at the start of the row or right after `{`, `[` or a comma, with a colon directly behind it and a value after that | `label` (the value keeps its own role: `quoted`, `number`, …) |
| Literal | `true` or `false` after a key (`enabled: true`, `"ok": true`, `flag = false`), after `[` or `{`, before `]` or `}`, or continuing a list of literals; `null` in the same places | `true` and `false` `info`; `null` `muted` |
| Pair | A key (letters, digits, `_`, `.`, `-`, at most 40 bytes, starting with a letter or `_`), a lone `=`, then a value, at the start of the row | key `label`, `=` `muted`; the row is a `KeyValue` |

`Label: value` rows, YAML lists (`- name: PORT`) and `[section]` headings are
unchanged. Sentences keep their quoted words: `cat: '/etc/x': Permission denied`,
`Username for 'host':` and `error: "name": is not allowed here` have no label.
`it is true that nothing is null`, `Set the flag to true, then retry` and the
Python spellings `True` and `None` are plain.

## Version control

Status, push and diff summaries read at a glance when each change carries the color
of what happened. The rules read the words, so any tool that prints these shapes
benefits.

| Shape | Rule | Styled |
|---|---|---|
| Changed file | An indented, lower-case label of one to three words and a colon (`new file:`, `modified:`, `deleted:`, `renamed:`, `copied:`, `typechange:`, `both modified:`, `both added:`, `both deleted:`, `added by us:`, `added by them:`, `deleted by us:`, `deleted by them:`), then one file or `old -> new` | `new file` `success`; `modified`, `typechange` `warning`; `renamed`, `copied` `info`; the deleted and both-sides labels `error`; files `path` |
| Short status | One or two of `M A D R C U T ? !`, then a file, in at most four words. One letter needs a leading space or two spaces after it, and a file with a directory or an extension; `?` and `!` come as `??` and `!!` | `M`, `T` `warning`; `A` `success`; `D`, `U` `error`; `R`, `C` `info`; `?`, `!` `muted`; each letter on its own; the file `path` |
| Ref result | A bracketed result opening the row or following `!`, `*`, `+`, `-`, `=` or a commit range: `[rejected]`, `[remote rejected]`, `[deleted]` (`error`), `[new branch]`, `[new tag]`, `[new ref]` (`success`), `[forced update]` (`warning`), `[tag update]` (`info`), `[up to date]` (`muted`). A `!` before it is `error` | as listed |
| Commit range | Two hex hashes of 7 to 40 digits joined by `..` or `...` | `identifier` |
| Diffstat bar | A run of `+` and `-` right after a count that follows a `|` | `+` `added`, `-` `removed` |
| Diffstat summary | A count then `insertion(+)`, `insertions(+)` (`added`) or `deletion(-)`, `deletions(-)` (`removed`) | the pair as one field |
| Conflict | `CONFLICT` in capitals among the first words | `error` |

A label without an indent (`Modified: yesterday`), more than one file after the
label (`modified: nothing at all here`), a bracketed word that is not in the list
(`[shrugged]`), `A README.md` and `M and N are letters` are left as they were.
A sentence such as `the 12 insertions(+) were a typo` is colored like a summary;
colors never change the text.

## Tables

Aligned-column output (`kubectl get`, `docker ps`, `helm list`, `systemctl list-units`,
event listings) reads better when the column titles stand apart and the state
cells carry their color. A table is found from the rows alone: per-row analysis
records where each cell starts, and `Analyzer::finish` accepts a table only when
rows line up under a header.

| Shape | Rule | Styled |
|---|---|---|
| Cell | A run of words separated from the next by two or more spaces or a tab. A row has at most 32 cells | |
| Column titles | At least three cells; every word capitalised (`NAME`, `Reason`, `%CPU`, `MAJ:MIN`), at most three words per cell, and no other styling in the row | each cell `heading` |
| Underline | Every word is a run of two or more `-` or `=`, with a gap of two spaces somewhere | each run `muted` |
| Table | A titles row, an optional underline, then one or more rows that have at least two cells and share at least two cell-start columns with the titles. The first row that does not ends it | titles and state words as listed |
| State word | The first word of a cell, in any case: `Running`, `Ready`, `Healthy`, `Active`, `Up`, `Completed`, `Succeeded`, `Bound`, `Available`, `Online`, `Enabled`, `Synced`, `Connected`, `Valid`, `Deployed` (`success`); `Pending`, `Creating`, `Terminating`, `Starting`, `Waiting`, `Unknown`, `Degraded`, `Progressing`, `ContainerCreating`, `PodInitializing`, `Warning`, `Suspended`, `Paused`, `Stopping`, `Restarting`, `Updating`, `Scaling`, `Draining`, `Deploying`, `Initializing`, `<pending>` (`warning`); `Failed`, `Error`, `CrashLoopBackOff`, `ErrImagePull`, `ImagePullBackOff`, `Evicted`, `OOMKilled`, `Unhealthy`, `Exited`, `Dead`, `Down`, `Offline`, `NotReady`, `Unavailable`, `Lost`, `Unschedulable`, `Invalid`, `Failure`, `BackOff`, and any capitalised word ending in `Error` or `BackOff` (`error`); `<none>`, `<unknown>`, `inactive`, `disabled`, `stopped` (`muted`). An `Init:` prefix and a comma list (`Ready,SchedulingDisabled`) are read by their first state | as listed |

Tools that right-align their numbers (`df`, `lsblk`, `netstat`) put titles and
cells in different start columns but the same end columns (`Size`, `Used`,
`Avail` and `Use%` over `50G`, `30G`, `18G` and `63%`). Those tables are found by
their ends:

| Shape | Rule | Styled |
|---|---|---|
| Dense titles | Four to sixteen words, at least three of them capitalised and at least half, lowercase words only when they join titles (`Mounted on`, `PID/Program name`), and no other styling in the row. A run of words with no two-space gap is one title | each run `heading` |
| Dense table | Dense titles, then one or more rows that share at least three word-start or word-end columns with them. The first row that does not ends it | titles and cells as listed |
| Usage percentage | A percentage under a title named `Use%`, `Capacity`, `Usage`, `Used%`, `%Used` or `%Use`: 75% and over `warning`, 90% and over `error` | the percentage |
| State word | As in the table above, for the first word of each cell | as listed |

A percentage in any other column, or in a row that does not line up under the
titles, keeps its own color (`Coverage 95% 80%` stays plain). Rows of
capitalised words that do not line up under each other (title-case prose) are
left as they were.

A row another recognizer owns (the terminal's severity classifier, for example)
is recorded with `Analyzer::push_skipped`: it is never styled, and a table
continues across it, while a blank row or a prompt boundary ends the table.

State words are colored only inside a table and only when the word has no other
styling, so `The pod is Running` stays plain and a verb-led row keeps its phase. A
titles row with no rows under it, two-cell listings (`Name  Value`), rows that do
not line up, and prose with double spaces are left as they were.

## Compiler and linter messages

Build output is mostly locations, severities and codes. The rules read those
shapes, so any compiler, type checker or linter that prints them benefits.

| Shape | Rule | Styled |
|---|---|---|
| Bare source file | A file name with one of the common source or configuration extensions (`c`, `h`, `cpp`, `rs`, `go`, `py`, `js`, `ts`, `java`, `cs`, `rb`, `php`, `sh`, `tf`, `json`, `toml`, …), followed by `:line` or `:line:col`. Without the suffix it is not a location | `path`, the numbers `number` |
| Parenthesised location | A file name (any path, or a bare source file) followed by `(line)` or `(line,col)`, as in `src/app.ts(12,5):` | `path`, the numbers `number` |
| Severity and code | After a location ending in a colon: `error`, `warning`, `note` or `info` in lower case, followed by a code of one to four capitals and two to five digits (`error TS2322:`) | severity by level, the code `identifier` |
| Bare code | A code of that shape right after a location (`C0114:`, `F401`) | `identifier` |
| Stylish row | An indented row whose first word is `line:col`, then a severity word, with two or more spaces between the cells: `  12:5  error  'x' is not defined  no-undef` | position and trailing lower-case rule `muted`, severity by level |
| Underline row | After a numbered or bare gutter bar, a run of `^` or `~` (the problem) and a run of two or more `-` (related code). Reading stops at the first other word | `^` run in the severity of the message above, `-` run `info` |

The severity of the message above reaches the underline row, so a warning's carets
are amber and an error's are red. A severity that is not followed by a code
(`src/app.ts(1,1): error something`), a location without an extension that is
known to be source (`notes.xyz:12:`), a host and port (`example.com:443`), prose that
names a file, and a stylish row with one space between cells are left as they were.

## Infrastructure plans

Tools that show a plan before changing anything (Terraform, OpenTofu, Pulumi and
others) print what will happen to each resource, then apply it. The rules read
those shapes, so any tool that prints them benefits.

| Shape | Rule | Styled |
|---|---|---|
| Outcome comment | A row that starts with `#`, an address, and ends with `will be created` (`success`), `will be destroyed`, `must be replaced`, `will be replaced`, `has been deleted` (`error`), `will be updated in-place`, `has changed` (`warning`) or `will be read during apply` (`info`) | the phrase by its meaning, the address `heading` |
| Hidden attributes | `# (3 unchanged attributes hidden)` | `muted` |
| Plan symbol | `+` (`added`), `-` (`removed`), `~` (`warning`), `-/+` and `+/-` (`error`) and `<=` (`info`) at the start of a row, only inside a plan: after a row that opens a resource (`+ resource "t" "n" {`, until its closing brace), or under a row that ends in `symbols:` or reads `Changes to Outputs:` | the symbol |
| Counted outcome | A count and `to add`, `to change`, `to destroy` (also `to create`, `to update`, `to delete`, `to replace`, `to import`, `to remove`, `to forget`), or `added`, `changed`, `destroyed` (also `created`, `updated`, `deleted`, `replaced`, `imported`, `removed`, `modified`, `unchanged`), twice or more in a row, or once after a symbol (`+ 3 created`), or `5 unchanged` alone. A zero count is `zero` | the pair by what happened |
| Placeholder | `(known after apply)`, `(sensitive value)`, `(sensitive)` | `muted`, with the parentheses |
| Progress | After a label, a capitalised gerund with an ellipsis (`Creating...`) or `Still creating...`; and a capitalised word, `complete`, `after` (`Creation complete after 12s`) | `phase` and `success` |

A bullet that merely starts with `+` or `-`, a symbol after the closing brace of
a resource, a single count in a sentence (`3 added to the list`) and an
outcome phrase that does not end the comment are left as they were. Colors never
change the text.

## HTTP and network output

Tools that talk over a network print the same few shapes: an HTTP exchange
(`curl -v`, `http`, `wget -S`), an access log, `ping`, and a socket listing
(`ss`, `netstat`). The rules read those shapes, so any tool that prints them
benefits.

| Shape | Rule | Styled |
|---|---|---|
| Protocol version | `HTTP/1.0`, `HTTP/1.1`, `HTTP/2`, `HTTP/2.0`, `HTTP/3` as a word | `version` (it is not a path) |
| Status line | The version, then a three-digit code, then the reason phrase: `HTTP/1.1 404 Not Found` | the code and its reason by class: `info` for 1xx and 3xx, `success` for 2xx, `warning` for 4xx, `error` for 5xx. A reason that is already a level word (`OK`) keeps its own color |
| Request line | An upper-case method, a target and a protocol version and nothing else: `GET /index.html HTTP/1.1` | the method `phase` |
| Access log | A status code right after a quoted request (`"GET / HTTP/1.1" 200 1234`) | the code by class |
| Ping statistics | `rtt min/avg/max/mdev = 12.1/12.4/12.8/0.3 ms` (also `round-trip`) | the names `muted`, the values and unit `duration` |
| Packet loss | `N% packet loss` | `success` at 0%, `warning` below 100%, `error` at 100% |
| Connection state | `ESTAB` (`success`), `TIME-WAIT`, `CLOSE-WAIT`, `FIN-WAIT-1`, `FIN-WAIT-2`, `SYN-SENT`, `SYN-RECV`, `LAST-ACK`, `CLOSING` (`warning`), `LISTEN`, `UNCONN` (`muted`), only as a cell under a column title (see [Tables](#tables)) | the state |

A three-digit number in a sentence (`Status 404 means not found`), a method word
without a version, a status that does not follow a protocol version or a quoted
request, and a state word outside a table are left as they were. Colors never
change the text.

## Separated tables

Database clients and Markdown draw tables with separators instead of aligned
columns. A header row, a border and data rows that use the same number of
separators make a table. The rules read those shapes, so any tool that prints
them benefits.

| Shape | Rule | Styled |
|---|---|---|
| Separator | A word that is exactly `\|`, `│`, `┃` or `║`. A pipe inside a word (`a\|\|b`, `x\|y`) or inside quotes never splits a cell | `muted` |
| Border | A row of only dashes, `+`, `\|`, `:` and box-drawing characters, with at least two line characters and one junction: `----+----`, `+----+----+`, `\|:---\|---:\|`, `├────┼────┤` | `muted` |
| Titles | The row above a border (`psql`, Markdown) or between two borders (MySQL, box drawing), when rows with as many separators follow | each cell `heading` |
| Empty value | A cell that is exactly `NULL`, `<null>`, `(null)`, `[NULL]` or `\N` | `muted` |
| Record | `-[ RECORD 1 ]---+---`, then `key \| value` rows until a blank row | `RECORD 1` `heading`, each key `label` |

A border between data rows (box drawing with row rules) continues the table; the
last border closes it. A numbered row inside a table (` 1 | alice`) is a data
row, not a code gutter. A pipe in a shell command (`cat a | grep b`), a pipe in
prose, a header with no border, a border with no rows, and a row with a
different number of separators are left as they were. Colors never change the
text.

## File listings

`ls -l` and `tree` print the same few shapes whatever the system, and they are
plain text on a remote shell, in a container, or with colors off. The rules read
those shapes, so any tool that prints them benefits.

| Shape | Rule | Styled |
|---|---|---|
| Long listing row | A permission string (a type, nine of `rwxsStT-`, optionally `.`, `+` or `@`) and later a date (the timestamp rule). A permission string without a date is a word in a sentence | the permissions `muted`, `info` for a directory, `identifier` for a link |
| Name | Everything after the date. A directory's is `heading`, an executable's (any `x` bit on a plain file) `success`, a link's `identifier`, a plain file's stays plain: a name is never a number or a version, whatever it looks like (`2024`, `v1.2.3.tar.gz`) | as listed |
| Link target | The words after `->` | `path`, the arrow `muted` |
| Total | `total 48`, `total 4.0K` alone in a row | `total` `muted` |
| Tree row | Zero or more trunks (`│`), a connector (`├──`, `└──`, `├─`, `└─`) and a name | the trunks and connector `muted` |
| ASCII tree row | The same with `\|--` and `` `-- ``, read only when the row above is a tree row or one word (the root), so `\|-- text` alone stays text | as above |
| Tree directory | A tree name whose next row has a deeper connector | `heading` |
| Tree link | `name -> target` | `identifier`, arrow `muted`, target `path` |

Colors never change the text, and a terminal that already colors `ls` output is
left alone (only text in the default color is recolored).

## Adding or changing a rule

1. Put a fictional, representative screen in
   `automexia-ui-model/tests/fixtures/output_structure/<name>.txt` (no real
   hosts, users or paths).
2. Change the rule in `shapes.rs` (a token) or `lines.rs` (a line shape).
3. Add an explicit assertion to `tests/output_structure_rules.rs` for the shape
   and, if prose could be mistaken for it, a negative in `prose.txt`.
4. Run `AUTOMEXIA_UPDATE_GOLDEN=1 cargo test -p automexia-ui-model --test
   output_structure_corpus` and review the `.golden` diff row by row.
5. Run the property tests and the `output_structure` benchmark group in
   `apps/automexia-terminal/benches/automexia_services.rs`.

Prefer a rule that is wrong *quietly* (leaves text plain) over one that is
wrong loudly: a missed color costs nothing, a wrong one erodes trust.

## Research that shaped the rules

Adopted from tools people already like:

* **Rich's `ReprHighlighter`** and **bat/delta**: ordered, token-shape
  recognizers mapped to semantic style names through a theme; word-level
  precision rather than whole-line paint.
* **lnav** and **hl**: level words by case and position, timestamps muted,
  `key=value` (logfmt) labels.
* **clig.dev**: color with intention, never alone (pair with weight or symbol),
  important information last, plain when not a terminal.
* **Cargo / Homebrew / pnpm / Terraform**: a status verb column, `==>` headings,
  status glyphs.
* **rustc / miette diagnostics**: `-->` locators, numbered gutters, caret runs,
  `error[E…]` and `help:`/`note:` labels.
* **Warp blocks, WezTerm and OSC 133 semantic zones**: prompt and output
  boundaries limit what a pass may read.
* **NO_COLOR and the monospace TUI color guidance**: semantic roles, contrast
  checks, graceful monochrome.

Rejected, with reasons:

* Per-command profiles (grc/rgrc): break on any tool not listed.
* Reformatting or pretty-printing (JSON reflow, histograms, timelines):
  would change the text users copy.
* Collapsible groups and folding (GitHub Actions `::group::`): needs grid
  folding and breaks copy fidelity.
* Inserting spacing rows: changes row mapping, scrollback and selection.
* User-defined regex rules: unbounded cost and a ReDoS surface; a possible
  bounded follow-up.

## Verification

* `automexia-ui-model/tests/output_structure_corpus.rs`: 31 reviewed corpora,
  prose negatives, padding invariance.
* `automexia-ui-model/tests/output_structure_rules.rs`: rule-level behavior and
  past regressions.
* `automexia-ui-model/tests/output_structure_properties.rs`: well-formedness,
  determinism, reuse, padding, control characters, budgets.
* `apps/automexia-terminal/src/grid_structure_tests.rs` and
  `renderer/output_snapshot_tests.rs`: soft-wrap projection at every width,
  ownership order, selection precedence, switches and damage, alternate screen.
* `prompts` corpus, and the choice-group, request, key-press, question, question
  list, checkbox and menu rules in `output_structure_rules.rs`, with properties
  for well-formed fields on every prompt opener and for menu markers that have no
  options.
* `listings` corpus, and the long listing, permission word, tree connector, tree directory and ASCII tree rules in `output_structure_rules.rs`.
* `system` corpus, and the dense title, usage severity, socket state, title-case prose and shared-pool table rules in `output_structure_rules.rs`.
* `environment` corpus, and the assignment and path list rules in `output_structure_rules.rs`.
* `sql` corpus, and the psql table, bordered table, Markdown and box-drawing table, expanded record, negative and code gutter rules in `output_structure_rules.rs`.
* `http` corpus, and the status line, request line, access log, ping statistics and connection state rules in `output_structure_rules.rs`.
* `plans` corpus, and the outcome comment, symbol, legend, counted outcome and apply progress rules in `output_structure_rules.rs`.
* `diagnostics` corpus, and the bare source file, parenthesised location, severity and code, caret row, underline row and stylish row rules in `output_structure_rules.rs`.
* `tables` corpus, and the column title, underline, state word and negative rules in `output_structure_rules.rs`.
* `vcs` corpus, and the changed-file, short status, ref result, commit range and diffstat rules in `output_structure_rules.rs`.
* `data` corpus, and the quoted key, literal and pair rules in `output_structure_rules.rs`.
* `results` corpus, and the counted result, counted label, banner, progress run, test row and marker rules in `output_structure_rules.rs`, with properties that include the result words and progress runs.
* `traces` corpus, and the frame, error type, exit code, signal death, make
  failure and goroutine rules in `output_structure_rules.rs`.
* `progress` corpus, and the bar, spinner, step prefix, rate and completion
  rules in `output_structure_rules.rs`.
* `credential_*` rules in `output_structure_rules.rs` and the answer-never-styled
  property in `output_structure_properties.rs`; `a_credential_*` and
  `an_echoed_answer_*` in `grid_structure_tests.rs`: icon placement, switches,
  soft wrap, occupied cells, and the snapshot owner's repaint behavior.
* `output_structure` group in `automexia_services.rs`: engine cost per screen.
* `preview` test in `grid_structure_tests.rs`: renders the corpus screens through
  the production classification, background, glyph and CPU raster paths with the
  engine off and on in the reference dark and light themes and both Catppuccin
  flavors, and asserts that no
  glyph moves; the only addition is a credential prompt's icon. Set
  `AUTOMEXIA_OUTPUT_PREVIEW_DIR` to an existing directory to
  write side-by-side before/after PNGs for review.
