# In-app updates threat model

Status: Not implemented (planned, step 1). This model covers the update design
that [ADR 0114](adr/0114-in-app-updates.md) records. It exists before the code so
that each pull request that delivers a mechanism is reviewed against it, and
each control below names the test or gate that must prove it.

## Assets

Protect the integrity of the installed program and its helpers, the person's
running terminal sessions and unsaved work, their settings and credentials,
their trust in what the product says about itself, and their network and disk
resources.

## Trust boundaries

| Source | Trust |
|---|---|
| Embedded release public key set | Trusted. It ships inside the signed-by-us build and is the only trust anchor |
| GitHub API, Atom feed and release downloads | Untrusted transport and storage. Nothing from them is acted on before verification |
| `SHA256SUMS` and its signature | Trusted only after the signature verifies against a key that may sign the version the signed comment names |
| `release-manifest.json`, `update-info.json` | Trusted only when their hash appears in the verified `SHA256SUMS` |
| Release text, titles and the GitHub release body | Untrusted display text. Never used for a decision. Notes shown come from `update-info.json` |
| Staged package bytes | Untrusted until verified again by the finisher at apply time |
| The install folder and the per-user data folder | Writable by others in the worst case. Read through no-follow, private-permission adapters |
| Local proxy and certificate settings | Honored, but never allowed to lower the signature checks. Proxy settings come from the environment and, on Windows, a fixed proxy in Internet Settings; macOS system settings and proxy scripts are not read yet |

The terminal process, the update helper and the finisher are three separate
trust zones. Only the finisher holds elevated rights, and only for the time of
one installer run.

## Threats and required controls

| Threat | Control | Evidence required |
|---|---|---|
| A network attacker serves a fake or modified release | Signature over `SHA256SUMS`, then size and SHA-256 per file, then manifest match. TLS with the system trust store is defence in depth, not the anchor | Known-answer signature tests, tampered-byte and truncated-file tests, wrong-key and unsigned-release tests |
| A replayed old release is offered as an update (downgrade) | Strictly-newer ordering from the shared vectors, and the finisher repeats the check against the installed version | Shared vector tests against `release_identity.py`; downgrade and same-version tests |
| The release account or repository is compromised | The attacker cannot sign without the offline signing credential. A revoked key is refused and the key set can add a successor | Key-set tests for expiry, revocation and rotation; the [release signing key drill](RELEASE-TRUST.md#release-signing-key-drill) |
| A stale release is replayed after a fix | Only strictly newer releases are updates, a version range per key, and a minimum-version field in signed `update-info.json` | Range boundary tests |
| A hostile `update-info.json` or manifest (huge, nested, invalid UTF-8, control characters, lookalike text) | Size, depth and field limits, strict schema, unknown major schema refused, text rendered as inert plain text with control characters removed | Parser fuzz target and corpus; limit and boundary tests |
| A hostile package or archive (path traversal, links, absolute paths, bombs) | The finisher only runs the platform installer on a file whose hash it just verified, or extracts with a no-follow, size-bounded, path-checked reader | Traversal, link, oversize and bomb tests per archive kind |
| Time-of-check to time-of-use swap of the staged file | The staged file is in a private folder, opened once, held with a share-read-only handle (Windows) or a read-only descriptor, and verified from the open handle | Replace-after-verify test on each platform |
| Local privilege escalation through the elevated step | Elevated code is the platform installer or the packaged helper in `/usr/bin`, which only an administrator can change. That helper takes one folder, reads only the fixed signed-file names and the signed package name from it without following links, copies the package into a folder only an administrator can change, and verifies the signature and that copy before installing it. On Windows the finisher is copied to a private folder, is never loaded from a writable install folder, and holds the verified package open, denying changes, until the installer ends | Review of the argument list; tests that a changed, longer, linked, unsigned or older package is refused; test that a held package cannot be changed |
| Command or argument injection when starting processes | Typed executable paths and exact argument arrays. No shell string, no `sh -c`, no `cmd /c`, no expression evaluation | Argument-vector tests; source search gate for shell strings in the update code |
| A rate-limit or outage turns into a hammering loop | Conditional requests, one request per check, jitter, backoff from one hour to one day, and a hard cap on retries per day | Scheduler tests with a fake clock |
| The updater slows or blocks the terminal | Nothing runs on input, PTY, resize, render or startup paths. The first check waits after the window is ready and is cancellable | Startup and input latency benchmarks with the topic enabled and disabled |
| A failed or half-applied update leaves a broken install | Previous build kept, `--version` smoke test, probation marker, automatic rollback and `amx update rollback`. Settings files are versioned, so an older build never reads a newer file | Per-platform fault-injection tests: kill during copy, installer failure, smoke-test failure, disk full |
| An update kills the person's running sessions | The update is staged while the app runs. Restart is the person's choice and the prompt says that shell sessions end | UI test of the prompt text and the "later" path |
| A second instance, a helper or a warm-up process holds files open | The finisher stops or waits for Automexia processes through the platform's own mechanism, bounded in time, and reports what blocked it | Test with a held-open helper on Windows; busy-binary test on Linux |
| Information leaks through the check | The only identifying data is the `User-Agent` of version, operating system and architecture. No identifiers, no usage data, no account data. Logs are redacted and bounded | Request-capture test that asserts the exact headers and body |
| A person with checks off is contacted anyway | With checks off the helper is never started and no update request is made. Manual commands stay explicit | Test that the scheduler topic is absent when disabled |
| A managed machine must stop updates | A machine policy (a file only an administrator writes, or the Windows Policies registry key) turns checks or installs off and wins over the person's setting. The helper enforces it, and a policy that cannot be understood turns updates off | Parsing and fail-closed tests of the file, and a test of which commands each permission stops. The registry reader has no automated test |
| A malicious proxy or captive portal answers with a login page | Any non-JSON, oversize or redirect-to-another-host answer is a "could not check" result, never a parse attempt | Redirect, content-type and size tests |
| Signing key loss or leak | Key set supports a successor, a revocation list ships inside the build, and the response plan is written before the first updater release | [Release signing key drill](RELEASE-TRUST.md#release-signing-key-drill) and `automexia-update-helper/tests/rotation.rs` |

## Residual risks, stated plainly

- A person who installs the first updater release by hand relies on the download
  page. Earlier builds cannot check that release. This is the same trust they
  already extend today.
- The Windows and macOS builds are not signed by an operating system authority
  yet. Until they are, a user's operating system will not vouch for an update. Only
  Automexia's key does, and the interface says so in plain words.
- A compromise of both the repository and the offline signing credential defeats
  the design. The offline credential, the rotation drill and the revocation list
  limit the damage and the time it lasts.
- The elevated installer step is the platform's. Its own vulnerabilities are
  outside this model, and the step is kept as small as the platform allows.

## Review gates

Each pull request that adds executable update code must show: the new
dependency's supply-chain review record and a passing dependency check; the
parser fuzz target running in CI; per-platform native test evidence for any apply
step; the benchmark results for the startup and input paths; and a second
reviewer for changes to protected paths such as workflows and packaging.
