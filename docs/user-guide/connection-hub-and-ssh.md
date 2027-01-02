# Connection Hub and remote shells

Automexia is a terminal host for ordinary system remote-access tools.

1. Open a pane with your preferred shell.
2. Run `ssh`, `scp`, or `sftp` using normal shell syntax. In Bash, Zsh and Fish
   panes `ssh` keeps the remote terminal type portable; see
   [Shell integration](../SHELL-INTEGRATION.md#typed-ssh).
3. Review OpenSSH's host-key and authentication prompts.
4. Use terminal tabs, panes, search, selection, and paste as needed.
5. Exit the remote shell or close the pane to release the owned local session.

OpenSSH and the operating system retain credentials, agents, configuration,
host-key policy, authentication, and networking. Automexia never adds Enter to
pasted text.

## SSH connection picker

Press `Ctrl+Shift+P` on Windows/Linux or `Cmd+Shift+P` on macOS, search **Connect**, and
choose **Connect… (SSH)**, or use `Ctrl/Cmd+Shift+J` directly. These are
classic-profile shortcuts; `Ctrl+K` stays available to the shell. It shows only SSH entries from the existing reviewed
inventory and saved connections. Recently used entries come first, followed by
unused favorites and other hosts. Opening this picker does not inherit or change
the broader Connection Hub's filters.

The caret starts in the search field and stays there while you move through the
list:

| Key | What it does |
| --- | --- |
| Type | Narrow the list. Words match in any order (`web prod`), and the best name comes first. |
| `Enter` | Put the highlighted server's `ssh` command at your prompt. You press Enter there to connect. |
| `Right` | Show the details first. Enter then puts the command at the prompt. |
| `Shift+Down` / `Shift+Up` | Mark the highlighted server and move on, to [open several side by side](#open-several-servers-side-by-side). |
| `Ctrl+A` / `Cmd+A` | Mark every server of the list, or unmark them. |
| `Ctrl+N` / `Cmd+N` | Save a new server. It starts with the address you typed. |
| `Ctrl+E` / `Cmd+E` | Change the highlighted saved server. |
| `Ctrl+C` / `Cmd+C` | Copy the command. |
| `Tab` | Move to the list, where `Space` marks a favorite and `I` and `C` insert and copy. |
| `Esc` | Take the marks away, go back, then close. |

**A server you have not saved.** Type `deploy@web.example.com:2222`, or paste a
whole `ssh` command, and press Enter. It works before you have saved or scanned
anything. A plain host name is a search first; it is offered as an address when
nothing matches, or after the matches when it is a full name such as
`web.example.com`. If a saved server already has that address, you get the saved
one. A jump host (`-J`) and a key file (`-i`) are kept. Options the command cannot
keep, such as `-C`, are named in the row. A command with a `ProxyCommand` is
refused, because the same command without it would reach another machine.

**Save it.** `Ctrl+N` opens the form with everything filled in, including a name.
Type another name if you like, and press Enter. You return to the list with the new
server highlighted.

**Production servers.** A server tagged `production` shows its details on the
first Enter, so you see where the command goes before it is at your prompt.

Putting a command at the prompt marks the server as used, and the servers you
used last come first. Showing details, copying and favoriting do not. Nothing you
type in the field is stored unless you save it.

### Open several servers side by side

1. Open the picker and type what the servers have in common, such as `web` or a tag.
2. Mark them: `Shift+Down` marks one and moves on, `Ctrl+A` (`Cmd+A`) marks the whole
   list, and a click with `Ctrl`, `Cmd` or `Shift` marks the server under the pointer.
   Marks stay while you search for more.
3. Press Enter. A new tab opens with a pane for each server, all of the same size, and
   each server's command waits at the prompt of its pane.
4. Press Enter again to start them all.

Once every command waits, the tab [types into every pane](workspace.md#type-into-every-pane),
so that Enter and what you type next go to all of them. `Ctrl+Alt+Shift+I`
(`Cmd+Alt+Shift+I` on macOS) brings typing back to one pane.

- **With a production server among them**, typing stays in one pane, and you press Enter
  in each. The picker says so before you open them.
- **When you type in one of the panes first**, that pane does not get a command any more,
  and typing stays in one pane.
- **Up to 12 servers** open at once. In a small window it is fewer, because every pane
  needs room for about 30 columns and 6 rows, its footer included. To run one command
  on more servers, use [`amx connect`](#run-one-command-on-several-servers).
- **In a small pane, fish** may show only part of a long command, and not what you type
  after it. The command is whole, and Enter runs it. `Ctrl+C` clears it.
- **An address you have not saved** cannot be marked. Press `Ctrl+N` to save it first.
- **A server that asks for something**, such as a password or a new host key, asks in its
  own pane. Bring typing back to one pane before you answer, so the answer does not go to
  the other servers.

### What the picker leaves to OpenSSH

**Uses system OpenSSH** identifies the transport owner. Discovery does not run
`ssh -G`, `Match exec`, provider commands, or authentication helpers. Conditional
`Match` blocks, including their `Include` files, are excluded from static discovery.
Labels are static hints, not the effective OpenSSH configuration: wildcard
settings and conditional routing may differ when OpenSSH evaluates them. A file
selected for inventory is not automatically passed to OpenSSH as `-F`.

Direct launch is still disabled by this build's protected activation gate. The
picker only writes commands, in this pane or in the panes it opens for marked
servers; it never presses Enter for you. The command starts
with a quoted `-oIgnoreUnknown=...` option so that an OpenSSH client older than
the hardening options it contains (for example Ubuntu 22.04's 8.9, which does not
know `EnableEscapeCommandline`) ignores the options it lacks instead of exiting
with "Bad configuration option". OpenSSH keeps only the first `IgnoreUnknown` it
sees, so this one replaces an `IgnoreUnknown` line in your own configuration for
that run; it already names `UseKeychain`, the option such lines most often list.
If your configuration lists other options that your client does not know, add
them to the quoted option before you run the command. No passwords, keys or
vault contents are copied into the picker or its metadata. Authentication,
agents, configuration and host-key policy remain with system OpenSSH.

## Save and open servers from the prompt

Save a server once, then open it by name from any pane:

```console
$ amx connect add web-01 deploy@web.example.com:2222
Saved web-01 (deploy@web.example.com:2222). Open it with: amx connect web-01
$ amx connect web-01
```

You can also paste the `ssh` command you already have. Without a name, the first
part of the host name is used:

```console
$ amx connect add ssh -p 2222 deploy@web.example.com
```

- **Short names.** The start of a name, or of a word in it, is enough:
  `amx connect web` opens `web-01` when nothing else fits, and says so. When
  several fit, choose by number. A server tagged `production` asks first unless
  you type its full name.
- **No name.** `amx connect` lists your servers, the last used first, and asks
  which one to open.
- **Your SSH settings are in the list already.** The hosts in `~/.ssh/config` need
  no saving: short names, lists and tags work for them too. They open as
  `ssh NAME`, with everything you set for them.
- **One command.** `amx connect web-01 uptime` runs it and returns, with the exit status
  of the command. Add `-t` for a full-screen program, as in
  `amx connect -t web-01 htop`.
- **Any other name or address** opens too, because it is given to `ssh` as typed.
- **Tab completes.** In a pane with Automexia's shell integration, Tab after
  `amx connect` completes server names, the parts of a list, `tag:` and `@` tags,
  the words of the command and its options, the server used last first. The shell
  asks `amx` itself, which reads your saved servers and SSH settings and starts
  nothing. If your shell already completes `amx`, that stays as it is. Set
  `AUTOMEXIA_COMPLETION_DISABLED=1` to turn it off, as for other completion.
- **Change or remove.** `amx connect add --replace web-01 deploy@new.example.com`
  and `amx connect remove web-01`. Removing one changes nothing on the server.
- **Scripts and finders.** `amx connect list --json` is stable, and
  `amx connect "$(amx connect list --names | fzf)"` picks with a fuzzy finder.

User, port, jump hosts (`-J`), a key file (`-i`) and `-L`, `-R` and `-D` forwards are
saved. Other options are not, and the command names the ones it left out. Passwords
are never asked for or stored.

A server behind a bastion takes the bastion's saved name, and a cloud machine takes
the command its console shows:

```console
$ amx connect add bastion admin@203.0.113.5:2222
$ amx connect add app -J bastion deploy@app.example.com
Saved app (deploy@app.example.com, through admin@203.0.113.5:2222). Open it with: amx connect app
$ amx connect add shop ssh -i key.pem ec2-user@shop.example.com
Saved shop (ec2-user@shop.example.com, key file ~/Downloads/key.pem). Open it with: amx connect shop
```

See [Jump hosts and key files](#jump-hosts-and-key-files) for how both work.

The command reads `~/.ssh/config`, and the files it includes from that folder,
each time it runs. It changes and copies nothing. `amx connect list --saved` shows
only what you saved. A saved server with the same name as a host comes first. Hosts
in files included from other folders, in `Match` blocks and behind patterns such as
`*.example.com` are not listed, but they open by their full name. In a WSL pane
`ssh` uses the settings inside the distribution, so only saved servers are listed
there.

These are the same servers as in the Connection Hub and the SSH picker. Opening
either shows what you saved at the prompt. The command runs `ssh` in your own
pane, so **Connect** in the Hub stays off as before.

### Import servers from a cloud or a list

Save all the servers of a cloud account in one step. Automexia asks the cloud's own
command, `aws`, `gcloud` or `az`, so sign in there first. It shows what it found and
saves it after you agree:

```console
$ amx connect import aws --user ec2-user --key ~/.ssh/shop.pem -- --region eu-west-1
Asking aws for your servers.
  shop-db   ec2-user@203.0.113.6  new
  shop-web  ec2-user@203.0.113.5  new
Save 2 servers? (y, n, or part of a name to keep only those) y
Saved 2 new servers. Open one with: amx connect shop-db
```

- **Choose.** At the question, part of a name keeps only the servers with it. Words
  after `--` go to the cloud's command: `-- --profile prod`, `-- --project shop` or
  `-- --resource-group web`.
- **Import again** whenever you like. New servers are added, and a server that got
  another address is brought up to date. Names, tags and ports you changed stay.
  Nothing is removed: use `amx connect remove` for that.
- **Behind a bastion or a VPN**, add `--private` for the private addresses, and
  `--jump bastion` to go through a saved server.
- **Tags.** Each server gets the tag `aws`, `gcloud` or `azure`, and the ones you add
  with `--tag`. A label `env`, `environment` or `stage` becomes a tag too, and
  `prod` becomes `production`, which asks before it opens. So
  `amx connect tag:aws uptime` runs on all of them.
- **Left out** are Windows machines and machines without an address, and the command
  says how many.

Any other tool can feed a list. Each line is a name and an address, or a whole `ssh`
command:

```console
$ hcloud server list -o noheader -o columns=name,ipv4 | amx connect import - --tag hetzner --yes
$ amx connect import - --yes < servers.txt
```

Without `--yes` the command shows what it would save and ends. Automexia never sees
your cloud credentials, and asks a cloud only when you run this command.

### Run one command on several servers

Name the servers with commas, or give them a tag and use that:

```console
$ amx connect web-01,web-02 uptime
web-01 |  10:12:03 up 41 days,  2:10,  0 users,  load average: 0.08
web-02 |  10:12:03 up 12 days, 20:31,  0 users,  load average: 0.31
Done on 2 servers.
$ amx connect add --tag web web-03 deploy@web3.example.com
$ amx connect tag:web df -h /
```

`@web` is a shorter way to write `tag:web`. PowerShell drops a word that starts
with `@`, so use `tag:web` or `'@web'` there. Lists can mix names, tags and
addresses, as in `tag:web,db-01,ops@new.example.com`. Names in a list are written
in full, so a command never reaches a server you did not mean.

- **Compare servers.** `amx connect --group tag:web cat /etc/os-release` shows
  equal outputs once, under the names of the servers that gave them. The one that
  differs stands out.
- **One after the other.** `amx connect --parallel 1 --stop-on-failure tag:web
  sudo systemctl restart app` stops at the first server where it fails. Without
  these options 16 servers are worked on at once.
- **Production asks first**, once for the whole list. Add `--yes` in a script.
- **Scripts** get 0 only when the command succeeded on every server. Results are on
  the standard output; notes and errors are on the error stream.
- **Which servers?** `amx connect list --tag web` shows them, and
  `amx connect --print tag:web` prints their `ssh` commands.
- **Stop it** with `Ctrl+C`; every connection ends.

Options go before the servers, because everything after them is the command. The
command gets no input and no terminal, so a password, a passphrase or a new host
key cannot be asked for: open such a server once by its name, or load its key with
`ssh-add`. Colors and other control characters in the output are removed, so no
server can write over what another one said.

## Browse connections with the keyboard

Open **Connection Hub** with `Ctrl+Shift+H` on Windows/Linux or `Cmd+Shift+H`
on macOS. Choose SSH configuration files, review the exact file list, then
confirm the local scan. The file chooser opens in your `.ssh` folder when it
exists, because most file choosers hide it; Automexia reads nothing from it until you
choose files. The Hub does not scan your home folder automatically.
Choose only files you are authorized to inspect; do not select private keys or
vault exports. Included files remain subject to the explicitly granted scope.

The scan reads configuration the way OpenSSH does: `Key value`, `Key=value` and
`Key = value` are the same, quotes and `#` comments work, and a backslash is only
an escape before a quote, another backslash or a space, so `User CORP\jdoe` is
read as written. A relative `Include` is resolved against the folder of the file
you chose, as OpenSSH resolves it against `~/.ssh`, and `~/` works when that
folder is `.ssh`. Each included file applies to the `Host` block that includes it,
and a `Host` or `Match` line inside it ends with the file. On Windows, a path with
`..` is followed there too, under the same limits. An include that would
leave the folder you chose, goes through a symbolic link, or uses a variable such
as `$HOME` or a token such as `%d` is not read and is skipped without hiding the
other hosts; choose that file as well to include it.

After a scan, edit the configuration in your editor and press `U`, `F5` or
**Scan again** (**Rescan** in a narrow window) at the right of the status line to
read the same files again. It picks up added, changed and removed hosts without
choosing the files again, and it reads only the files you confirmed, never new
ones. The remembered files live in memory only: they are replaced when you confirm
a different scan, disappear when the terminal closes, and are never written to
disk. If a file cannot be read, the connections you already had stay on screen and
you can try again. The action is unavailable until a scan was confirmed and while a
host, tags, a change or the file review is open. `U` types a letter into a field
while you type, but `F5` always works.

When a scan leaves something out on purpose, the status line adds "scan skipped N
items" and a **Scan notes (N)** button (**Notes (N)** in a narrow window) appears
beside **Scan again**. Press `D` or choose the button to read what was skipped:
conditional `Match` blocks, `ProxyCommand`, `LocalCommand` and `RemoteCommand`
directives (Automexia never evaluates them), include cycles, and includes that
leave the chosen folder, go through a symbolic link or use `$` or `%`. Without the
notes a missing host looks like a mistake instead of a decision. Each entry shows
the scanner's fixed wording, the folder and name of the file you chose and how
often it happened; line numbers are left out because they can belong to an
included file, and no path, file content or host name is shown. At most sixteen
kinds are listed and the panel says how many more were left out. The notes are
kept in memory only, are replaced by the next successful scan, and a failed scan
keeps the previous ones. Use Up, Down, PageUp, PageDown, Home and End to move,
and Enter, Esc, Backspace or `D` to close; nothing is changed or run. `D` is
available only while the results are showing, never while you type, and not
while a host, tags, a change or the file review is open.

A connection review replaces the list until you go back, so a click on it cannot
select a connection behind it. Long details wrap between words inside their
cards, port forwards that do not fit are counted rather than cut off, and a very
narrow window shows the header tabs as their key letters.

The highlighted connection has its own **Insert** and **Copy** buttons, so a
connection you already know needs no review first. `I` and `C` do the same, and
`Ctrl+Enter` and `Ctrl+C` (`Cmd` on macOS) also work while the search field has
focus. The command is the one the review would give: it is prepared by the same
checks, placed at the prompt without Enter, and a connection that cannot be
prepared says so.

Use the arrows to select a connection and Enter to review it. The mouse wheel
and a precision trackpad move the same selection one row at a time in the
connection, workspace and provider lists and scroll the file list while you
review files to scan; the terminal behind the Hub never scrolls. The wheel does
nothing while you are typing a host, editing tags, editing a saved connection
or vault, or confirming a change, so it cannot alter what you are about to
confirm, and it leaves the cursor in the search field. `/` or
`Ctrl/Cmd+F` focuses search. Outside a text field, `G` changes grouping, `V`
filters favorites, `R` filters recent entries, `S` changes the source filter,
and `X` clears filters. Space reviews a favorite change; `T` edits tags.
Confirm the resulting metadata review to save it. Escape cancels the current
edit or review before closing the Hub. An edit stays attached to its original
connection even if the catalog changes; conflicting changes require a new review.

The section tabs at the top switch between Saved, Connections, Workspaces,
Providers and Vaults, by click or with `N`, `C`, `W`, `P` and `K`. A very narrow
window shows each tab as its key letter. A dialog or a connection review has no
tabs, so it holds one task.

The line at the bottom of the Hub lists the main keys that work in the view you
are in. It changes between the connection list, search, host entry, tag editing,
file review and the connection review, and it never lists a key that would do
nothing there, such as an approval that is currently unavailable. On narrow
windows it shortens itself instead of clipping. The command palette lists the
Hub as **Connection Hub**.

The single-letter keys work on every keyboard layout. On a layout that prints
Latin letters, such as US, AZERTY or Dvorak, press the letter on the key. On a
layout whose characters are not Latin, such as Arabic, Russian, Greek or Hebrew,
the key in the position of that letter on a US keyboard acts instead, so `G`
is the key a US keyboard prints `G` on. The same holds for `Ctrl/Cmd+F`,
`Ctrl/Cmd+V`, `Ctrl/Cmd+A` in the editors, and `/`, which also works from the
key at the `/` position. Text you type into a field always keeps the characters
of your layout, and the approval keys still need a real character, never an
unidentified key.

Backspace removes one visible character at a time in search and tag fields, so
an accented letter, a flag or an emoji with a skin tone is deleted whole instead
of leaving a stray mark behind.

The Hub remembers your grouping and your favorites, recent and source filters
when you close it and restores them the next time it opens, so it comes back the
way you left it. The search text is never remembered, and neither is anything
you type in the SSH picker. Press `X` to clear the filters; the cleared view is
remembered the same way. The view is saved in the Hub's private library file
when the Hub closes, never while you work, and it never changes your connections
or approvals.

`L` opens a single-host review with separate host, user and port fields. The
host can be a name, an alias or a complete IPv6 address such as `2001:db8::1`.
Paste a whole destination like `operator@host.example.test:2222` or
`operator@[2001:db8::1]:2222` into the empty host field and Automexia fills the
host, user and port fields for you; anything ambiguous or invalid is refused as a
whole, and typing `@` or `:` by hand still never changes what you see in the host
field. IPv6 zone identifiers such as `%eth0` are not accepted; use the interface
in your own SSH configuration instead. Tab and Shift+Tab move between fields and
actions. Paste works with `Ctrl+V`,
`Ctrl+Shift+V`, `Cmd+V`, or Shift+Insert in text fields. Unsupported control
characters and overlong text are rejected as a whole. Paste never submits a form
or sends terminal input.

A connection review shows the connection's name and address, how it signs in,
its port forwards and jump hosts when it has any, and how OpenSSH treats the host
key.

From a connection review, choose **Insert command** or press `I` to put the
prepared SSH command at the prompt of the terminal under the Hub. The Hub closes
and the command waits on your command line: read it, edit it, and press Enter
yourself. Automexia never presses Enter, and the insertion is one single-line
bracketed paste to that exact terminal. If a full-screen program or terminal Vi
mode owns the keyboard, nothing is inserted, the Hub stays open and says so; use
Copy instead.

Choose **Copy command** or press `C` to copy the same command and paste it
wherever you like; a failed clipboard write is reported as a failure. Both work
with the pointer and the key. While managed launch is unavailable there are no
Allow buttons; Insert command, Copy command and Cancel are the whole choice. OpenSSH still owns host-key verification, authentication and any
configured helper commands; reviewing inventory does not approve them.

## What is available

The current Hub supports local inventory, saved SSH connections, external-agent
source settings, search, grouping, reviewed favorites and tags, and connection
preparation. Settings are saved privately. Local file
selection and scanning must be repeated after restarting, although within one
session **Scan again** reads the confirmed files without choosing them again; a
saved favorite alone does not grant file access or start a connection.

Managed **Connect**, provider login/refresh, and workspace execution remain
disabled pending protected activation and verification. A provider listed in the
Hub is not evidence of an authenticated account. The Hub does not browse vault
records, fetch passwords, or connect
to a cloud account on the user's behalf.

The **Providers** section is a review-only list of the supported cloud and cluster
tools. Until a public context has been published for a provider it shows
"Not configured" and says so in plain words; the Hub has no control that chooses
or creates a context, so sign in with the provider's own tool in a terminal. The
footer under **Workspaces** and **Providers** counts saved workspaces and provider
tools rather than SSH connections, and states that nothing is started or
contacted from those screens.

## Save and edit SSH connections

From the connection list or the SSH picker, press `Ctrl+N` (`Cmd+N` on macOS) for
a new connection, or `Ctrl+E` (`Cmd+E`) to change the highlighted saved one. To see
them all, choose **Saved** or press `N` outside a text field; press `N` again to
add a connection, or select an entry and press Enter to edit it. A host is enough;
the name, user and port are optional, and a connection without a name gets the
first part of its host name. Choose the OpenSSH default identity or one of
your configured external-agent sources. Passwords and private keys are never
fields in this form.

To start from an existing connection, select it and press `D` (or choose
**Duplicate**). The form opens with its host, user, port, forwards and credential
source and a name ending in `copy` (then `copy 2`, `copy 3`), so a copy is never
mistaken for the original. Nothing is saved until you press Save, and the original is
never changed. Tags and favorites belong to one connection and are not copied.
A connection with advanced settings cannot be duplicated here, for the same reason
it cannot be edited here.

Each field shows its name above what you type, an example when it is empty, and a
short sentence about it under the form. When Save is refused, the field to change
turns red and takes the cursor, and editing it clears the mark; nothing you typed
is lost.

An on-screen keyboard, dictation, or a password manager that types for you can
fill these fields too.

The host field takes the same names, aliases and IPv6 addresses as the single-host
review. Paste a destination or a whole `ssh` command into it to fill every field it
names, jump hosts, key file and port forwards included. Tab and Shift+Tab stay within the form. Left/Right or
Enter changes the credential source. Press Enter in any text field, or on **Save**,
to save; saving never launches a process.
Once a save has been accepted, Escape can leave the editor while the save finishes.
Escape cancels a draft, then returns from the saved list to the Hub. Delete opens
a removal confirmation with Cancel selected. A connection referenced by a
workspace or another connection cannot be removed. Conflicting edits preserve
the draft and require reopening it against the latest saved state.

Saved connections appear immediately in the main catalog and after restart.
Saved connections can also be used from Quick Actions: a shortcut such as
*Connect to web-01* stores only which saved connection it opens and asks the Hub
for the command each time, so renaming a connection or changing its address here
updates every shortcut (see [SSH shortcuts](quick-actions.md#ssh-shortcuts)). Quick
Actions only reads saved connections; adding, editing and removing them stays in
the Hub. Removing a connection leaves its shortcuts in place, and they say that the
host is no longer saved until you pick another.
A field never drops text without telling you: a paste or key that would make a
field longer than it allows, or that contains control or bidirectional
characters, changes nothing and shows a short notice (also announced to screen
readers) until the next accepted edit. The connection and vault editors behave the
same way.
The visual editor handles SSH hosts typed by address. Advanced imported transports,
forwards the notation below cannot say, and recipes retain their existing
library definitions and are not silently simplified by this editor. A source-bound
connection cannot fall back to another identity while managed credential-aware
launching is unavailable.

### Jump hosts and key files

**Jump host** is the server to go through first. Write a saved connection's full
name, an alias from your `ssh` configuration, or `user@host:port`, and separate
several with commas, the first one first. A saved name becomes that connection's
address when you save, together with the servers it goes through itself. Changing
the bastion later does not change the servers behind it, so a connection never
takes another way without you.

**Key file** is the path of the private key for this server, such as
`~/.ssh/id_web`. A name without a folder is one in `~/.ssh`. Automexia saves the
path and never reads the key; `ssh` asks for its passphrase as usual. With a key
file, `ssh` offers only that key, so a server that allows few attempts does not
turn you away because your agent has many. The path can have letters, digits,
spaces and `. _ - + = , @ ( )`. Leave the field empty to use your agent's keys.
Use either a key file or a credential source.

The key file is for the server itself. `ssh` signs in to a jump host with your
agent's keys or the settings in your `ssh` configuration, so load the key of a
bastion with `ssh-add`, or give it a `Host` block. A connection that also has port
forwards ignores your `ssh` configuration file, so its jump hosts need to be
addresses or saved connections.

### Port forwards

The optional **Port forwards** field saves SSH port forwards with the connection.
Write each one the way `ssh -L`, `-R` and `-D` take it, with a leading letter, and
separate entries with spaces or commas:

| Entry | What it does |
| --- | --- |
| `L8080:db.internal:5432` | Opens port 8080 on this computer and reaches `db.internal:5432` from the server (`ssh -L`). |
| `R9000:localhost:3000` | Opens port 9000 on the server and reaches `localhost:3000` from this computer (`ssh -R`). |
| `D1080` | Starts a SOCKS proxy on port 1080 of this computer (`ssh -D`). |

A pasted `-L 8080:db.internal:5432` works too, and an IPv6 destination goes in
brackets, as in `L8080:[2001:db8::1]:80`. A connection keeps up to 32 forwards,
each listening port is used once per side, and every listener binds to loopback:
the editor has no field for a wider bind address, and a saved forward with one
stays in its library definition, unchanged. On Save, text that is not a valid
forward is refused with a short reason and the cursor moves to the field.

Saving never opens a listener. The forwards appear in the connection review with
how each one is confirmed (a remote forward asks for a strong confirmation on every
use), and **Copy command** (`C`) and **Insert command at prompt** (`I`) carry
them as `-L`, `-R` and `-D` options that you run yourself. A connection with
forwards uses a fixed, reviewed set of OpenSSH options and `-F none`, so it
ignores your own `ssh` configuration file for that command; a connection without
forwards is unchanged.

## Configure external-agent sources

Choose **Vaults** or press `K` outside a text field. Press `N` to add a source.
Give it a name and choose System SSH agent, 1Password, Bitwarden, KeePassXC, or
another SSH agent. On Linux/macOS, an optional absolute agent socket path can be
saved; an empty path uses the system agent. Windows uses the native system-agent
endpoint. The provider label describes the intended owner, not a verified login
or a separate running agent.

Tab/Shift+Tab move between fields and actions; Left/Right changes the provider.
Use Save to persist the settings, Escape to cancel, and Delete in the list to
request removal. Sources used by saved connections cannot be removed. Changing a
source invalidates approvals for dependent profiles and workspaces. The vault,
its accounts, keys, and services remain under the vault application's control.

The private connection library uses schema 3. Older schema-1/2 documents load as
migration previews and are upgraded on an explicit successful edit, with the
existing previous-generation recovery retained. Older builds cannot read a
schema-3 library; keep a private copy of the original before upgrading if a
rollback is needed. Later edits also advance the recovery generation. Redacted
library export remains schema 2 and excludes source settings and identity bindings.

## Use an external vault for SSH

Use your vault's supported SSH-agent integration with system OpenSSH. Keep vault
unlocking and key authorization in the vault application; Automexia does not need
your master password, vault export, or private-key contents.

| Credential owner | Setup reference |
| --- | --- |
| 1Password | Enable its [SSH agent](https://www.1password.dev/ssh/agent) and configure your SSH client according to its platform instructions. |
| Bitwarden | Follow the [SSH agent guide](https://bitwarden.com/help/ssh-agent/), including platform-specific agent selection. |
| KeePassXC | Configure [SSH agent integration](https://keepassxc.org/docs/KeePassXC_UserGuide#_ssh_agent_integration) with the external agent. KeePass is a separate application; do not assume identical integration. |

First verify the connection with `ssh` in the intended shell. Windows OpenSSH and
OpenSSH inside WSL run in different environments; configuring a Windows vault
agent does not by itself prove the WSL client can reach it. Automexia does not
change agent services or install a bridge automatically. If the vault is locked,
unlock it externally and retry. Preserve OpenSSH's host-key checks and interactive
password/MFA prompts.

Cloud credentials likewise remain with the provider's own tools and approved
credential store. Use those tools in a terminal; a cached provider label in the
Hub is not a live authentication check.

For troubleshooting, preserve OpenSSH's original diagnostic, confirm the command
works in another ordinary terminal, and inspect
[Remote connections](../guide/remote-connections.md) and
[Troubleshooting](../TROUBLESHOOTING.md).

Unreleased remote products and services are outside public documentation.

## Assurance evidence anchor compatibility

These headings preserve source-owned feature-matrix references after the
public documentation consolidation. They do not expand shipped behavior,
reintroduce private plans, or replace the current status stated above.

### Provider Authentication Framework Current Source Boundary

This compatibility anchor retains traceability to the current public
source, test, and evidence owner. Detailed future or commercial planning
remains private, and unavailable native evidence remains an explicit gate.

### Review Only Workspaces And Broadcast

This compatibility anchor retains traceability to the current public
source, test, and evidence owner. Detailed future or commercial planning
remains private, and unavailable native evidence remains an explicit gate.

### Review Typed Tunnels After Activation

This compatibility anchor retains traceability to the current public
source, test, and evidence owner. Detailed future or commercial planning
remains private, and unavailable native evidence remains an explicit gate.

### Use The Read Only Connection Hub

This compatibility anchor retains traceability to the current public
source, test, and evidence owner. Detailed future or commercial planning
remains private, and unavailable native evidence remains an explicit gate.

### What The Current Managed Ssh Preparation Means

This compatibility anchor retains traceability to the current public
source, test, and evidence owner. Detailed future or commercial planning
remains private, and unavailable native evidence remains an explicit gate.
