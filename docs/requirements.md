# Requirements

Aptus Explorer is intended to be a fast but powerful file explorer.

## Core Aims

- Definitely a compiled application for speed, written in Rust (see [design.md](design.md)).  Native or custom-drawn controls are equally acceptable.

- Windows at the minimum (64-bit Windows 11, with Windows 10 on a best-effort basis); support for Linux is desirable.  Windows builds are preferably cross-compiled via docker on Ubuntu Server.

- Very fast to start after double clicking; very fast to navigate between folders, switch tabs, create new folders/text files or open menus.

- Must not require installation; configuration options to be held in a text-based configuration file next to the executable.

- Multiple tabs, each representing a view of a folder (on the right) and a directory tree on the left.

- Directory tree can be collapsed for a wider view.

- Option to have a single vertical split within a tab, with directory tree, folder view, directory tree, folder view.

- A compact design is preferable so that more is visible on the screen.

- Must be possible to sort by any of several different fields, including name, date modified, type and size at a minimum

- Must be fast to open the right-click menu and must allow customisation of what appears on it (using the Windows old default menu where no customisation has been carried out).

- Which tabs were open (and which folders they pointed to) must be remembered between sessions and, in the event of a crash, the tabs should not be lost (implying that state should be saved more frequently than just when exiting).

- Directory tree must allow collapsing and re-opening; each tab has its own set of open folders, as tabs may be completely unrelated.  Each tab's set is kept when switching tabs and between sessions.

- It must be possible to lock/pin a tab.  In that case, opening another folder from within the pinned tab causes a new tab to be created (this can also be done with a right-click and "open in new tab").  This applies to any navigation: double-click, tree, address bar, Back, Forward or Up.  A pinned tab cannot be closed until it is unlocked.

- It must be possible to add Favourites to a Favourites menu and also to pin certain folders at the top of the directory tree.  It must be possible (as a per-tab toggle-able option) to always keep the pinned folders on screen, even when the rest of the directory tree is scrolled.

- There must be a simple toolbar with a few basic functions, including at a minimum:
    - Back
    - Forward
    - Up
    - New Folder
    - New Text File

- The file view (right-hand side) must always show "details" view by default.  It should be possible to switch into a large icons view, but this must never be done automatically.

- The file view must show the associated icon for each file.

- If a tab cannot access a particular folder (for example, because a network drive is not available); it should, by default, wait for it to become available rather than changing to a new location.  There should be an easy to way to go to the first available folder upwards (for example, if the folder is unavailable because it has been deleted).

- Filenames must always be shown in full (with their extensions).  If the Name column is made too narrow, a name may be shortened, but its extension must stay visible.

- Tablacus Explorer is a good model for the overall application concept (although it looks a little dated).  There are some screenshots of Tablacus in the aptus-samples repository.  Tablacus has some irritating bugs and that is part of the motivation for this project:
    - It crashes frequently
    - It is slow to start
    - It is slow to open the right-click menu
    - It is slow to update and F5 needs to be used a lot
    - It doesn't cope well with network drives being unavailable
    - Clicking on the directory tree sometimes lands you in a different folder to the one clicked (as clicking causes it to collapse folders and then it picks a different target).
    - It has quite a lot of features that I never use: I'd like to keep this simple if possible.
    - Shift-Delete doesn't reliable delete (it tends to send to the Recycle bin like plain Delete)

- Right-click menus for a file must include (but not necessarily in this order):
    - Open (with the associated app) - if possible and not detrimental to speed, make this "Open with <Name of App>"
    - Open With... (and sub-menu showing common options)
    - Edit with Vim
    - Open with Nodus Draw, for the files that it supports, unless it is the associated app (installed either as an application or by a web browser)
    - 7-Zip (and the normal 7-Zip submenu)
    - Copy as path
    - Cut (Ctrl-X)
    - Copy (Ctrl-C)
    - Paste (Ctrl-V)
    - Delete to Recycle Bin
    - Delete
    - Rename (with F2 shortcut)
    - Properties
    - Send to Bluetooth Device
    - Create Shortcut
    - Select left file for Compare etc (from BeyondCompare)
    - "Show more options" (to show the menu in the form that Tablacus does or Windows Explorer does with shift-right-click)

- Right-click menu for a folder must include:
    - New Folder
    - New Text File
    - New Shortcut
    - View (details, large icons)
    - Sort by...
    - Group by...
    - Cmder Here
    - Cygwin Shell Here
    - Terminal Here
    - Powershell Here
    - Hg Workbench
    - Open in Explorer
    - Properties
    - "Show more options" (to show the menu in the form that Tablacus does or Windows Explorer does with shift-right-click)

- Right-click menu for a tab must include:
    - Close tab (Ctrl-W, or middle-click on a tab)
    - Undo close tab (Shift-Ctrl-W)
    - Rename tab (to give it a custom name rather than the folder name)
    - New Tab (Ctrl-T)
    - Refresh (F5) - hopefully this won't be needed very often!
    - Open in Explorer
    - Lock/Unlock

- Where commands are not available (e.g. Cmder is not installed), then they should be omitted but there should be a way (via a function on one of the main menus) to diagnose missing commands.

- Any sans-serif fonts used in the UI must distinguish clearly between 0, O and o and between L, I and 1.

- Dark mode should be optional (off by default)

- When typing paths directly into the address bar, the tab key should behave like a typical Linux fish shell prompt (i.e. the tab key should complete as much text as possible and add the trailing `/` if only one folder matches).

- If typing a command into the address bar, that command should be run in the current folder.

- A status bar at the bottom of the window should show summary information about selected files:
    - How many files there are in the folder (regardless of whether they're selected)
    - How many files are selected
    - Total size of the selected files

## Clarifications agreed after review

- Aptus shows real folders, drives and network shares, This PC and the usual known folders (Desktop, Documents, Downloads and so on).

- Browsing the contents of a connected phone, and copying files to and from it, would be useful.  Browsing inside zip files is not needed, as 7-Zip is used for that.  Other virtual folders open in Windows Explorer.

- Overlays on icons (for example, from TortoiseHg) are helpful but not essential.  They must never delay the display of a folder.

- One window at first.  Starting Aptus again brings the existing window forward, opening a tab if a folder was given.

- Drag and drop must work within Aptus and to and from other programs.

- Copying and moving must show progress and prompt about conflicts, and file operations can be undone with Ctrl-Z where Windows allows it.

- Tab icons show the drive letter.

- A box to filter the current folder should be provided, at a lower priority than the other features here.

- Not planned at present: recursive search, a preview pane, bulk rename and folder size calculation.
