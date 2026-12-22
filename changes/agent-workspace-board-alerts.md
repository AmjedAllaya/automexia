Added

- The agent board now tells you when an approval starts to wait, even when you are looking at another pane: it puts the number of waiting cards in the window title, rings the terminal bell and asks Automexia for a desktop notification that names the agent and the tool, never the command. Each card is announced once, and Automexia still shows the notification only while its window is in the background. Pass `--no-alerts` to the board to turn all three off.
