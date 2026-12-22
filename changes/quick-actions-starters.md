Added

- # Browse and add ready-made Quick Actions in the app

  **Browse starter actions** in the Quick Actions list opens the reviewed built-in
  packs (Git, Docker, Kubernetes, Helm, OpenShift, Terraform, OpenTofu, AWS, Azure,
  Google Cloud and OpenSSH) inside the app. Open a tool and an action to read the
  exact command, the values it asks for and its risk, then **Add to my Quick
  Actions** saves a copy through the same validated, revision-checked save as the
  editor. Adding never runs the command and does not probe for the tool, so it works
  on a machine without it. An action you already added is marked **Added** and
  cannot be added twice. This was previously only available through
  `automexia packs enable`, which remains.
