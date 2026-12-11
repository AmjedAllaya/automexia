Added

- Password, passphrase, PIN, verification-code and username prompts
  (`[sudo] password for alice:`, `Enter passphrase for key '…':`,
  `Username for 'https://…':`, the SSH host-key question) are now easy to spot:
  the word they ask for is bold, the account is colored, and a small lock,
  shield or person icon follows the prompt. It works the same in `ssh`,
  containers and WSL because it goes by the prompt's wording.
- What you type at these prompts is never read, recolored, stored or logged by
  this feature. Only the prompt a program printed is looked at, never the answer,
  and the icon is drawn over an empty cell without changing the terminal's text,
  so copying, searching and scrollback are unchanged.
- Add `presentation.structure.icons` (default `true`) to turn the icon off. See
  [Readable output](../docs/user-guide/readable-output.md).
