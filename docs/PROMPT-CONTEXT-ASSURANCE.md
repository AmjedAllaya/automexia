# Kubernetes prompt context assurance

The DevOps prompt badge shows only the namespace and retains the complete
context and namespace in its accessible description. This is local configuration
information, not proof of connectivity, authentication or namespace existence.
The larger Kubernetes glyph uses the shared optical-sizing policy and stays
separate from its label. No context suffix or decorative separator is appended.

Discovery refreshes on the existing three-second background schedule. A normal
`kubectl config set-context --current --namespace=sandbox` change to the selected
configuration does not require changing directories or reopening the pane.
Each open session retains its prompt history across pane and tab focus changes,
including hidden tabs and tabs retained for undo. Discarding a retained tab or
closing a session removes its context state. Disabling context status clears that
state and skips route tracking. Terminal cells,
selection and command input are unchanged. In narrow panes accepted badge labels
wrap within the measured prompt width.

Nested local shells, including PowerShell/WSL transitions, can restart their
prompt counters. The existing pane-owned prompt identity mapper keeps those
generations distinct, while redraws retain their current identity. Completed
bars retain their captured context; only the live bar tracks discovery updates.
An uncaptured or evicted historical context stays absent rather than borrowing
the current shell's tags. This adds no discovery work or per-frame history scan.
Fragmented ready metadata cannot reactivate completed input: the live-anchor
search stops at executed input and completed results until new prompt rows
establish their own location, including the lambda/path fallback.

The distribution and validated shell username are projected immediately from
shell metadata without waiting for discovery. Window-title changes no longer
cancel valid discovery or discard its cache; directory, process, shell identity
and path-hint changes still do. During initial WSL discovery, the existing worker
publishes available local context before waiting for guest Git and Kubernetes
reads. Git for a WSL pane is never read on the discovery worker; the helper maps
a path below the default `/mnt/<drive>` mount to the matching Windows drive path
and reads it there with the native link and volume checks.
The existing 100 ms pending-context timer observes this intermediate state;
the completion wake publishes the final result. An ordinary background refresh
retains the previous namespace until it completes, avoiding a periodic blink.
No additional worker, persistent cache or faster idle polling is introduced.

On Windows, integrated WSL sessions use their distribution and shell identity to
locate the guest configuration. Bash, Zsh, Fish and PowerShell publish bounded
local HOME and exported KUBECONFIG hints, including changes without a directory
change. Native Windows PowerShell also publishes exported HOMEDRIVE, HOMEPATH
and USERPROFILE. Its Kubernetes lookup follows the first existing local
configuration in HOME, HOMEDRIVE+HOMEPATH, then USERPROFILE, instead of assuming
PowerShell's immutable home matches the Kubernetes client. Candidate inspection
runs on the discovery worker; prompts only encode bounded values. Older two-value
hooks keep their existing HOME contract. Old guest hooks without hints use the
conventional guest home fallback.
Guest reads are isolated in a
short-lived application helper with a 1.5-second deadline, cancellation, a 4 KiB
reply limit and native child reaping. A slow/unavailable guest never selects the
Windows host's cluster as a substitute. Nothing invokes kubectl, a shell, an
authentication helper or a Kubernetes API in the product discovery path.
The bundled console entrypoint serves this request directly, avoiding repeated
desktop-image startup. A single-binary developer build uses desktop dispatch.

The same helper reads Git HEAD metadata in Linux-native repositories and linked
worktrees and submodules, and in repositories on Windows drives below
`/mnt/<drive>`. Git and Kubernetes have independent read scopes. Git metadata is
limited to 4 KiB per file and 64 parent directories; links, device/remote paths
and traversal outside the selected distro are rejected. A drive path is accepted
only as a plain absolute path below a single-letter drive: traversal, alternate
streams, reserved device names, wildcards, controls and overlong components have
no Windows spelling and stay on the guest route. Worktree and submodule pointers
spelled as a Windows drive (`C:/...`) or as `/mnt/<drive>/...` map to each other;
UNC and device spellings are refused. Missing or slow reads omit the branch
rather than borrowing a Windows repository's branch.

The helper also reads the guest's Docker client configuration. It resolves the
home exactly as the kubeconfig lookup does (an exported HOME, then the conventional
layout for the validated shell user, never the Windows home), then reads at most
`~/.docker/config.json` (1 MiB, one read) and checks the `~/.docker` directory
(two entry checks in total). A parseable file yields its `currentContext` or
`default`; a missing, malformed, oversized or linked file still counts the
directory as a configured client; no directory or a linked one yields no badge.
The result is only the file-derived default: `DOCKER_CONTEXT` and the `DOCKER_HOST`
presence bit published by the shell hooks keep their precedence in native
discovery, and the guest value is never used when either selector is present.
The helper's Docker scope follows the DevOps feature switch, is absent from
requests of older application builds (no read), and a reply without it is accepted.

The same helper resolves the guest's AWS, Azure and GCP selections and the
Terraform workspace with the selection code native sessions use
(`automexia_devops::providers`); only the filesystem differs. Reads are limited to
`~/.aws/config`, `~/.azure/{config,azureProfile.json}`,
`~/.config/gcloud/{active_config,configurations/config_<name>}` and
`<cwd>/.terraform/environment` (each at most 1 MiB, links rejected, no ancestor
search for Terraform). The request carries only the public selector names in
`guest::SELECTORS` besides `HOME` and `KUBECONFIG`; no credential, endpoint or
profile secret is forwarded or read into a reply. A selector value above
512 bytes, or a request that would exceed the 8 KiB ceiling with them, is never
truncated: the cloud and Terraform scopes are dropped for that request while Git,
Kubernetes and Docker still run. A reply above the 4 KiB ceiling (long multibyte
labels) sheds the cloud, then Terraform, then Docker fields before it would lose
the Git branch or Kubernetes context. Explicit selectors keep their precedence in
the merge: a guest cloud entry only supplies a missing provider or adds the
configured region to an entry naming the same profile, and the Terraform file
only fills a missing workspace.
No daemon, socket, `docker` command or network client is touched, and
`DOCKER_CONFIG` is not published by the shell hooks, so a custom client directory
is not visible to a WSL session.

The passive parser accepts YAML mapping reordering, quoted labels, inline maps
and JSON. The first file defining a named context wins, including an omitted
namespace, which means `default`. At most sixteen files, 1 MiB per file, 256
contexts per file, one YAML document and bounded parsing complexity are accepted.
Malformed input produces no context; credential fields and parser excerpts never
leave the parser. This is deliberately different from managed import review.

## Current limitations

Set `AUTOMEXIA_CONTEXT_PATH_HINTS=0` in the shell to stop sharing these paths; the
next prompt clears every published location field. Removing that setting restores
publication. Invalid or oversized metadata is not admitted as live context.
Incomplete metadata frames retain the previous complete identity, location, directory and
title snapshot while publication is pending. Newly started prompts wait for a
complete frame rather than borrowing retained context. Malformed or incomplete
commits suppress live badges and discovery until a valid complete frame arrives.
Each required value must belong to that frame; omitted optional values are
cleared. Older unframed hooks remain compatible, but a session cannot discard its
frame marker to downgrade to unframed admission after framing has begun. Two values
are retained for Unix/guest shells; native Windows PowerShell retains five bounded
location values. Windows candidates are dropped when a guest or older hook resumes,
and are never forwarded to the guest helper. Generic serialization/debug output
excludes these values. Normal prompts replay cached
frames without new encoder processes. Bash, Zsh and Fish encode values
in-process, so neither startup nor a changed value launches an encoder. Bash 3.2
has an export-attribute subshell fallback; native macOS execution of that
fallback remains a separate gate.

CMD reference-v1 frames are the explicit exception to copying identity into every
frame: they resolve a bounded, complete prior registration from the same terminal.
An unresolved reference is unavailable and clears guest identity and provider hints.
The native CMD prompt fixture checks actual prompt expansion, not only the stored
PROMPT variable. See [ADR 0083](adr/0083-bounded-cmd-prompt-identity-reference.md).
Zsh uses targeted native executable lookups rather than expanding its commands
table, which can enumerate mounted PATH directories in each cold encoding
subshell. This preserves command selection and the user's hashing options.

Cloning a pane while metadata is pending or unavailable uses its owned launch
settings; retained guest identity, directory and title cannot seed the new pane.

CMD cannot dynamically encode changed variables through its native PROMPT alone.
It uses the environment inherited by the application and discards stale guest
hints. Windows network/device configuration paths are rejected. Guest `..` path
components are rejected instead of crossing the guest translation boundary;
use an absolute guest path for such an override. Native provider-backed filesystem
reads and physical desktop/screen-reader checks have separate assurance gates.
A guest helper failure hides its badge rather than
claiming another environment. GUI pixels and screen-reader delivery require
their own native verification; process and model tests do not establish them.

## Verification

Run the owner and boundary tests:

```text
cargo test --locked -p automexia-devops
cargo test --locked -p automexia-terminal --lib prompt_discovery
cargo test --locked -p automexia-terminal --bin automexia kubernetes_icon_raster
python tools/ci/check_prompt_discovery.py
python tools/ci/test_prompt_discovery.py
python tools/ci/test_shell_location_hints.py
cargo test --locked -p automexia-terminal --bin automexia fragmented_location_metadata
cargo test --locked -p automexia-terminal --bin automexia context_ownership_
cargo test --locked -p automexia-terminal --lib automexia::runtime::tests
cargo test --locked -p automexia-terminal --bin automexia title_change_accepts_progress
cargo bench --locked -p automexia-terminal --bench automexia_services -- prompt_identity_before_discovery
cargo bench --locked -p automexia-devops --bench kubernetes_context
python tools/ci/test_shell_location_hints.py --benchmark target/qa/prompt-replay.json
```

With kubectl installed, the explicit Linux/native client regression writes only
a temporary fictional configuration and never contacts its fake API endpoint:

```text
cargo test --locked -p automexia-devops --test kubernetes_prompt native_kubectl -- --ignored
```

For Windows with an installed WSL distribution, build the actual application and
run the helper rehearsal using that distribution's name:

```text
cargo build --locked -p automexia-terminal --bin automexia
python tools/ci/native_wsl_kubernetes_prompt.py --binary target/debug/automexia.exe --distro Ubuntu-24.04 --report target/qa/prompt-native.json
```

That rehearsal obtains real Bash/Zsh/Fish path frames through an independent
wire decoder, then runs real guest kubectl configuration changes, checks exact
namespace replacement/clearing, rejects invalid helper requests, repeats twenty
reads and removes its exact temporary fixture. The separate VT test checks
fragmented OSC decoding, replacement, clearing and cursor preservation.
Its report contains logical case
labels and timings, not private request arguments, credentials or host paths.
Helper process timings are separate from interactive input and frame latency.
Prompt replay benchmarks include shell startup, 1000 prompt callbacks and output
validation per sample; they are not a measurement of keystroke-to-pixel latency.
The same report separately records startup plus two validated prompts. Immediate
identity projection is benchmarked independently, with a literal username oracle.
Title-storm, all-input invalidation, intermediate publication, namespace retention,
stale operation and renderer pending-latch tests guard the loading behavior.
The Zsh regression verifies that startup and the real frame builder do not hash
an unrelated executable at the end of PATH; it does not rely on a
machine-specific timeout.

See [ADR 0055](adr/0055-session-local-prompt-discovery.md) for the ownership boundary.
