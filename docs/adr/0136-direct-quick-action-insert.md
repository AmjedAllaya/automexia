# ADR 0136: Choosing an ordinary Quick Action puts it on the prompt

Status: Accepted.

## Context

Every Quick Action opened a page with its exact command, and a second Enter put it
on the prompt. Nothing runs at that point either way: the text waits on the prompt,
in full and editable, for the person's own Enter. For a command the person saved
themselves, the page showed what the prompt was about to show. It cost a key each
time, and a page that is always there is no longer read, also when it matters.

## Decision

1. **Enter on an ordinary action inserts it.** Ordinary means saved by the person
   (their own, imported, or a ready-made one they added), read-only or changing,
   and made to be inserted. Values are asked for first. An action made to be copied
   is copied. Enter is never pressed for the person.
2. **A command with something to check is still shown first**, and the page says
   why:
   - it can delete data, needs admin rights or opens a production host. These keep
     their second confirmation;
   - it comes from a provider context or a workspace, so the person did not write
     it;
   - its values were read from a table on the screen, which is terminal output and
     not trusted;
   - a full-screen program is open, which would receive the text as keys. Copying is
     not held back by this.
3. **The action's own page is one key away.** Right arrow, or a click on `›`, opens
   it with the command and everything that can be done with it. `Ctrl/Cmd+E` edits
   and `Ctrl/Cmd+C` copies from the list. Leaving any of them returns to the same
   search and row.
4. **The same checks run.** A direct insert goes through the checks that the button
   on the page goes through, right before the text is delivered: the pane and its
   remote scope, the provider context, workspace trust, the saved action and the
   saved host. Once a command was shown and then changed, it is shown again.

The rule is one pure function, `review_reason` in `automexia-ui-model`, so every way
to use an action gives the same answer.

## Alternatives

- **A setting to skip the page.** Rejected: it leaves the slow way as the default
  and, once on, would skip the page where it protects.
- **Insert everything directly.** Rejected: cloud, workspace and table commands are
  not the person's own words, and the second confirmation for deleting data is a
  promise of the product.
- **Press Enter too.** Rejected: reading the command on the prompt is what makes the
  direct insert safe.

## Consequences

Using an action takes one key less. The page is rarer, so it is more likely to be
read. The saved format, the store and the commands that are produced do not change,
and going back to an older version restores the page for every action.
