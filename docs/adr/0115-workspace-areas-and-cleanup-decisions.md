# ADR 0115: Workspace areas, ratchets and cleanup decisions

Status: Accepted (2026-12-21) for decisions 1 to 8 below. Decisions 9 to 11
are open and need the owner; until they are answered, nothing in the
repository depends on them. The mechanisms named here are delivered in
separate pull requests, and the documentation of each states which of them
exist.

## Context

A code review of the whole workspace, read from the source and not from its
comments or documentation, found a structure that grew by accretion. One
application crate holds about two thirds of the product code. Product identity
and product logic sit inside the engine crates. Shared behavior such as owner-only
file permissions, untrusted-text filtering and strict JSON decoding exists in
several copies. Operating-system conditionals are spread through code that does
not own a platform difference. CI contracts name source files by path, so
moving a file breaks CI before it improves anything. Nothing prevented any of
this from getting worse, so each clean-up could be undone by the next feature.

## Decision

1. **Dependency direction is a rule file, not a convention.**
   `architecture/rules.toml` assigns every workspace crate to one area and
   lists the areas each may depend on. `tools/ci/check_architecture.py` enforces
   it in the repository policy check. Today's violations are listed as
   exceptions that name the step that removes them, and an exception can only be
   deleted, never added without review.
2. **Code health only ratchets.** `quality/baseline.json` records, per crate,
   the functions over 100 lines, files over 1,500 production lines, `unwrap`,
   `expect` and `panic!` calls, `unsafe` keywords, `allow(dead_code)` attributes,
   operating-system `cfg` attributes and print calls, and lists tracked files
   over 1 MiB. A pull request may lower a number and may not raise one without
   a visible edit of the baseline.
3. **One owner for each repeated behavior.** Owner-only file handling, untrusted
   text, strict JSON, product directories, platform process control, shell
   naming and quoting, and background jobs each get one foundation crate. The
   strictest existing implementation is the reference, each crate carries
   property tests, and a consuming crate migrates in its own pull request.
4. **Engine upstream policy.** `rio-window` and `sugarloaf` mention the product
   hardly at all and stay tracking forks that are frozen apart from fixes.
   `rio-vt` and `rio-backend` hold product logic and are treated as owned code.
   The product names, identifiers and logic that they hold move out to the
   application over time, and the rule file's per-crate product-reference count
   only goes down.
5. **Standalone projects.** The agent workspace is the first candidate to leave
   as its own project, because it already depends only on the extension API.
   Library crates follow only after their interfaces have survived two releases.
6. **Folder layout and crate names.** The target layout and crate names are
   accepted as a direction. Renames are applied mechanically so a name can still
   change cheaply, and the folder move comes last, after CI contracts resolve
   source files by logical name.
7. **Outside users.** Nothing in the code shows whether the C interface, the
   WebAssembly bindings or the VS Code host have users outside this repository.
   They are treated as stable and given a version field before their shape
   changes.
8. **CI scripts are retired by class.** A script that guards behavior is kept.
   A script that guards a file layout is replaced by a test of the invariant it
   protects. A script that guards a finished milestone is retired with a
   recorded reason. Nothing is retired in bulk.

## Open decisions

9. **Untrusted-text policy.** The recommendation is the strictest set found in
   the code as the default, including the full bidirectional control range
   U+2066 to U+206F that one copy does not filter, with named relaxations for
   multi-line text. This changes what is rejected, so the owner confirms it
   before the shared text crate lands.
10. **Where the visual baselines live.** About 3,700 baseline images make up
    most of the working tree. The recommendation is a separate store fetched by
    a manifest of hashes. Moving them changes how the visual check obtains its
    inputs and cannot be undone for existing clones, so it waits for the owner.
11. **Unwired provider functions and the unread documentation.** Provider
    functions that nothing runs are either gated behind a feature when they have
    a near-term use, or deleted. Change notes and documents that are generated
    or superseded are pruned only when the owner says which they are. Neither
    is touched before that.

## Consequences

- A new crate must be placed in an area in the same pull request, and a new
  cross-area dependency needs a design change or a reviewed exception.
- Raising a ratcheted number is possible but visible, so a reviewer sees the
  trade-off instead of discovering it later.
- Clean-up work is split into pull requests small enough to review, and each
  one must leave the ratchets and the characterization tests no worse.
- Contributors who add code to an area with a recorded debt are not asked to
  repay it, only not to add to it.

## Alternatives rejected

- **Lint-only enforcement.** Clippy cannot see dependency direction between
  crates or repository-wide size trends.
- **One large refactor.** It cannot be reviewed, it would stall feature work in
  the application crate, and it gives no way to stop halfway safely.
- **Rewriting the history to remove large files.** The tree shrinks without it,
  and a rewrite invalidates every existing clone and signature.
