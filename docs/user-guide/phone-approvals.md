# Approve from your phone

Your agent keeps running on your computer, in an Automexia pane, while you read
its questions on your phone and allow or refuse them. The connection is the
agent maker's own service. Automexia runs no server and sends nothing for this.

The steps below are as each maker described them in December 2026; their pages
are the ones to trust if something has moved.

## Claude Code

It needs a claude.ai sign-in on a Pro, Max, Team or Enterprise plan. API keys do
not work, and on Team and Enterprise an owner turns the feature on first.

1. In a pane, run `claude --remote-control`, or type `/rc` in a session that is
   already running.
2. Open the link it shows with the Claude app on your phone, or find the session
   at [claude.ai/code](https://claude.ai/code).
3. To be told when it waits for you, run `/config` and turn on **Push when
   actions required**.

[Claude Code's Remote Control guide](https://code.claude.com/docs/en/remote-control)

## Codex

Phone access is set up from the ChatGPT desktop app on macOS or Windows, not
from the command line, and Linux is not listed as a computer it can reach.

1. In the desktop app, open **Settings > Connections**, set up access and scan
   the code with your phone.
2. Read and approve from the ChatGPT app.

The guide does not say that a session started in a terminal shows on the phone,
so start the work from the app if you want to follow it from there.
[Remote connections](https://learn.chatgpt.com/docs/remote-connections)

## Before you leave your desk

- **Quit the approval board** with `q` if you use the
  [agent workspace](agent-workspace.md#the-board). While it is open, a question
  waits on the board first and reaches the agent, and so your phone, only when
  you do not answer there in time.
- **Leave the pane open.** Closing it, or quitting Automexia, stops the agent.
- **Keep the computer awake and online.**
- **Check the permission mode.** From the phone the agent can do whatever it
  could do at the desk.

For any other agent, see its own documentation.
