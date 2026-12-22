# Changelog fragments

Add one Markdown file per user-relevant pull request. Name it
`<issue-or-pr>-<short-description>.md` and begin with exactly one category:
`Added`, `Changed`, `Fixed`, `Security`, `Deprecated`, or `Removed`. The body is a
list of `- ` bullets; indent a continuation under its bullet. A fragment that
covers several categories repeats the category line after a blank line:

```text
Added

- A new thing.

Fixed

- A fixed thing.
```

Write links relative to this folder, such as `../docs/guide.md`: the assembler
rewrites them for the changelog at the repository root. A line that starts with
`BREAKING CHANGE:` inside a bullet marks a breaking change. Use LF line endings, no byte-order mark and no control characters. Put the
file directly in this folder: a fragment in a subfolder is not assembled, so the
repository validation refuses it, and so it does a heading inside a body. The
validation fails a pull request whose fragment does not follow this format.

Documentation-only, tests-only, and internal-maintenance PRs may omit a fragment
only when explicitly labeled. Release preparation runs
`cargo xtask changelog assemble --version <version>`, which assembles the
fragments into the root changelog and removes the consumed files in the release
commit; `--dry-run` previews the result without writing anything.
