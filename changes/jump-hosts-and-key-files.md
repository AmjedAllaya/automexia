Added

- Saved servers keep their jump hosts and key file. Paste the command your cloud console shows
  (`ssh -i key.pem ec2-user@...`) into the SSH picker, the connection form or `amx connect add`, and
  reach a server behind a bastion by its saved name: `amx connect add app -J bastion
  deploy@app.example.com`. Only the path of a key is saved, never the key. The form
  also shows its hints and refusals in small windows now. See
  [Jump hosts and key files](../docs/user-guide/connection-hub-and-ssh.md#jump-hosts-and-key-files).
