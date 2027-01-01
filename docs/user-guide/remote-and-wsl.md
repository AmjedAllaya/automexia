# Remote tools and WSL

## Remote tools

Run remote clients in your shell. They manage command parsing, credentials,
configuration, authentication, and networking. Automexia manages the local
terminal, navigation, session exit, and cleanup.

### Copy from a remote program

tmux, Neovim and other programs on a remote host can put text on your clipboard
after you turn on Settings > Terminal & Output > Let programs copy to the
clipboard. It is off by default, and they can never read the clipboard. See
[Terminal output permissions](../CONFIGURATION.md#terminal-output-permissions).

## WSL

Windows Subsystem for Linux (WSL) runs Linux environments on Windows.

Use each WSL distribution's package manager, shell configuration, OpenSSH, and
development tools. Automexia does not silently rewrite profiles or share
terminal state between sessions.

Session-local integration may provide bounded prompt metadata. If it is missing
or disabled, the WSL shell continues normally.

With Automexia's Bash or Zsh hooks active, command names, flags, arguments and
shell syntax use distinct theme colors in the prompt and the submitted command
transcript. A pasted block can use these colors on each line of the same prompt.
Program prompts and shell-provided ANSI styles keep their own appearance.

Use the Windows Automexia application to open `wsl.exe`. The distro chooses its
Linux shell and tools. A distro's WSL version (1 or 2) is separate from the
installed WSL application's version. Check each distro with `wsl --list --verbose`.

Automexia keeps a WSL distro running in the background from when it opens,
also after you close it, and the installed version also from when you sign in
to Windows, so `wsl` launches skip the distro's boot, the first one included. Set `keep-warm = false` under
[`[wsl]`](../CONFIGURATION.md#wsl) to let WSL stop it when idle. If `wsl`
still takes a long time to open, see
[Troubleshooting](../TROUBLESHOOTING.md#wsl-takes-a-long-time-to-open). Typing
exactly `wsl --shutdown` at an integrated PowerShell prompt first ends
Automexia's own hold on WSL, and nothing warms WSL again until you next use it
in Automexia; the stop takes longer while a distro runs, which the same page
explains.

A distro that is not running has to boot before its shell can print anything.
When a WSL session has printed nothing for a second and a half, its pane shows
`Starting WSL` and the seconds waited in the bottom right corner, and after eight
seconds it adds that a stopped distro takes a while to boot. The note goes away at
the first character the session prints, and stops counting after two minutes.
It appears for WSL profiles and for `wsl` entered at an integrated Windows
PowerShell or CMD prompt.

If the distro cannot start, for example because the drive that holds it is not
connected, the pane stays open with WSL's own error message. See
[when a program fails to start](workspace.md#when-a-program-fails-to-start).

Enter `wsl` or `wsl.exe` at an integrated Windows PowerShell or CMD prompt to
check the prerequisites of the distro it opens. With one registered distro,
that is the distro. With several, such as when Docker Desktop adds its own
distros, it is the one `wsl --list --verbose` marks with `*`. The warning
appears inside Automexia when the shell hook or `eza` is missing. To check a
particular distro, select its WSL profile in **Settings → Profiles** and choose
**Check WSL setup**.

When the Bash hook is missing, choose **Install Bash integration**. This action
is available for the distro's default non-root user when their shell is Bash.
Automexia copies its bundled Bash files into that user's Linux configuration and
adds a managed block to `.bashrc`. When setup confirms the hook, open a new WSL
Bash session that reads `.bashrc` to load the prompt tags and command colors.

Choose **Install eza** separately on supported Ubuntu and Debian setups where
APT has an `eza` package to install. It opens APT in another tab, where APT can
request your Linux password and confirmation. A new distro's package lists are
empty until you run `sudo apt update`, and older releases never carried `eza`.
In either case setup explains this and offers no install, because APT could only
report that it cannot find the package. An `eza` you installed yourself counts
when it sits on the default `PATH` or in `~/.local/bin`, `~/.cargo/bin`,
`/snap/bin` or Homebrew's Linux folder. **Cancel** dismisses the setup popup and
keeps the WSL session open. From Windows, `automexia shell-integration doctor --wsl Ubuntu` prints
the prerequisite check. Add `--offer-install` for the command-line `eza` offer.
If `wsl` is slow to open, `automexia shell-integration doctor --wsl --startup`
times a launch and shows where the time goes; see
[Troubleshooting](../TROUBLESHOOTING.md#wsl-takes-a-long-time-to-open).

| Feature | Requirements |
| --- | --- |
| Terminal input, output, tabs and splits | A working WSL distro; no systemd requirement |
| OS, user, directory and shell information | Automexia integration for Bash, Zsh or Fish in that distro |
| Git branch | A Git repository and integrated shell in that distro |
| Icon-aware `ls` and `ll` | Bash or Zsh integration and `eza` inside the distro. `AUTOMEXIA_PLAIN_LS=1` disables enhanced listings. |
| Other tool information | Published shell selections or supported configuration readers; see the limitations below |
| Clone the current WSL shell | Complete shell metadata; recent `wsl.exe` supporting `--distribution`, `--user`, `--cd` and `--exec` |
| Linux GUI applications | Separate WSLg support on WSL 2; shell tests do not verify this |

For other supported shells, use `automexia shell-integration install` from
Windows, then open a new WSL shell. Shells without an Automexia adapter, such
as Ash, still work as terminals with their usual prompt.

When working from a source checkout in WSL, you can install the integration for
that distro by running `sh shell-integration/install-unix.sh` from the repository
root. This updates the managed shell startup blocks in that Linux user account.
Open a new WSL shell to see the prompt tags and command colors. File icons also
need the distro's `eza` package and an interactive listing.

Cloning checks that the distro is available without blocking the window. Wait
for that check before requesting another clone. Changing panes, shells or
directories during the check cancels it; retry from the intended session.

A shell reports its own path through terminal output, which any program can
print. The clone therefore starts that path only when your profile names it, or
when it is a known shell in a system folder, a Nix or Linuxbrew folder, or your
own `~/.local/bin`, `~/.cargo/bin` or `~/.nix-profile/bin` under `/home` or
`/root`. Otherwise it starts your profile's shell, or else the login shell of
the distro. To clone a shell installed elsewhere, name it in a
[profile](profiles.md).

Compatibility depends on the WSL release, distro and shell together. Tests for
one combination do not prove every distro or older WSL release. See the
[explicit WSL test matrix](../TESTING.md#wsl-version-distro-and-shell-matrix).

Kubernetes prompt badges read the WSL home configuration or shell-specific
KUBECONFIG through a bounded background helper. They show a larger Kubernetes
icon and a clean namespace label, with full context in the accessible description,
and do not use the Windows host's cluster as a fallback. See
[prompt context behavior and limitations](../PROMPT-CONTEXT-ASSURANCE.md).

Git branches work in Linux-native folders, linked worktrees and submodules
through the same bounded helper. A repository on a Windows drive, such as
`/mnt/c/work/app`, is read at its Windows path (`C:\work\app`) with the same link
and volume checks Automexia applies to native sessions, so it does not depend on
how the WSL file-sharing path presents the mounted drive. This relies on the
default `/mnt/<drive>` automount location; a different `automount.root` is read
through the WSL file-sharing path instead. Worktree and submodule pointers
written by Git for Windows (`gitdir: C:/...`) or by Git in WSL
(`gitdir: /mnt/c/...`) resolve to the same repository from either side.
The badge shows the branch name, or the first eight characters of the commit
when `HEAD` is detached. Inaccessible files, symbolic links and timed-out reads
omit the badge.

The Docker badge reads the Docker client configuration in the WSL home
(`~/.docker/config.json`) through the same helper, so it appears in WSL panes
without exporting anything. It shows `docker` for the default context or the name
of the selected `currentContext`. It never contacts the Docker daemon: it proves
a configured client, not a running engine. An exported `DOCKER_CONTEXT` or
`DOCKER_HOST` still takes precedence, as it does for the Docker command line.
A WSL distribution without `~/.docker`, or where it is a symbolic link, shows no
Docker badge, and a custom `DOCKER_CONFIG` directory is not read.

The cloud and Terraform badges use the same rules as native sessions, read from
the WSL home through the same helper:

| Badge | Read from the distribution | Explicit selectors that win |
|---|---|---|
| AWS | `~/.aws/config` (profile `default` and its region) | `AWS_PROFILE`, `AWS_DEFAULT_PROFILE`, `AWS_REGION`, `AWS_DEFAULT_REGION` |
| Azure | `~/.azure/azureProfile.json` and `~/.azure/config` (default subscription of the active cloud) | `AZURE_CLOUD_NAME` |
| GCP | `~/.config/gcloud` (active configuration, project and region) | `CLOUDSDK_ACTIVE_CONFIG_NAME`, `CLOUDSDK_CORE_PROJECT`, `CLOUDSDK_COMPUTE_REGION` |
| Terraform | `.terraform/environment` of the current directory | `TF_WORKSPACE` |

The AWS, Azure and GCP badges show the provider's logo, in WSL and native
sessions alike. A distribution without these tools shows no such badge. Custom locations
(`AWS_CONFIG_FILE`, `AZURE_CONFIG_DIR`, `CLOUDSDK_CONFIG`, `TF_DATA_DIR`) are not
read in a WSL session. Nothing contacts a provider, and no CLI is started.

## Safety and troubleshooting

Use authorized destinations and synthetic documentation examples. Paste never
adds Enter. Keep credentials and real host details out of screenshots and logs.

In Bash, `set -e` stays active for subsequent commands. An unhandled failure,
such as a missing tool, can end that Bash session. If you launched `wsl` from
PowerShell or Command Prompt, the Windows prompt then resumes in the same
pane. With `errexit` off in your interactive shell, put strict settings inside
a script or a subshell so a failed check returns to the WSL prompt.

For a multiline paste at an empty WSL Bash prompt, choose **Bash batch** in the
paste preview. Review the prepared text, choose **Paste**, then press Enter at
the shell. The prepared batch is one printable line, so Bash line editors
without bracketed paste can also wait for Enter. A child Bash runs the batch
with fail-fast behavior and reports its exit status in the pane. Directory,
shell option, and variable changes stay in the child.
Choose **Paste** directly when you intend changes to persist in the current shell.

```bash
(
  set -euo pipefail
  node --version
  npm --version
)
```

When a problem occurs, compare the same command in another terminal, identify
the exact Windows/WSL/shell versions, preserve the tool's diagnostic, and verify
that closing the pane removes the owned local process.

See [WSL development](../WSL-DEVELOPMENT.md) and
[Remote connections](../guide/remote-connections.md).
