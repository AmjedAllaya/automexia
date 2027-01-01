Changed

- [Quick Actions](../docs/user-guide/quick-actions.md) with blanks now put quotes only around
  the words that need them in your shell, so the command on your prompt reads as you would
  type it: `kubectl logs web-1 --tail 20` instead of `kubectl 'logs' 'web-1' '--tail' '20'`.
  Previews show a blank as you typed it, `{pod}` instead of `<pod>`.
