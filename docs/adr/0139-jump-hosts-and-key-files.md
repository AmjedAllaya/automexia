# ADR 0139: Jump hosts and key files for saved servers

Status: Accepted. Extends [ADR 0135](0135-servers-from-the-prompt.md), whose sixth
decision refused a jump host and left a key file out.

## Context

Many servers are only reachable through a bastion, and cloud machines usually come
with a key file of their own: the command a cloud console shows is
`ssh -i key.pem user@host`. A saved server could hold neither, so those servers
needed a `Host` block in the OpenSSH configuration and were not found by name,
tag or list.

## Decision

1. **A saved server holds a route and a key file.** The Hub's form has a field
   for each, and a pasted `ssh` command with `-J`, `-i`, `ProxyJump` or
   `IdentityFile` fills them. A proxy command, `-W` and another configuration
   file stay refused: they still decide where a connection goes, and a saved
   server cannot hold them.
2. **A jump host can be a saved server's name.** It becomes that server's address
   when the connection is saved, after the servers it goes through itself,
   because OpenSSH does not know saved names. Only a full name counts. Anything
   else is an address or an alias from the person's configuration. A route has at
   most eight servers.
3. **Only the path of a key file is stored**, from the home folder when it is
   inside it, so that it holds no account name. Automexia never opens the file;
   OpenSSH does. Exporting connections removes the path with everything else
   about signing in.
4. **Nothing in a path or a route is read by a shell.** A path has letters,
   digits, spaces and plain punctuation. That leaves out what a POSIX shell, fish,
   PowerShell, `cmd` or OpenSSH itself would expand, so one way of quoting is
   right for all of them. It is checked again each time it is used.
5. **With a key file, OpenSSH offers only that one** (`IdentitiesOnly=yes`). An
   agent with many keys would otherwise use up the attempts a server allows.
6. **The file format does not change.** A route uses the field the format already
   has. A key file is an identity of the existing file kind, with a new owner, and
   its path in the identity's label. A version before this one opens such a
   library: it cannot prepare a server with a route, connects to one with a key
   file with OpenSSH's own keys, and does not offer either for editing.
7. **The reviewed launch does not know them.** Its argument grammar and its review
   refuse both, and its gate is unchanged. They are only in commands the person
   runs or places at a prompt.

## Consequences

- OpenSSH takes one key file for the server itself. It signs in to a jump host
  with the agent's keys or the person's configuration, and `amx connect add` says
  so when a saved jump host has a key file.
- A route is a copy. Changing a bastion's address does not change the servers
  behind it.
- A connection with port forwards ignores the OpenSSH configuration, so its jump
  hosts need to be addresses or saved servers.
- A key file and a credential source both say how to sign in, and the form
  accepts one of them.

## Alternatives

- *A reference to the jump host's entry.* It would follow a changed address, but
  a removed or changed entry could then send a connection another way without
  anyone having asked for it.
- *A new format version with a key file field.* An older version would refuse the
  whole library, for a value that only one field needs.
- *Copying the key into the library.* Private keys stay where OpenSSH and the
  person keep them.
