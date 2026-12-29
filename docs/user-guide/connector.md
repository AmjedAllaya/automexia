# AI app connector

Your AI apps can read the reviews that wait for you, draft comments for you to
send, and save a chat into Automexia. Claude, Codex, Gemini and other apps that
speak the [Model Context Protocol](https://modelcontextprotocol.io) can use it.
They cannot approve, merge or post anything.

## Set up

1. In the command palette, open **Extensions** and turn on **AI app
   connector**. Also turn on **Reviews** if the app should see reviews;
   [set it up](review.md#set-up) as usual. Chats is on unless you turned it off.
2. Run this to see the line to copy for your app:

   ```sh
   amx mcp setup
   ```

   It prints a command for Claude Code, Codex, Antigravity and Gemini CLI, and
   the entry for apps set up with a JSON file, such as Claude Desktop and
   Cursor.
3. Restart the app if it was open.

The app starts `automexia mcp` itself, on the computer it runs on. An app
running on Windows cannot start a copy installed inside WSL by its Linux path,
and the other way round, so install and set up Automexia on the side where the
app runs.

## What to ask

- "What is waiting for my review?"
- "Review acme/web#41 and draft comments on anything risky."
- "Save this chat to Automexia as Release plan."

## Drafted comments

A drafted comment is not posted. Open the pull request with `amx review`: the
comment is on its line, marked with the app's name, as part of your review.
Change it with `c`, delete it on the review page with `x`, or send it with your
review, where it is posted under your name like any comment of yours. It is part
of whatever review you send, an approval too, so the review page says how many
were drafted by an app and names the app beside each. Until you
send or delete it, it waits on your computer, also when you leave the screen.

A second draft on the same line replaces the first. If a line already has a
comment of yours, the draft waits until that one is sent or deleted.

## What the app can and cannot do

| It can | It cannot |
|---|---|
| List your reviews and search for others | Approve, request changes or merge |
| Read a pull request's description, discussion, checks and changes | Post, reply, resolve or run checks again |
| Draft comments on changed lines | See your sign-in tokens |
| Save a chat you ask it to save | Read your saved chats |

What the app reads goes to that app and the service behind it, under its terms.
Turn the connector on only for apps you would let see your pull requests.

Text in a pull request is written by other people and can be worded to steer an
assistant, for example to put something from another of your repositories into a
comment. The connector says so with everything it returns, and nothing it offers
can post. Read a drafted comment before you send it, as you would one from a
colleague.

## Turn it off

Turn **AI app connector** off under **Extensions**; every request is then
refused. To remove it from an app as well, delete the `automexia` entry there.
Drafted comments stay in the `review-drafts` folder of Automexia's
configuration folder until you send or delete them, or delete the folder.
