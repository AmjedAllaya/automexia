# ADR 0123: Saved AI chats are a first-party extension that reads export files

Status: Accepted. Builds on [ADR 0035](0035-core-domain-and-optional-extension-ownership.md)
and [ADR 0119](0119-git-screen-extension.md).

## Context

Decisions and reviews now happen partly in conversations with assistants. People
want those conversations beside their code: to find them, mark what was decided
and hand it on. The services offer no supported interface for reading a
person's consumer chats with their sign-in, and scripting their web pages or
reusing their session cookies breaks their terms. Each of them does offer an
export of the person's own data.

## Decision

1. **Exports are the source.** `automexia chat import` reads the archive,
   folder or JSON file of a ChatGPT, Claude or Gemini export. Nothing signs in,
   opens a connection or runs a program.
2. **One extension crate.** `extensions/chats` (`automexia.chats`) offers only
   the command hosting point and asks for `FilesystemRead`. It draws with the
   Git screen's terminal, key and text layer and runs in its own process, away
   from the application's input, PTY, resize and renderer paths.
3. **Records are told apart by their shape**, not by file names, which Google
   localizes. Only what the person and the assistant said is kept. ChatGPT's
   export is a tree; the branch ending at its current node is read.
4. **One private file for each chat** in the configuration folder, written by
   the application's private-file adapter, with an index that is only a cache.
   A chat's name is a hash of the service and its identity for the chat, so
   importing again finds the same copy and keeps its marks.
5. **Export files are hostile.** Files are bounded, lists are read one record
   at a time, no name from a file becomes part of a path, archive entries are
   read and never unpacked to disk, and control and direction characters are
   removed before anything is shown or written.
6. **On by default.** It does nothing until its command is typed, and the
   switch in the extension list turns the command off. Saved chats stay when it
   is off and are removed one at a time or by deleting their folder.

## Alternatives

- **Sign in and fetch chats.** Rejected: no supported interface, and it would
  put session secrets in Automexia.
- **A browser button that sends the open chat.** Rejected: the services' terms
  are likely to forbid reading their pages this way, so chats come from export
  files only.
- **One database file.** Rejected for now: separate files need no dependency,
  lose at most one chat when damaged and are easy to remove.

## Consequences

A copy is only as new as the last export, and the screen says when each chat
last changed. This is the third screen on the Git screen's terminal layer, so
moving that layer into a foundation crate, as ADR 0122 asks, is now due. The
formats belong to the services and can change; an import that finds no chat
says so instead of saving nothing silently.

## Rollback

Turn the extension off, or remove the crate and its registration. The `chats`
folder is then unused and can be deleted.
