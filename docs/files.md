# Files kept by Aptus

Aptus keeps its files next to `aptus.exe` and nowhere else.  It does not use the registry.  On Linux, they are in `~/.config/aptus` if Aptus may not write to its own folder.

## `aptus.toml`

Your settings.  The file is optional.  Aptus creates it when you first change something in the Options window, or choose "Edit as text" there.  The new file lists every setting, commented out.  Aptus reads the file again when you return to its window after saving.

On Linux there is no Options window yet.  "Edit settings" in the Tools menu opens the file, and creates it with every setting explained if there is none.

The Options window only changes the settings that you change there.  Your comments and the rest of the file stay as they are, and the previous version is kept as `aptus.toml.backup`.  Dark mode, condensed text and hidden files are also in that window, but belong to `aptus-state.toml`.

| Section | Contents |
| --- | --- |
| `[programs]` | Paths of programs that Aptus does not find by itself.  Names such as `%LOCALAPPDATA%` can be used.  A path given here is the only place Aptus looks for that program |
| `[menus]` | The items of the `file`, `folder` and `background` menus, in order, with `"-"` for a dividing line.  `version` is the version of the usual items that they were made from: Aptus adds any newer items to older lists, and the Options window updates it |
| `[shell]` | The `program` that runs commands typed in the address box, and its `arguments`, in which `{command}` stands for the command |
| `[icons]` | `overlays = false` turns off the pictures that programs such as TortoiseHg put over icons |
| `[sounds]` | `questions = true` makes a sound with each question, such as before deleting for good |
| `[commands.<name>]` | A command of your own, with its `name`, `program` and `arguments`, and optionally `files`, a list of patterns such as `"Photos*.zip"` for the names of the files it is for.  Add `<name>` to a menu to see it |

Any command of Aptus can be put in a menu, using the names in [`en-GB.lang`](../crates/aptus-core/locales/en-GB.lang) without `command.`.  The submenus are `open-with`, `7-zip`, `view`, `sort-by` and `group-by`.

A misspelt item is left out and the rest of the file is used.  If the file cannot be understood at all, Aptus says so and uses its usual settings.  "Check external commands" in the Tools menu gives the details.

## `aptus-state.toml`

What is remembered between sessions.  Aptus rewrites this file shortly after every change, so edit it only while Aptus is closed.  To start afresh, delete both it and `aptus-state.toml.backup`.

| Section | Contents |
| --- | --- |
| `[layout]` | Window position, tree width, column widths, dark mode, condensed text, and whether hidden files are shown |
| `[session]` | Which tab is active |
| `[bookmarks]` | Your favourites and pinned folders.  To put them in another order, edit this list while Aptus is closed |
| `[[session.tabs]]` | Each tab: its custom name, whether it is locked, whether the tree is shown, and which side is active |
| `[[session.tabs.panes]]` | Each side of a tab: its folder, history, open folders in the tree, sorting, grouping and view |
| `[[session.closed]]` | Up to 20 closed tabs, which "Undo close tab" can bring back |

Locations are ordinary paths, except for `this-pc:`, which is the list of drives, and those on a phone, which start with `phone:`.  Settings missing from the file take their default values, so files from older versions still work.

### Safety

Aptus writes the new contents to `aptus-state.toml.new`, renames the previous file to `aptus-state.toml.backup`, and then renames the new file into place.  If the main file is missing or damaged, Aptus uses the backup.
