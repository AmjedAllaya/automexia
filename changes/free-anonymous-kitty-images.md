Fixed

- Images shown with the kitty graphics protocol without an image id are now freed once they are gone from the screen and the scrollback, or their placement is deleted. They could never be shown again, but each pane kept them until its 320 MiB image limit pushed them out.
