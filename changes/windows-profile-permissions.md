Fixed

- On Windows, adding or removing the PowerShell integration no longer turns the
  permissions that your profile file inherits from its folder into permissions of
  the file itself. Before, a later change to the folder's permissions did not reach
  the profile.
