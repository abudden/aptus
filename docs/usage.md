# Using Aptus

Copy `aptus.exe` to any folder and run it.  Nothing needs installing.  (For Linux, see [Aptus on Linux](linux.md).)  Aptus keeps [its files](files.md) next to itself.

To open a folder in a new tab, give its path on the command line: `aptus.exe H:\folder`.  If Aptus is already running, the existing window comes forward and opens the tab.

## Tabs

- Click `+`, or double-click the empty space beside the tabs, for a new tab showing the current folder.
- Drag a tab to move it.  Middle-click it to close it.
- A **locked** tab has a pin.  It never changes folder: going anywhere from it opens a new tab.  It cannot be closed until it is unlocked.
- Closed tabs can be reopened, in the same place and with the same open folders, even after restarting Aptus.
- When too many tabs are open to fit in one row, they continue on further rows, so their names are never shortened.  If the rows would fill more than half of the window, only those around the active tab are shown.
- A tab's cross appears when the pointer is over it.
- The letter on a tab's icon is its drive.

## The directory tree

The tree shows your own folders (Desktop, Documents and so on), then This PC.

- Click a folder to go to it.  Click the arrow beside it to look inside without going there.  Double-click to do both.
- Going somewhere opens the folders leading to it and never closes any, so the tree stays as you left it.  Each tab has its own set of open folders.
- Middle-click a folder to open it in a new tab.
- Drag the gap beside the tree to change its width, or press F9 to hide it in this tab.
- With the keyboard, Up and Down move, Right opens, Left closes, and Enter goes to the folder.

### Pinned folders

"Pin to top of tree", in the Favourites menu or when right-clicking a folder, puts a link to that folder above the tree, in every tab.  Clicking it goes to the folder.  Pinned folders stay on screen while the tree scrolls, unless you turn off "Keep pinned folders visible" in the View menu for that tab.  If there are too many to fit in half the height, the rest scroll with the tree.

## Favourites

The Favourites menu lists folders in the order you added them.  Ctrl+D adds the current folder, or removes it if it is already there.  Right-clicking a folder offers the same.

## Files

- Click a column heading to sort by it, and again to reverse the order.  Folders always come first, and `file2` comes before `file10`.
- The Name column is as wide as its longest name allows.  You can drag it to another width; double-click its edge to go back.  A name that does not fit is shortened in the middle so that its extension stays visible, and pointing at it shows the full name.
- Start typing a name to jump to it.
- Middle-click a folder to open it in a new tab.
- Hidden files are left out unless "Show hidden files" is ticked in the View menu.

- **Large icons**, in the View menu, shows bigger icons with names below.  Aptus only ever changes the view when you ask.  It applies to one side of one tab until you change it back, and new tabs always start with details.  Files cannot be grouped while shown as icons.

## The address box

Press Alt+D or Ctrl+E to type in it, and Escape to leave it.

- A **path** can use `\` or `/`, and can be relative to the current folder, such as `..\other`.  A path to a document opens it.
- **Tab** completes as much of a name as it can, and adds the separator if only one folder matches.  If there is a choice, the status bar lists the possibilities.  Files are only offered if no folder matches.
- Anything else is run as a **command** in the current folder.  Put `>` first to run a command that has the same name as a file or folder.  Programs with their own windows start directly.  Others run in a `cmd.exe` window, which stays open to show the results.
- `cmd.exe` cannot work in folders starting with `\\server`, so there Aptus explains this instead of running the command.  Another shell can be chosen in the [settings](files.md#aptustoml).

## Pictures over icons

Programs such as TortoiseHg can add small pictures to the icons, for example to show which files have been changed.  They appear shortly after the files, and never delay them.  They are checked again when a folder changes, when you return to Aptus, and when you press F5.  They can be turned off in the [settings](files.md#aptustoml).

## Filtering

Type in the box on the right of the toolbar, or press Ctrl+F first, to show only the names in the current folder that contain that text.  Capital letters make no difference.  Enter or Down moves to the files and keeps the filter.  Escape, or the cross in the box, clears it.  Going to another folder clears it too.

## Two folders side by side

F8 splits the tab, so that each side has its own tree and list.  The path above each side shows where it is.  The highlighted side is the active one: the toolbar, address box, menus and shortcuts all act on it.  Click a side to make it active, or press F6 to change sides.  F8 again keeps only the active side.

## Changing files

- Copy, cut and paste work within Aptus and with other programs.  Files that have been cut are shown faintly until they are pasted.  Paste always goes into the folder being viewed, even if a file or folder is selected.  To paste into a folder in the tree, right-click it.
- Drag files to a folder in the list or tree, to empty space in the list, to a tab, or to another program.  As in Explorer, this moves within a drive and copies between drives.  Hold Ctrl to copy or Shift to move.  Waiting over a tab or a closed tree folder opens it.
- **Delete** sends to the Recycle Bin without asking.  Network and USB drives have no Recycle Bin, so there Aptus warns that the deletion is permanent and asks first.  It also asks before deleting a folder with the Delete key in the tree, or from its menu there.
- **Shift+Delete** always deletes permanently, after asking once.
- **Undo** reverses the last copy, move, rename, new item or deletion to the Recycle Bin, and can be repeated for up to 50 of them.  A copied or new file goes to the Recycle Bin.  Permanent deletions cannot be undone, and closing Aptus forgets what could be.
- New Folder and New Text File, which are the icons with a plus sign on the toolbar, create the item at once and let you type its name.  Press Escape to keep the suggested name.
- Renaming never replaces another file.  Tabs showing a renamed folder follow it.
- Long copies show Windows' own progress window, and carry on if Aptus is closed.

## Phones

A phone connected by USB appears in This PC and in the directory tree, once it is unlocked and set to share files.  Its folders are written like `phone:Pixel\Internal storage\DCIM`, which can also be typed in the address box, or kept as a favourite.

- **Copy** files to and from a phone by dragging, or with Ctrl+C and Ctrl+V.  Files on a phone can be pasted or dropped only in Aptus, not in other programs.
- Files are always copied, never moved, even if they were cut.  A lost connection could otherwise lose them.
- **Delete** always asks first, because phones have no Recycle Bin.
- **Opening** a file opens a copy of it.  Changes to the copy are not sent back, so it is marked as read-only.  The copies are in your temporary folder, in folders with names that start with `aptus-phone-`.

Renaming, creating folders, properties, and the commands for other programs are not available on phones.

If the phone is disconnected or locked, its tabs wait for it to return.

## Right-click menus

There are separate menus for files, for folders (in the list or tree), and for the empty space in a folder.  When a folder is full, right-click to the right of a name to reach the last of these, unless that file is selected.  Escape selects nothing.  Items that do not apply, or whose program is not installed, are left out.  Items that start a program have its icon, including those you add.

- **Open with \<program\>** uses the program that normally opens that type of file.  The **Open with** submenu lists others.
- **Open with Nodus Draw** is for the files that Nodus Draw supports, unless it is already the program that normally opens them.  If it was installed by a web browser rather than as an application, this is only for the types of files that the browser has registered with Windows.
- **7-Zip** offers extracting if every selected file is an archive, and adding to a new archive in any case.
- **Select left side to compare** remembers a file or folder.  Then use **Compare to …** on another, in any tab, to open both in Beyond Compare.  With two items selected, **Compare** does so directly.
- **Cmder, Cygwin shell, Terminal** and **PowerShell here**, and **Hg Workbench**, start in the folder you clicked, or in the current folder if you clicked empty space.  They are also in the Tools menu.
- **Show more options** opens the old Windows menu, for everything selected or for the folder itself.

"Check external commands" in the Tools menu lists where each program was found, or everywhere that was searched.

## Settings

"Options" in the Tools menu opens a window with these pages:

- **General**: dark mode, condensed text, hidden files, pictures over icons, and whether questions make a sound.  They do not unless you ask.
- **Programs**: where Aptus found each program.  Fill in a box to use another copy, or one that Aptus did not find.
- **Menu for files, folders** and **empty space**: what each right-click menu contains, and in what order.  Select an item on the right and choose Add, or double-click it, to put it after the one selected on the left.
- **Your commands**: commands to add to the menus, each with a name, a program and its arguments.  See [below](#your-own-commands).
- **Address box**: the program that runs commands typed there.

Nothing changes until you choose OK.  The settings are kept in [`aptus.toml`](files.md#aptustoml), which you can also edit yourself: "Edit as text" opens it, and changes apply when you return to Aptus.

### Your own commands

"Copy from Windows" lists the commands that you or other programs have added to Windows' own right-click menus in the registry.  Choose one to copy it, and then change the copy as you like.  The original stays as it is.  Entries supplied by extensions, such as those of 7-Zip, are not listed, but are still under "Show more options".

To show a command only for some files, describe their names in "Only for files with these names".  `*` stands for any characters and `?` for one, so `Photos*.zip` means zip files whose names start with "Photos".  Separate several with semicolons.  If several files are selected, all of them must match.

With `{path}` in its arguments, the program is started once for each selected file, and is not offered for more than 15.  With `{paths}` it is started once, with all of them.

## Folders that cannot be opened

If a folder is missing or its drive is unavailable, the tab says why and stays where it is.  Aptus keeps trying, and shows the folder as soon as it can.  "Go to the nearest available folder" goes up to the first folder that can be opened.

## Changes made by other programs

Folders on local disks update almost at once.  Network drives, and drives that can be unplugged, are checked every two seconds, or less often if they are slow.  Everything on screen is also checked when you return to Aptus.

## Keyboard shortcuts

| Keys | Action |
| --- | --- |
| Ctrl+T | New tab |
| Ctrl+W | Close tab |
| Ctrl+Shift+W or Ctrl+Shift+T | Undo close tab |
| Ctrl+Tab, Ctrl+Shift+Tab | Next or previous tab |
| Alt+Left or Backspace | Back |
| Alt+Right | Forward |
| Alt+Up | Up |
| F5 | Refresh |
| F6 | Go to the other side of a split tab |
| F8 | Split the tab, or keep only the active side |
| F9 | Show or hide the directory tree |
| Ctrl+D | Add the current folder to Favourites, or remove it |
| Ctrl+L, Alt+D or Ctrl+E | Edit address |
| Ctrl+F | Filter this folder |
| Tab, in the address box | Complete the name being typed |
| Enter | Open |
| Ctrl+Enter | Open in new tab |
| Ctrl+X, Ctrl+C, Ctrl+V | Cut, copy, paste |
| Delete | Move to the Recycle Bin |
| Shift+Delete | Delete permanently |
| F2 | Rename |
| Ctrl+Z | Undo |
| Ctrl+Shift+N | New folder |
| Ctrl+N | New text file |
| Ctrl+A | Select all |
| Escape | Select nothing |
| Ctrl+Shift+C | Copy as path |
| Ctrl+H | Show hidden files |
| Alt+Enter | Properties |
| Shift+F10 | Show more options (the old Windows menu) |
| F1 | List of keyboard shortcuts |
| Alt, or Alt and a letter | Open the menu bar |

The extra buttons on some mice go back and forward.

## If something goes wrong

Aptus records problems in `aptus-log.txt`, next to itself or in the temporary folder if it cannot write there.  Two options help to investigate:

- `aptus.exe --timings` also records how long things take.
- `aptus.exe --self-test` operates the window by itself for a few seconds, using its own temporary files and settings, and records what passed.  Close Aptus first.
