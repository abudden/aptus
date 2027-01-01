# Using Aptus

Copy `aptus.exe` to any folder and run it.  Nothing needs installing.  Aptus keeps [two files](files.md) next to itself.

To open a folder in a new tab, give its path on the command line: `aptus.exe H:\folder`.  If Aptus is already running, the existing window comes forward and opens the tab.

## Tabs

- Click `+`, or double-click the empty space beside the tabs, for a new tab showing the current folder.
- Drag a tab to move it.  Middle-click it to close it.
- A **locked** tab has a pin.  It never changes folder: going anywhere from it opens a new tab.  It cannot be closed until it is unlocked.
- Closed tabs can be reopened, in the same place and with the same open folders, even after restarting Aptus.
- When too many tabs are open to fit, they become narrower, and then scroll to keep the active one in view.

## The directory tree

The tree shows your own folders (Desktop, Documents and so on), then This PC.

- Click a folder to go to it.  Click the arrow beside it to look inside without going there.  Double-click to do both.
- Going somewhere opens the folders leading to it and never closes any, so the tree stays as you left it.  Each tab has its own set of open folders.
- Middle-click a folder to open it in a new tab.
- Drag the gap beside the tree to change its width, or press F9 to hide it in this tab.
- With the keyboard, Up and Down move, Right opens, Left closes, and Enter goes to the folder.

## Files

- Click a column heading to sort by it, and again to reverse the order.  Folders always come first, and `file2` comes before `file10`.
- The Name column is as wide as its longest name allows.  You can drag it to another width; double-click its edge to go back.  A name that does not fit is shortened in the middle so that its extension stays visible, and pointing at it shows the full name.
- Start typing a name to jump to it.
- Middle-click a folder to open it in a new tab.
- Hidden files are left out unless "Show hidden files" is ticked in the View menu.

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
| Ctrl+L | Lock or unlock tab |
| Ctrl+Tab, Ctrl+Shift+Tab | Next or previous tab |
| Alt+Left or Backspace | Back |
| Alt+Right | Forward |
| Alt+Up | Up |
| F5 | Refresh |
| F9 | Show or hide the directory tree |
| Alt+D or Ctrl+E | Edit address |
| Enter | Open |
| Ctrl+Enter | Open in new tab |
| Ctrl+A | Select all |
| Ctrl+Shift+C | Copy as path |
| Ctrl+H | Show hidden files |
| Shift+F10 | Show more options (the old Windows menu) |
| Alt, or Alt and a letter | Open the menu bar |

The extra buttons on some mice go back and forward.

## If something goes wrong

Aptus records problems in `aptus-log.txt`, next to itself or in the temporary folder if it cannot write there.  Two options help to investigate:

- `aptus.exe --timings` also records how long things take.
- `aptus.exe --self-test` operates the window by itself for a few seconds, using its own temporary files and settings, and records what passed.  Close Aptus first.
