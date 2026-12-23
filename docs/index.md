# Automexia Terminal documentation

Automexia is a cross-platform terminal for Windows, Linux, and macOS.
These guides cover current behavior, configuration, development, and release status.

## Start here

| Goal | Page |
|---|---|
| Build and launch on Windows, Linux or macOS | [Build and run](INSTALLATION.md) |
| Learn the basics | [Getting started](GETTING-STARTED.md) |
| Follow the complete user guide | [User guide](user-guide/index.md) |
| Check exact feature status | [Features](FEATURES.md) |
| Find a common answer | [FAQ](FAQ.md) |
| Fix a problem | [Troubleshooting](TROUBLESHOOTING.md) |

## Use the terminal

| Goal | Page |
|---|---|
| Windows, tabs, panes, and sessions | [Workspace](user-guide/workspace.md) |
| Commands, shells, completion, and aliases | [Commands and shell](user-guide/commands-and-shell.md) |
| Search and productivity | [Productivity](user-guide/productivity.md) |
| Files and images | [Files and images](user-guide/files-and-images.md) |
| Remote tools and WSL | [Remote and WSL](user-guide/remote-and-wsl.md) |
| System OpenSSH and explicit inventory | [OpenSSH and remote shells](user-guide/connection-hub-and-ssh.md) |
| Appearance and behavior | [Customization](user-guide/customization.md) |
| Shortcuts | [Shortcuts](user-guide/shortcuts.md), [shortcut-family audit](adr/0051-mnemonic-pane-shortcuts-and-honest-discovery.md) |

## Reference

| Subject | Page |
|---|---|
| Configuration | [Configuration](CONFIGURATION.md) |
| Keyboard | [Keyboard](KEYBOARD.md) |
| Table output | [Table mode, copy formats and inline tables](user-guide/table-output.md) |
| Readable output | [Colored structure of ordinary output](user-guide/readable-output.md), [rule reference](OUTPUT-STRUCTURE.md) |
| Keyboard hyperlinks | [Link review, opening and copying](user-guide/hyperlinks.md) |
| Command line | [CLI](CLI-REFERENCE.md) |
| Named places | [Go to desktop, home or downloads by name](user-guide/places.md) |
| Directory opening | [Desktop handoff and preview](user-guide/open-directory.md) |
| File editing | [Editor choice, file position and preview](user-guide/edit-file.md) |
| Repository navigation | [Git remote and issue-page opening](user-guide/open-repository.md) |
| Shell integration | [Shell integration](SHELL-INTEGRATION.md) |
| Kubernetes prompt context | [Behavior and assurance](PROMPT-CONTEXT-ASSURANCE.md) |
| Image behavior | [Image previews](IMAGE-PREVIEWS.md) |
| Platforms | [Platform support](PLATFORMS.md) |
| Accessibility | [Accessibility](ACCESSIBILITY.md) |
| OpenSSH inventory | [SSH inventory](SSH-INVENTORY.md) |
| Shell productivity and aliases | [Shell productivity](COMMAND-PRODUCTIVITY.md), [aliases](DEVOPS-ALIASES.md) |

## Current status and assurance

| Subject | Page |
|---|---|
| Human-readable feature inventory | [Features](FEATURES.md) |
| Public implementation summary | [Phase audit](PHASE-IMPLEMENTATION-AUDIT.md) |
| Release readiness | [Readiness audit](READINESS-AUDIT.md) |
| Testing | [Testing](TESTING.md) |
| Manual workflows | [Manual feature testing](MANUAL-FEATURE-TESTING.md) |
| Release trust | [Release trust](RELEASE-TRUST.md) |
| Weekly release train | [Release train runbook](RELEASE-TRAIN.md) |
| In-app updates | [Updates guide](UPDATES.md) and [threat model](UPDATES-THREAT-MODEL.md) |
| Linux distribution | [Public release distribution](PUBLIC-RELEASE-DISTRIBUTION.md) |
| Installers, package managers and code signing | [Package channels](PACKAGE-CHANNELS.md) |

## Contributor documentation

| Subject | Page |
|---|---|
| Current architecture | [Architecture](ARCHITECTURE.md), [developer summary](developer/architecture.md) |
| Source and documentation owners | [Contributor source map](developer/source-map.md) |
| Performance measurement | [Microbenchmarks and application campaigns](../tools/renderer-benchmarks/README.md) |
| Terminal implementation and known limitations | [Terminal maintenance status](TERMINAL-MAINTENANCE-REQUIREMENTS.md) |
| UI ownership and verification limits | [Terminal interaction status](TERMINAL-INTERACTION-REQUIREMENTS.md) |
| Dependency placement | [Build, wrap, and adopt](BUILD-WRAP-ADOPT-ARCHITECTURE.md) |
| Feature ownership | [Feature ownership audit](FEATURE-OWNERSHIP-AUDIT.md) |
| Architecture decisions | [Decision index](DECISIONS.md) |
| Documentation rules | [Documentation guide](DOCUMENTATION.md) |
| Testing and release | [Developer testing](developer/testing-release.md) |
| Build storage and cache cleanup | [Development cache](DEVELOPMENT-CACHE.md) |
| Public/private boundary | [Private documentation policy](PRIVATE-DOCUMENTATION-POLICY.md) |

## Public feature-status boundary

Some source behavior is disabled or release-gated. Its documentation records
current boundaries and missing evidence, not future promises.

Source modules do not establish public availability. See
[Features](FEATURES.md) and the [Private documentation policy](PRIVATE-DOCUMENTATION-POLICY.md).

## Documentation maintenance

When public behavior changes, update its guide, reference, architecture,
feature status, platform evidence, tests, and release notes together. When a
draft includes future features or commercial material, preserve it only in the
ignored private documentation workspace and remove public links to it.

## Command-productivity evidence status

Accepted source work partial overall: shell-productivity code has local test
evidence, but native and release evidence remains incomplete.
See [Autocomplete evidence](research/CP5-AUTOCOMPLETE-RESEARCH.md)
and [DevOps alias limits (CP3.3)](DEVOPS-ALIASES.md) for details.
