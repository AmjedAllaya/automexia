# Chats

Chats keeps a copy of your conversations with ChatGPT, Claude and Gemini on
your computer, so you can read them beside your work, search them, mark the
messages that matter and turn them into notes, tickets or tasks.

Nothing signs in anywhere. You download an export from the service, and Chats
reads the file. A saved chat shows the day of its last message and changes only
when you import a newer export.

With the [AI app connector](connector.md), you can also ask an app to save the
chat you are in: "Save this chat to Automexia". That copy is what the app sent,
and saving it again under the same title replaces it.

## Get your export

| Service | Where | What you get |
|---|---|---|
| ChatGPT | Settings > Data controls > Export data | A `.zip` sent by email |
| Claude | Settings > Privacy > Export data | A `.zip` or folder sent by email |
| Gemini | [Google Takeout](https://takeout.google.com): choose only **My Activity**, then only **Gemini Apps**, and set the format to **JSON** | A `.zip` |

The menus belong to those services and may move. A business account may not
offer an export; ask your administrator.

## Import

Give the command the downloaded archive, the folder you unpacked it to, or one
JSON file from it:

```sh
amx chat import ~/Downloads/export.zip
```

The standalone executable uses `automexia chat`. Importing again is safe: chats
that did not change are left as they are, newer ones are updated and your marks
stay. An older export never replaces a newer copy. If a marked message is no
longer in the newer export, it is kept at the end of the chat.

Only what you and the assistant said to each other is kept. Tool calls, their
results, hidden instructions and the model's reasoning are left out. Exports
name attached files but do not hold them, so a message says `[file: name]` or
`[attachment]`.

Gemini's export has one record for each prompt. Prompts that name the same
conversation are put together; the others are grouped by day.

## Read and mark

```sh
amx chat
```

```text
Release plan for 2.0  Claude · message 3 of 3 · 1 marked
──────────────────────────────────────────────────────────────
  You · 2026-12-18 09:00 UTC
  Can we ship 2.0 on Friday?

  Claude · 2026-12-18 09:01 UTC
  Not safely. The migration has no rollback.

● You · 2026-12-18 09:04 UTC · marked
  We decide: ship Monday, and Sam writes the rollback.
──────────────────────────────────────────────────────────────

↑↓ message · PgUp/PgDn scroll · space mark · e export · Esc back · q quit
```

| Key | In the list | In a chat |
|---|---|---|
| `↑` `↓`, `k` `j` | Choose a chat | Choose a message |
| `PageUp` `PageDown`, `Ctrl+U` `Ctrl+D` | Move by a page | Scroll |
| `Home` `End`, `g` `G` | First or last chat | First or last message |
| `Enter` | Read the chat | |
| `/` | Search titles and messages | |
| `Space` | | Mark or unmark the message |
| `e` | | Write the marked messages to a file |
| `d` | Remove the saved chat, after `y` | |
| `Esc` | Show every chat again | Back to the list |
| `q` | Leave | Leave |

`e` writes a Markdown file into the folder you started the command in, with the
marked messages, or the whole chat when none is marked. It never replaces a
file. Commit it as a record of a decision, paste it into a ticket, or ask your
agent to read it.

## Without the screen

```sh
amx chat list --search "rollback friday"
amx chat show 3f2a9c1b --marked > decision.md
amx chat remove 3f2a9c1b --yes
```

`list` shows the start of each chat's name, which `show` and `remove` take. A
search finds chats that hold every word you give.

## Where chats are kept

In the `chats` folder of Automexia's configuration folder, in files only your
user account can read. They are not encrypted beyond what your disk does, are
never uploaded, and are not part of session recovery. To remove everything,
delete that folder.

The command runs where your shell runs. In WSL or over SSH it keeps its chats on
that side, and needs Automexia's command installed there.

To turn Chats off, open Extensions in the command palette.
