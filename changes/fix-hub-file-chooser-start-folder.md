Changed

- The Connection Hub's "Choose SSH configuration files" dialog now opens in your
  `.ssh` folder when it exists, instead of an arbitrary folder where `.ssh` is
  hidden by most file choosers. The folder is only the dialog's starting point:
  Automexia reads nothing from it, you still choose and review every file, and the dialog
  keeps its normal starting folder on machines with no home or no `.ssh` folder. A
  test covers a missing home, a missing `.ssh`, a file named `.ssh`, and a real
  folder.
