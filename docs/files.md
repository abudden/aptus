# Files kept by Aptus

Aptus keeps its files next to `aptus.exe` and nowhere else.  It does not use the registry.

## `aptus-state.toml`

What is remembered between sessions.  Aptus rewrites this file shortly after every change, so edit it only while Aptus is closed.  To start afresh, delete both it and `aptus-state.toml.backup`.

| Section | Contents |
| --- | --- |
| `[layout]` | Window position, tree width, column widths, dark mode, and whether hidden files are shown |
| `[session]` | Which tab is active |
| `[[session.tabs]]` | Each tab: its custom name, whether it is locked, whether the tree is shown, and which side is active |
| `[[session.tabs.panes]]` | Each side of a tab: its folder, history, open folders in the tree, sorting, grouping and view |
| `[[session.closed]]` | Up to 20 closed tabs, which "Undo close tab" can bring back |

Locations are ordinary paths, except for `this-pc:`, which is the list of drives.  Settings missing from the file take their default values, so files from older versions still work.

### Safety

Aptus writes the new contents to `aptus-state.toml.new`, renames the previous file to `aptus-state.toml.backup`, and then renames the new file into place.  If the main file is missing or damaged, Aptus uses the backup.
