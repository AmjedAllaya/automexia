# Platform support

Automexia is a cross-platform terminal with native source, release and CI
ownership for Windows, Linux, and macOS.
Portable Rust tests are necessary but not sufficient: an OS-specific adapter is
accepted on the native host that owns its window server, PTY, shell, graphics,
packaging, and accessibility APIs.

Build and run all three desktop platforms from the [same source workflow](INSTALLATION.md).

Public packages belong to **[Automexia Releases](https://github.com/AmjedAllaya/automexia/releases)**.
The newest release is the first entry on that page, and `0.0.1_alpha` remains immutable. The matrix below
specifies package targets and verification ownership; only assets actually
published on that page have completed release publication. The old separate
Linux binary repository is no longer a publication destination.

## Support matrix

| Surface | Windows | Linux | macOS |
|---|---|---|---|
| Native architecture | x86_64; ARM64 compile/package checks | x86_64 and ARM64 artifacts | Universal x86_64 + ARM64 app |
| Shells | PowerShell 5/7, CMD, WSL Bash/Zsh/Fish | Bash, Zsh, Fish; other shells without enhanced integration | Zsh, Bash, Fish; other shells without enhanced integration |
| PTY | ConPTY | Unix PTY | Unix PTY |
| Display/render | WGPU/DX path plus experimental CPU fallback | X11-only, Wayland-only, and combined builds | Metal/WGPU path plus experimental CPU fallback |
| Release packaging target (not proof of publication) | Signed MSI and ZIP | DEB, RPM, tar.gz | Signed/notarized universal app in DMG |
| Native deep evidence | ConPTY/resize/clone/image/AppVerifier/WPR controlled gates | controlled X11/Wayland GPU/PTY and package containers | controlled Metal/GPU/PTY, VoiceOver, Gatekeeper/notarization |

Multiline clipboard review uses the terminal input mode reported by the
receiving application. **Bash batch** prepares one line for a Bash prompt even
when its editor lacks bracketed paste. Windows WSL, Unix Bash execution, and
the native clipboard and window backends have separate verification paths.
[Paste verification](TESTING.md#windows-tabs-panes-and-input)

Ordinary pull requests run the locked all-feature Rust quality gate on the
GitHub-Free Ubuntu runner. Windows and macOS native, package, graphics, shell,
and accessibility evidence is collected by controlled release and assurance
jobs; it is never inferred from the Linux result. Workflow coverage is itself
mutation-tested, so removing a required runner, read-only permission, quality
command, package, or release job fails the policy gate.

## Windows and WSL

Windows owns PowerShell formatting, CMD integration, ConPTY, custom chrome,
window ownership, WSL distribution/user/directory cloning, Authenticode, and
MSI lifecycle. WSL is a Windows-launched Linux session, not a substitute for a
native Windows build. Keep Linux Cargo work under the WSL filesystem and MSVC
work on NTFS; see [Windows and WSL development](WSL-DEVELOPMENT.md).

## Linux

The declared Linux gate uses Ubuntu runners, separate X11/Wayland feature
builds, and DEB/RPM clean-container validation. Packages declare their runtime
libraries and desktop/AppStream/URL/terminfo metadata. This proves the supported
interfaces and package families; it does not claim manual certification of
every distribution, compositor, GPU, or driver combination.

The installed terminfo entries (`automexia` and `xterm-automexia`) extend
`xterm-256color` with synchronized updates and the 24-bit colour capabilities
`Tc`, `setrgbf` and `setrgbb`, so programs that read terminfo, such as tmux and
Neovim, detect truecolor even when `COLORTERM` was not passed down to them (for
example through `sudo`).

A pane advertises `xterm-automexia` only when the local system has that entry,
and `xterm-256color` otherwise. Inside a Flatpak sandbox, Automexia starts your
login shell on the host with `flatpak-spawn --host`, and the sandbox cannot see
the host's terminfo directories. It therefore asks the host once, with
`infocmp xterm-automexia`, and starts the shell with `xterm-automexia` only when
the host reports the entry. A host without the entry, without `infocmp`, or with
unexpected output gets `xterm-256color`. A `TERM` set through `env-vars` is used
as written.

## macOS

macOS owns native window behavior, Metal/WGPU integration, universal binary
assembly, Developer ID signing, notarization, Gatekeeper, and VoiceOver checks.
Cross-compiling an Apple target from another host is not accepted as native
evidence because the SDK, window server, GPU stack, and signing policy are
host-provided.

On macOS and other BSD-derived kernels the pseudo-terminal sizes its output
queue from the line speed, and a new pty reports a speed of zero. The Unix PTY
launcher therefore sets a nonzero speed on the child's terminal before the
shell starts so the queue is not left at its minimum size. A pty has no physical
line, so the value does not limit throughput; if the system refuses it, the
launch continues with a warning.

## BSD and other Unix systems

Unix PTY, shell, and X11 code paths may compile on BSD and documentation uses
Linux/BSD where the behavior is shared. BSD is currently best-effort: it has no
required CI runner or release artifact and is not included in the machine-declared
supported platform set. A future support claim requires a native job, package
ownership, shell tests, and release policy rather than an inferred Linux pass.

## Platform-conditional dependencies

Linux alone cannot see a dependency scoped to another platform, so such a
dependency can pass there and still break that platform. Declare a crate in the
plain `[dependencies]` table whenever any code that every platform compiles uses
it. Use `[target.'cfg(...)'.dependencies]` only for crates whose every use sits
behind the same `cfg`. `getrandom` was once declared for Unix while a shared
command called it, which built on Linux and macOS and failed on Windows with an
unresolved crate. Every pull request now runs a native Windows and a native
macOS compile check (`cargo check --workspace --all-targets --locked`) that
catch this class of error on both platforms. The macOS check compiles for
arm64; the Intel architecture is compiled in the release-candidate gates and the
manually started native workflows.

## Evidence levels

- **PR:** deterministic GitHub-Free Ubuntu checks, plus a native Windows and a
  native macOS compile check.
- **Nightly:** longer fuzz, sanitizer, benchmark, and unsigned package work.
- **Controlled:** real display/hardware, elevated instrumentation, credentials,
  or manual assistive-technology evidence.
- **External:** explicitly required evidence that the current environment did
  not observe. External never means passed.

The exact jobs and outstanding controlled evidence are maintained in
[Testing and verification](TESTING.md#pty-and-process-lifecycle) and the
[feature assurance ledger](../tests/assurance/feature-matrix.json).
