Added

- # Import and export Quick Actions from the app

  **Import and export** in the Quick Actions list moves your own actions to another
  computer or keeps a backup, without the command line. **Export my actions** asks
  where to save a new file (it suggests one in the terminal's local folder and never
  overwrites) and reports what it left out: built-in and session actions, and actions
  tied to a folder on this computer. **Import actions from a file** shows what is in
  the file and how many actions already exist before anything changes, then imports
  them, or replaces the existing ones only when you choose **Replace and import**. A
  changed, oversized, non-text, linked or malformed file is refused with a one-line
  reason, and an import is refused if your actions changed after the preview. Imported
  actions are saved, never run. The file work runs on the Quick Actions worker, not on
  a terminal thread. `automexia actions import` and `export` are unchanged.
