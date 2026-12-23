# ADR 0126: AI apps connect to reviews and chats through a server that cannot post

Status: Accepted. Builds on [ADR 0122](0122-reviews-extension.md) and
[ADR 0123](0123-chats-extension.md).

## Context

People review with an assistant beside them. They want it to see what waits for
their review, to point at lines worth a comment, and to keep a conversation
next to their code. The assistants offer no supported way for another program to
read them, but they can all start a local Model Context Protocol server and use
its tools.

## Decision

1. **One extension crate.** `extensions/connector` (`automexia.connector`)
   offers only the command `automexia mcp`, which the AI app starts. It is off
   until turned on, and each tool also needs Reviews or Chats.
2. **Read and draft, never post.** The tools list reviews, read one pull
   request, draft a comment on a changed line and save a chat. There is no tool
   that approves, merges, replies, resolves or runs anything, because text in a
   pull request can steer the assistant that reads it.
3. **Drafts are the person's to send.** A drafted comment is one private file.
   The review screen adds it to the review being written, names the app, and
   forgets it once the person sends or deletes it.
4. **Chats are written, not read.** An app can save the conversation the person
   asks it to. Saved chats are not offered back to apps.
5. **Both protocol eras, without a dependency.** The server answers the
   `initialize` handshake of the 2025 revisions and the per-request versions of
   2026-07-28. It needs only reading and writing JSON lines, so no SDK or async
   runtime is added.
6. **Bounds.** A message is at most 4 MiB, an answer about 120 KB, eight pull
   requests are remembered, and at most 1,000 drafts of 8 KiB wait.

## Alternatives

- **Let the app post after confirming in the app.** Rejected: the confirmation
  would belong to another program, and the person would send words they may not
  have read on the line.
- **A network server.** Rejected: nothing needs one, and a port would have to be
  protected from other programs.
- **The official Rust SDK.** Not taken for four tools; revisit if the connector
  needs sessions, streaming or a network transport.

## Consequences

Whatever the app reads goes to the service behind it; the guide says so. Apps
that cannot start a local program, such as web chat pages, cannot use it.

## Rollback

Turn the extension off, or remove the crate and its registration. The review
screen then finds no new drafts, and the `review-drafts` folder can be deleted.
