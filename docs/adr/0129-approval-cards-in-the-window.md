# ADR 0129: Approval cards inside the window

- Status: accepted
- Date: 2026-12-29
- Extends: [ADR 0102](0102-agent-workspace.md) and
  [ADR 0108](0108-agent-workspace-extension.md)

## Context

An agent's approval request could be answered only on the board, a program the
person had to start and keep open in a pane, or in the agent's own pane. With
several agents working, the person wants to answer where they are, without
starting anything.

ADR 0102 left this open: it needs a hosting point in the extension API, an
overlay with keyboard, mouse and accessibility handling, and a place to draw
that is not the footer, which ADR 0008 keeps read-only.

## Decision

1. **One generic hosting point.** `automexia-extension-api` gains `decision`:
   an extension offers a `DecisionProvider` that opens a `DecisionSession`. A
   session returns bounded `DecisionCard`s (title, body, context, warning, the
   asking pane) and takes `Allow` or `Deny`. The extension never draws, reads
   input or touches a window, and the contract names no agent. The application
   runs the sessions on one worker thread, which exists only while a provider
   wants to be watched, so pane, input and render paths do no file work.
2. **The card is the application's.** It is drawn at the top right, above the
   terminal and below every dialog, and it is not modal. The terminal keeps the
   keyboard until the person runs `ReviewApproval`.
3. **An answer is deliberate.** A card that has just appeared ignores clicks and
   `Enter` for 600 ms. A button acts on release over the card it was pressed on.
   The keyboard starts on **Later**, and a new card returns it there. There are
   no one-key answers, for the reason ADR 0102 gives.
4. **The person sees what they allow.** The command keeps its line breaks and is
   shown in full up to 16 KiB, scrolling when long; a cut one says so. Secrets
   are redacted as on the board, and hidden or direction-changing characters
   appear as their code points. A window too small to show the body offers no
   answer.
5. **The window is a host like the board.** The agent workspace runs the same
   host, rules, timeout and audit log. It hosts only while no other host runs. A
   board that starts asks the window to step back; requests waiting then go back
   to the agents' own prompts, and the window hosts again after the board quits.
6. **On with the workspace.** `[agents] cards` defaults to true. `false` leaves
   approvals to the board and the agents.

## Consequences

- With the workspace on, an agent that asks now waits for the window, up to the
  rule file's timeout, instead of being left to its own prompt at once when no
  board runs.
- The core has one more contract and one more thread while cards are wanted.
- A request waiting in the window is not carried over to a starting board. A
  handover would need hosts to pass pending state between processes, and the
  agent's prompt is a safe place for the question.
- Rendering and input were exercised on Linux under X11 with the software
  renderer. Windows, macOS, Wayland and screen readers have not been exercised
  natively.

## Alternatives considered

- **Buttons in the pane footer.** ADR 0008 keeps it free of actions, and a
  footer has no room for a command.
- **A modal dialog.** It would take the keyboard from someone typing, so a
  keystroke meant for the shell could answer it.
- **Starting the board automatically.** It takes a pane and still leaves the
  person to find it.
