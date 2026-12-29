## Decisions

1. **Clutter:** one header icon in Files, Content and Git panes, always in the same spot, right of the zoom button (its left side is kept free for the percentage), muted like its neighbours and left out of minimal headers. Find Files is a window without a pane header, so its button stays on the row. Git folder rows cannot be selected; they keep Show in Files in their right-click menu.
2. **The tree lists folders only.** For a file, its folder is the tree's current node and the file is selected in the list.
3. **Files pane:** the selection is kept; only the tree and the list scroll.
4. **Content pane:** a shown folder is opened itself, so the button never moves the Files pane up to the parent. For several files the first one is shown. A selected thumbnail goes before the folder; each pane keeps its own, because `Session::grid_selection` holds only one grid.
5. **Which pane:** the Files pane focused last. An SFTP, SMB or Network pane gives way to a pane that suits the location better, when there is one.
6. **Known limit:** a hidden file is not selected while hidden files are off; its folder still opens.
