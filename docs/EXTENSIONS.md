# Extensions

Automexia's public extension documentation is a maintenance and security
boundary, not a product catalog or marketplace roadmap.

## Current public status

Automexia v0.4 does not provide public third-party download, installation,
enablement, or marketplace distribution.

The source may contain optional internal components. Their names and scaffolding
do not announce a public feature. Public behavior is limited to
[the feature catalog](FEATURES.md).

## Signed settings metadata source contract

The local verifier can decode optional `settings.v1.json` declarations from an
already verified package. The existing content signature covers that member;
manifest v1, signature framing, receipts, required members and release gates are
unchanged. This source API does not install settings, execute components or
promise that a declared option has an active consumer.

Schema 1 binds the verified publisher, extension and version. It accepts plain
feature labels and descriptions, Boolean enable defaults, and Boolean, Choice
or Integer options. Metadata is bounded to 64 KiB, 16 features, 8 options per
feature and 64 total controls including enable rows. Labels, descriptions,
local IDs and choices have separate limits. Defaults must match the declared
type, choices and integer range/step; unknown fields, duplicate identities and
unsafe text are rejected as a whole. The pure decoder reuses strict JSON parsing.

A package without declarations retains its previous behavior. Invalid optional
metadata returns a bounded typed Settings error without changing acceptance of
an otherwise valid legacy package. Signature, publisher or revocation failures
still reject the package. Call this projection on the verification worker, not
on terminal input or rendering paths. The literal example is maintained in
[`settings-metadata-v1.json`](../tests/fixtures/ecosystem/settings-metadata-v1.json).

## Hosting points

A first-party extension reaches the terminal only through a small number of
application-owned hosting points. Each is a contract in
`automexia-extension-api::integration` that the extension implements to *offer*
something. The application validates the offer, applies it and decides when to
call. No hosting point names a particular extension, and none grants authority;
the manifest and the application's broker do that.

- **Pane environment.** An extension declares the environment variables it
  owns, then returns a bounded list for each new pane so a program started
  there can find the extension. Names must be upper-case ASCII in the
  `AUTOMEXIA_` namespace, so an extension can never set `PATH`, `LD_PRELOAD` or
  `SHELL`. A variable is either assigned by the extension (an inherited copy is
  cleared at startup so an inner Automexia never reports to an outer one) or a
  switch the person sets (it is only forwarded). Each variable says whether it
  crosses into WSL as a copy or with a converted path, and the application
  merges `WSLENV` for it. The application accepts only declared, assigned names
  and ignores the rest. The call happens while a pane is created and must use
  data already in memory.
- **Commands.** An extension serves one top-level command. The application
  hands over every argument after the command name before its own parser reads
  any option, so the extension owns its grammar, help and errors and returns the
  exit code. Root help lists the command. A command name that a core command
  already uses is a registration defect that a test catches.

Registration is fixed when the process starts and is validated: well-formed
names, bounded counts, and no variable or command owned by two extensions.
Neither point runs on the input, PTY, resize or render paths.

### How an extension crate connects

An extension crate never imports the application or `rio-backend`. Its domain
and adapter modules stay free of the machine, and one `integration` module is
the only place that reads the environment or the platform's directories. The
application hands that module what it needs as plain data: a `HostFacts` value
(its identity, where its configuration lives, its terminal width) and the
user's settings through a shared handle that the extension reads from memory.
The application's side is one file under `automexia/builtins/` that fills in
those facts and returns the extension's registration. The agent workspace is the
reference: `extensions/agent-workspace/src/integration/` and
`apps/automexia-terminal/src/automexia/builtins/agent_workspace.rs`.

An extension is also listed in the built-in catalog (`MANIFESTS`) so it appears
in the extension list, starts off and is turned on or off there like the others.
An extension that offers only a command, and so does nothing until it is typed,
may start on; the Git screen does ([ADR 0119](adr/0119-git-screen-extension.md)),
and so does Chats ([ADR 0122](adr/0122-chats-extension.md)).
The Reviews command starts off, since it talks to services with the person's
sign-in ([ADR 0121](adr/0121-reviews-extension.md),
[ADR 0123](adr/0123-merge-requests-through-glab.md),
[ADR 0124](adr/0124-azure-devops-through-az.md)).
The AI app connector starts off too, since it shows another program what that
sign-in can see ([ADR 0125](adr/0125-ai-app-connector.md)).
When an extension had a setting before it had a switch, it decides how the two
combine and says so in its ADR; the agent workspace lets an explicit switch win
and otherwise keeps honoring `[agents] enabled`. The application hands the
extension only the person's choice as a plain value read from its extension
state.

## Ownership rules

1. Core owns terminal input, PTY/process lifecycle, VT state, rendering,
   windows, tabs, panes, configuration, clipboard, and stable capability
   contracts.
2. Optional code receives only declared bounded data and capabilities.
3. The application owns privileged filesystem, network, credential, provider,
   and process operations.
4. Optional work stays off terminal input, PTY, resize, renderer, and startup hot
   paths.
5. Results are validated, route/session/generation bound, cancellable, and stale
   results are rejected.
6. Disable and uninstall cancel and join work, remove only exact owned state,
   preserve user files, and leave the terminal usable.
7. Credentials remain with platform or external-tool owners.

## Capability model

A capability binds exact package/component identity, operation, scope, route or
resource, generation, expiry, and revocation state. Unknown, stale, widened, or
mismatched requests fail closed. No optional component receives ambient
terminal content, history, clipboard, environment, filesystem, network,
credential, process, or PTY authority.

## Contributor checklist

Before changing public extension infrastructure:

- identify the current contract, code, test, lifecycle, and packaging owners;
- keep one source of truth and preserve core dependency direction;
- bound bytes, dimensions, counts, depth, queues, concurrency, time, retries,
  caches, storage, and logs;
- use typed executables and exact argument arrays;
- treat package data, paths, metadata, and output as untrusted;
- test malformed, oversized, stale, cancelled, saturated, crash, restart,
  disable, uninstall, recovery, and shutdown behavior;
- verify no optional failure breaks the basic terminal; and
- update public docs only for explicitly published baseline behavior.

See [Architecture](ARCHITECTURE.md),
[Build, wrap, and adopt](BUILD-WRAP-ADOPT-ARCHITECTURE.md),
[Feature ownership](FEATURE-OWNERSHIP-AUDIT.md), and [Testing](TESTING.md).

Unreleased extension ideas, detailed architecture, integrations, services, and
commercial packaging remain private.
