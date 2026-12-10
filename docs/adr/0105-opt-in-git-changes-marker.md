# ADR 0105: Opt-in Git changes marker

Status: Implemented in source; native Windows, macOS and Linux evidence for the
process launch is reported with the pull request. The marker is off by default.

## Context

The Git branch tag shows the branch of the session's repository. Users who keep
a prompt open all day also want to know at a glance that the working tree has
uncommitted changes. That cannot be learned from the files Automexia reads today
(`.git/HEAD` and the pointers around it): it needs Git to compare the working
tree with the index, which means starting a process.

[ADR 0003](0003-extension-capability-and-threading.md) and
[ADR 0081](0081-kubernetes-status-capability-boundary.md) keep optional
discovery local-read-only and give extensions no process capability. Passive
discovery therefore cannot do this, and this ADR does not give it that ability.

## Decision

1. **Opt-in, off by default.** `[presentation.tags] git-changes` is `"off"`
   (default), `"tracked"` or `"all"`. The same choice is **Git tag marks
   changes** on the Information tags page. Nothing starts until the user picks
   `"tracked"` or `"all"`, and the settings row says that it runs `git status`.
2. **The application owns the process, not an extension.** The check is
   `automexia::git_changes` in the terminal application. It is not an extension
   capability, not a general Git runner, and it is not reachable from extension
   or terminal input. The extension API, the passive manifest admission and the
   passive discovery crate are unchanged and still reject process, network,
   session-launch and clipboard capabilities. This ADR does not supersede ADR
   0003 or ADR 0081.
3. **When it runs.** On the existing bounded discovery worker, inside the
   refresh that already found a repository, and only if all of these hold: the
   Git branch tag is enabled, the marker is not off, passive discovery found a
   branch, the session has a folder, the session is not a WSL guest, and the
   refresh has not been cancelled. Otherwise no process starts. Input, PTY,
   resize and rendering never wait for it.
4. **What it runs.** One typed program with exact arguments and no shell:

   ```text
   git -C <session folder> -c core.fsmonitor=false status --porcelain=v2
       --no-renames --ignore-submodules=dirty --untracked-files=<no|normal>
   ```

   `tracked` uses `--untracked-files=no`, which skips searching for new files
   and keeps the check quick in large repositories; `all` uses `normal`.
   Standard input is closed and standard error is discarded. The environment
   gets `GIT_OPTIONAL_LOCKS=0` (never write the index), `GIT_TERMINAL_PROMPT=0`
   (never wait for a password) and `LC_ALL=C`, and loses `GIT_DIR`,
   `GIT_WORK_TREE`, `GIT_INDEX_FILE`, `GIT_COMMON_DIR`, `GIT_PREFIX` and
   `GIT_NAMESPACE`, so the answer is about the session's folder and not a
   repository the launching environment names. On Windows no console window is
   created. Only whether the output is empty is used; at most 16 KiB is kept
   and the rest is drained so Git never blocks on a full pipe.
5. **Which program.** Git is the first `git` (`git.exe` on Windows) found in the
   absolute entries of `PATH`, which is at most 32 KiB and 256 entries.
   Relative and empty entries are skipped, so a `git` placed in a folder the
   user happens to open is never run, and the operating system's own search is
   not used. Git's own ownership check (`safe.directory`) stays in force and is
   never overridden: a repository Git refuses to read shows no marker.
6. **Bounded and cancellable.** A check is killed after 1.5 seconds, or at once
   when its refresh is cancelled or made obsolete by a settings change, a
   session change or a newer generation. A result for an obsolete refresh is
   discarded and not remembered. The decision whether Git is worth running again
   is made by a per-repository memory of at most 32 entries: a result is reused
   for one second, or for four times as long as the check took, up to 30
   seconds, so quick prompts in a row cost one check and a slow repository is
   checked less often. A failed or timed-out check is remembered the same way
   and is not retried on every prompt.
7. **Failure means unknown, never wrong.** A missing Git, a repository Git
   refuses, a timeout, a cancel, a non-zero exit or an unreadable answer all
   show the plain branch with no marker. When Git cannot be started at all it is
   not tried again for 60 seconds. The marker is shown only for a completed
   answer, so a tag never claims a clean tree it did not check.
8. **Presentation.** A dirty tree appends `*` to the branch label without
   shortening the branch below its usual bound. The accessible name always says
   what the state is: `Git branch main, uncommitted changes`, or
   `Git branch main, no uncommitted changes` once a check completed clean, so
   the tag never relies on a symbol alone. An unchecked tree keeps today's label
   and name.
9. **Lifecycle.** Changing the choice invalidates cached context and
   in-flight work, like the other discovery switches, so a snapshot made
   without the marker is never shown as checked. Turning the Git branch tag off
   stops the check too, and the choice is remembered for when it is turned back
   on. The preference is one optional key in the private preferences snapshot,
   written only when the user chose a value.

## Threat model

- **Hostile repository contents.** `git status` runs no hooks. The one
  repository-controlled program Git would start without being asked, the
  file-system monitor named by `core.fsmonitor`, is disabled for this process.
  A test creates a repository whose configuration names such a program and
  asserts that it never runs.
- **Residual risk.** Like every prompt that runs `git status` automatically,
  Git can run a `filter.<name>.clean` command that the repository's own
  `.git/config` names for a file that `.gitattributes` assigns to it. A
  repository's contents alone cannot define such a command; it needs a local
  `.git/config` that the user, or something with write access to the
  repository, set up. That is the reason for opt-in and for the ownership check
  above. A future trusted-folder rule could narrow it further.
- **Resource use.** One child at a time per refresh on the existing single
  worker, a hard deadline, bounded output and a bounded memory of results.
  Opening a very large repository costs at most one slow check, after which it
  is checked less often.
- **Privacy.** Nothing is logged, persisted or sent. The answer is one boolean
  per repository held in memory, and the repository path is never written to a
  log or an error.
- **Terminal output and extensions.** Neither can choose the program, the
  arguments, the folder or whether it runs. The folder comes from the session's
  own working directory after passive discovery has accepted it.
- **No new network or credential access.** `GIT_TERMINAL_PROMPT=0` stops
  Git from asking for credentials, and `status` does not contact a remote.

## Consequences

Users who enable the marker get a one-glance cue for uncommitted work. Users who
do not, and machines without Git, behave exactly as before and start no process.
A WSL guest's repository and any case Git cannot answer show the plain branch.
Older Automexia builds reject a preferences snapshot that carries the new key,
so downgrading after choosing a value needs the choice reset first (the
snapshot is not rewritten by a downgrade, and predecessor files are untouched).

## Alternatives rejected

- **Always on.** It would start a process for every user, including those who
  never asked, and would change the security posture of passive discovery.
- **An extension capability.** ADR 0003 requires a security review and a
  replacement ADR for a process capability; the need here is one fixed command
  owned by the application, and a general capability would let any extension
  start processes.
- **Reading the index and comparing files in Rust.** It would reimplement Git's
  racy-timestamp, ignore-rule and attribute logic, and would be wrong in exactly
  the cases users care about.
- **A shell prompt hook.** It would only work in integrated shells and would put
  the cost on every prompt of the shell.
- **Showing counts or file names.** A count needs unbounded output and parsing;
  the marker needs only whether the answer is empty.

## Follow-ups

Counts for staged, modified and new files, ahead/behind counts, WSL guest
repositories through the existing guest helper, and a trusted-folder rule.
Each needs its own bounds and, for a new process or remote access, its own
decision.
