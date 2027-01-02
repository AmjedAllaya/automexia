# ADR 0143: Import servers from a cloud or a list

Status: Accepted. Extends [ADR 0135](0135-servers-from-the-prompt.md).

## Context

People with many servers keep them in a cloud account or in another tool. Saving
them one at a time is slow, and a cloud machine often has another address after it
was stopped and started. Other terminals solve this with cloud accounts that are
connected to the application, which then holds a credential and synchronizes in the
background. Automexia stores no credentials and starts nothing by itself.

## Decision

1. **The person runs it.** `amx connect import aws`, `gcloud` or `azure` starts the
   cloud's own command once, in the foreground, and ends. Signing in, profiles,
   projects and permissions stay with that command.
2. **The request is fixed and only lists.** It is an exact argument list that asks
   for the identifier, name, addresses, system and labels, and for Azure the
   administrator's name. Words after `--` are added as they were typed, for a
   profile, a region or a filter. Nothing passes through a shell.
3. **Everything else is a list.** `amx connect import -` reads lines with a name and
   an address, or whole `ssh` commands. Any provider, inventory or script can feed
   it, so there is no adapter for each of them here.
4. **Nothing is saved before it was shown.** The servers are listed with what is new
   and what changes, and the person agrees or keeps a part of them. A script needs
   `--yes`. All of them are one write of the library, or none.
5. **An imported server keeps an identifier made from the source's own one.**
   Importing again finds it under any name. Only its address changes, and what the
   person gives as an option now. Its name, tags, port and other settings stay.
6. **Nothing is removed.** A server that is missing from an answer can be in another
   region or account. `amx connect remove` removes it.
7. **What a source says is data.** Names and addresses pass the same checks as typed
   ones. One that fails is left out with its reason. An answer is limited to 4 MiB
   and one minute, a list to 1 MiB.
8. **Production is marked.** When a cloud label says that a machine is for
   production, it gets the tag that makes opening it ask first.

## Consequences

- The command needs `aws`, `gcloud` or `az` on the `PATH`, and says so when it is
  missing. On Windows `gcloud` and `az` are command scripts. They are found too, and
  the standard library refuses an argument it cannot quote for them.
- Windows machines are left out, and so are machines without an address.
- A cloud other than Azure does not know the user to sign in as. `--user` sets it,
  also later for servers that were imported before.

## Alternatives

- *Connect a cloud account to Automexia.* It would hold a credential and run in the
  background.
- *Call the cloud's interface directly.* That needs a credential, a client for each
  cloud and network access for the application.
- *Read an inventory each time a server is opened.* Opening would wait for a cloud,
  and not work without a network.
