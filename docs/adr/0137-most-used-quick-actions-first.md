# ADR 0137: The Quick Actions list starts with what a person uses

Status: Accepted.

## Context

The list was in the order of names. A person with forty actions who uses five of
them had to search or scroll each time, and the highlight, which Enter takes, was
on whatever name came first. Search had the same problem: between two names that
match equally well, the shorter one won.

## Decision

1. **Pinned, then most used, then by name.** Pinned actions keep the order of their
   names, so a person can rely on where they are. The others are ordered by use,
   where a use counts for half after fourteen days. Actions that were never used
   keep the order they had. Making an action counts as one use.
2. **In a search the match still counts most.** Use adds a little to how well an
   action matches: enough to decide between similar matches, never enough to lift a
   poor one over a good one.
3. **Use is kept in its own file**, `usage.json` in the private actions folder, apart
   from `actions.toml`. Using an action therefore never changes what is saved, its
   revision, its previous copy or its exports. The file holds an identifier, a
   number, a time and a pin for each action. Commands, values, folders and machine
   names are never in it, nor is anything about provider actions, whose
   identifiers come from the person's cloud context.
4. **The Quick Actions worker owns it.** A use counts in memory at once. The worker
   then saves it after it has answered searches, under a lock and by replacing the
   file, on top of what other windows wrote. Input and drawing never wait for it.
5. **It is never worth an error.** A missing or damaged file means the order of
   names. A file from a later version is left as it is. Where nothing can be
   written, use counts until the app closes.

At most 1,024 actions are kept, in at most 256 KiB. An action that is no longer saved
is forgotten when it was not used for about two months, so undoing a delete brings
its place back.

The order and the forgetting are pure code in `automexia-command-productivity`
(`ActionUsage`, `ActionIndex::search_ranked`). The application owns only the file.

## Alternatives

- **Keep it in `actions.toml`.** Rejected: every use would be a new revision, which
  refuses an edit that is open in another window, and it would travel in exports.
- **Most recent first.** Rejected: one use of something rare moves the daily ones.
- **Pins only.** Rejected: the person has to keep the list in order themselves.
- **Let people drag actions into order.** Rejected for now: pins give a fixed place
  to the few that need one.

## Consequences

Opening the list and pressing Enter uses the pinned or most used action. An older
version ignores the file, so going back restores the order of names, and coming
forward again finds the pins.
