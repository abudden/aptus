# Design

Status: Rust is agreed with the owner, and the [M0 prototype](prototype.md) has confirmed native controls and the helper process on Windows.  The other choices here are the working design.

## 1. Language and UI toolkit

**Chosen:** Rust, starting with native Win32 controls through Microsoft's `windows` crates.  The owner has no preference between native and custom-drawn controls, so this was decided on speed, stability and access to the Windows shell.

| Option | For | Against |
| --- | --- | --- |
| **Rust with native Win32 controls** (chosen) | Small and quick to start; memory safe; direct access to the shell; keyboard and accessibility support come with the controls | Windows only, so Linux needs a second front end; complete dark mode takes extra work |
| Rust with Slint or egui | One UI for Windows and Linux; easy dark mode | Drag and drop, shell menus, and Explorer-like lists and trees need substantial custom work; more to load at startup |
| Go with Fyne | Simple language; cross-platform | Draws its own controls through OpenGL; shell (COM) programming is awkward; looks least like a Windows program |
| C++ with Win32 or Qt | The most mature route to the Windows shell | Memory errors are easier to introduce, and stability is a main aim |

**What follows:** a Linux version needs its own front end, so everything that can be shared lives in a portable core (section 2).  Two known limitations need care:

- Windows' fast "virtual" list [does not support its built-in grouping](https://learn.microsoft.com/en-us/windows/win32/controls/lvm-enablegroupview).  "Group by" would use our own heading rows.
- Dark mode for these controls [relies partly on undocumented Windows features](https://learn.microsoft.com/en-us/answers/questions/1153309/is-microsoft-plans-to-support-dark-mode-in-its-own), so some parts would need custom drawing.

If the prototype misses the speed targets or either limitation proves unworkable, the first fallback is to draw the affected control ourselves.  The second is to move the front end to Slint, which would also cover Linux.

### The Linux version

**Chosen by the owner:** Qt 6 Widgets, called from Rust through the `cxx` library.  The desktops that matter most are Gnome, Xfce, Cinnamon and MATE.

| Option | For | Against |
| --- | --- | --- |
| **Qt 6 Widgets** (chosen) | Quick lists and trees made for this purpose; drag and drop, clipboard and file types work on every desktop; looks the same on all of them | Written in C++, so a layer of it is needed; its library must be installed |
| GTK 4 | The usual choice for Gnome, with good Rust support | Follows Gnome's ideas of how programs should look, which suit dense lists poorly |
| Slint or egui | No C++ | The same missing parts as in the table above |

**What follows:**

- The C++ part draws the window and reports what the user does.  It decides nothing: `app.rs` keeps all the state and is written in Rust.  Each side checks the other's types when compiling (`bridge.rs`).
- Everything that happens is one `Event`, handled one at a time.  Anything that Qt reports in the meantime waits, so nothing can change halfway through.
- The colours and fonts are those of the Windows version rather than of the desktop, so that Aptus looks the same everywhere.  Icons come from the desktop.  If Qt does not know the desktop's icons, as on Xfce without an extra package, Aptus asks the desktop for the name of its theme.
- The program is built on Debian 12.  It works there and on anything newer, but not on older systems.
- Folders on screen are watched one at a time through Linux's `inotify`, which, unlike on Windows, does not stop anyone renaming them or removing a drive.  Network drives are checked regularly instead, as on Windows.

## 2. Structure

- **`aptus-core`**: tabs, history, locking, tree state, sorting, grouping, path completion, menu definitions, configuration and translations.  It has no Windows code, so its tests run on Linux.
- **`aptus-win`**: the windows, controls and menus, and everything that calls Windows.  It contains as little logic as possible.  All disk access is in its `io` module.
- **`aptus-linux`**: the same for Linux, in Rust (`src`) and C++ (`qt`).
- **File operation mode**: the same executable again, started for each copy, move or deletion (section 5).
- **Helper mode**: the same executable started with a hidden option, so there is still only one file to copy.  Third-party shell extensions are loaded only here.

The first plan had a third crate, `aptus-platform`, with interfaces for the disk and a fake implementation that could simulate slow and failing drives.  Instead, the decisions about such drives are in the core's `listings` module, which is told what happened rather than calling anything.  Tests can therefore play the part of a failing drive directly, without interfaces that would have only one real user.  The Linux front end needed none either.

Aptus and its helper exchange single lines of text through the helper's standard input and output.  Named pipes and COM were the alternatives, but plain pipes need no names or registration, and close by themselves if either side ends, so a failure is noticed immediately.  The helper ends itself on any fault, and is replaced if it takes more than 10 seconds to show a menu.

## 3. Locations

**Chosen:** a tab points to a *location*, which is either a file system path or a folder on a connected device such as a phone.

**Alternatives:** using plain paths everywhere is simpler, but phones normally have no drive letter or path, and adding them later would affect tabs, history, the tree and saved state.  Using Windows' general virtual folder system everywhere would support everything Explorer does, but brings back the slowness and crashes Aptus is meant to avoid.

**What follows:**

- Everything outside the `location` module treats a location as opaque.  "This PC", the list of drives, is another location without a path.
- Phones are accessed through a process of their own, because device drivers can be slow or hang.  Sharing the helper used for menus would mean that a slow phone could hold up a menu.  If the process does not answer within 60 seconds, it is replaced.
- Places on a phone are identified by the names that people see, starting with that of the phone.  Windows' own identifiers are long, meaningless, and can change when the phone is connected again.  If a folder on a phone holds two items of the same name, neither can be used, rather than risk using the wrong one.
- Windows' own file operations copy and delete, showing their usual progress.  Moving is not offered, as a lost connection could lose files.
- Items on a phone have no form that Aptus can give to other programs, so they can be dropped or pasted only in Aptus.
- A disconnected phone behaves like an unavailable network drive: the tab waits for it.
- Opening a file on a phone first copies it to a temporary folder.  Edits to that copy are not sent back, and Aptus must say so.
- Commands that need a real path (terminals, Vim, 7-Zip, Beyond Compare, Copy as path) are omitted on phones.

- File system paths are converted to the standard Windows form (`H:\folder`) as soon as they are typed or given on the command line, because some Windows functions refuse other spellings.  This refines the address bar behaviour in section 6: `/` is accepted, but the path is shown with `\` once the folder opens.

### Paths on Linux

**Chosen:** the core holds the rules of both systems as ordinary values (`System`), and a path tells which rules it follows: in the standard form, those of Linux start with `/` and those of Windows never do.

**Alternatives:** compiling the core differently for each system would be shorter, but then the tests could only check the system they run on.  Two types of path would make every list, history and saved file deal with both.

**What follows:**

- On Linux, capital letters matter when comparing paths, and `\` and `:` are ordinary letters in names.
- Linux allows names that are not valid text, such as those from an old zip file.  `linux_path` replaces each byte that is not text by a letter that Unicode never assigns, which can be reversed exactly, so such files can still be opened and renamed.
- A path on Linux does not show which drive it is on, so the front end has to look at what is mounted where.
- Commands that depend on Windows, such as "Cmder here", are left out of the menus on Linux (`Command::exists_on`).  Words that differ, such as "wastebasket", are in the same language file, under keys starting with `linux.`.

## 4. Directory tree state

**Chosen:** each tab has its own set of expanded folders, saved between sessions.  In a split tab, each side has its own set.

**Alternative:** one set shared by all tabs, rejected by the owner because unrelated tabs would make the tree too long.

**What follows:**

- A new tab starts with only the folders leading to its location expanded.
- Undo close tab restores the tab's expanded folders.
- Pinned folders and Favourites are shared by all tabs; only the option to keep pinned folders on screen is per tab.
- The tree's rows are worked out from the set of open folders and the listings read so far.  Navigation can only add to that set, so it can never collapse a folder.
- The tree is a virtual list control showing rows worked out by Aptus, not Windows' tree control.  Windows' control keeps its own copy of what is open and can collapse, scroll or reselect by itself, which is how clicks end up on the wrong folder.
- Hidden folders appear only if hidden files are shown, or if they lead to the current folder.
- A folder listed twice, such as Documents, which is also inside This PC, opens and closes in both places.
- Tabs share cached folder listings, so separate trees do not mean reading the disk repeatedly.

## 5. Responsiveness and stability

| Problem | Approach |
| --- | --- |
| Crashes | Third-party extensions run only in the helper process.  If it crashes or hangs, Aptus restarts it and the window is unaffected |
| Slow to start | Show the window first, load only the visible tab, and load icons, overlays and the helper afterwards |
| Slow right-click menu | Our menus are built from the configuration and cached registry lookups, with no extensions loaded.  "Show more options" asks the helper, so only that waits |
| Needs F5 | Watch for changes, and check regularly where that is unreliable (see below) |
| Unavailable network drives | All disk access happens on background threads, kept separate for each drive or share, so one dead server cannot block other tabs.  Late results for a folder you have left are discarded |
| Tree click opens the wrong folder | The target folder is fixed when the mouse button goes down.  Navigating never collapses folders or moves the tree under the pointer |
| Unreliable Shift-Delete | Recycle and permanent delete are separate commands with explicit settings; neither checks the Shift key later |

Tabs are saved shortly after each change, by writing a new file and swapping it into place, with the previous copy kept (see [files.md](files.md)).  A crash should lose at most about a second of changes.

Overlays are requested from a separate process after a folder is displayed and drawn when they arrive.  They are optional: if they compromise speed or stability, they are dropped.

### Noticing changes

**Chosen:** one watch on the top of each local disk, reporting changes in the folders on screen.  Removable and network drives are not watched, but checked at least every two seconds, spending no more than about a fiftieth of the time doing so.

**Alternatives:** watching each open folder separately needs less filtering, but an open handle on a folder stops other programs renaming the folders above it, and prevents a USB drive being ejected.  Relying on the Windows shell's own notifications is simplest, but they are known to be missed.

**What follows:**

- Windows can [drop details when many changes arrive at once](https://learn.microsoft.com/windows/win32/api/winbase/nf-winbase-readdirectorychangesw).  Aptus then reads every visible folder again.
- Changes are collected for a tenth of a second, so a program writing many files does not cause many updates.
- Tabs that are not visible are not updated, but are read again when they are shown.
- A folder that could not be opened is tried again after twice as long as the last attempt took, and at least every minute.
- Only one failed tree folder is tried on each drive at a time, so that a dead server is not kept busy.

### Changing files

**Chosen:** each copy, move or deletion runs in a short-lived process of its own (the same executable with a hidden option), which uses Windows' standard file operations and so shows Windows' usual progress, conflict and permission windows.

**Alternatives:** running them on a thread of the main window's process is simpler, but Windows can load other vendors' extensions to handle them, and a crash there would take Aptus with it.  Writing our own copying code would give full control, but would need its own progress and conflict windows, and is easy to get wrong.

**What follows:**

- The request says explicitly whether to recycle or to delete permanently.  Once chosen, nothing looks at the Shift key again.
- A request that arrives incomplete is refused, so a failure cannot cause only part of a list to be acted on.
- The process reports the new path of each item, including its place in the Recycle Bin.  Undo moves items back to exactly where they were.
- Copies continue if Aptus is closed or fails, but can then no longer be undone.
- Renaming and creating single items need no windows, so they are done directly on a background thread.  Neither can replace an existing file.
- When files are moved into Aptus by dragging, Aptus moves them itself and tells the other program that nothing is left to do, so that program cannot delete the originals.
- Aptus's Undo is separate from Explorer's.

### Changing files on Linux

**Chosen:** Aptus does the work itself, on a thread for each operation (`change.rs`).

**Alternatives:** Linux has no part of the system that does this for every program, as Windows does.  Each desktop has a library of its own, which would bring in much of that desktop.  Running the `cp`, `mv` and `gio` programs would be simple, but they cannot ask questions or report progress properly, and their errors are only text for people.

**What follows:**

- Nothing is replaced unless the user has just agreed.  Linux is asked to refuse otherwise, so there is no moment at which a new file could be lost.
- Each file is copied under a temporary name (`.aptus-….part`) and renamed when it is complete.
- Moving to another drive copies everything first.  Then it deletes only the files that were copied, and only if they have not changed since.  If anything went wrong, all the originals stay.
- Links are copied and deleted as links.  What they lead to is never touched.
- A folder with another drive connected inside it cannot be moved or deleted.
- After one folder was put into another of the same name, Undo takes out only what was added.  A copy that replaced a file cannot be undone, as that would leave neither.
- The wastebasket follows [freedesktop.org's specification](https://specifications.freedesktop.org/trash-spec/latest/), so other programs can restore files from it too.
- Closing the window during an operation only hides it, and Aptus ends when the operation does.

### Other programs on Linux

**Chosen:** Aptus reads the desktop entries and lists of preferred programs itself (`linux_apps.rs`), by the two standards that every desktop follows.  Files are opened normally with `xdg-open`, which asks the desktop.

**Alternatives:** The libraries of GNOME or KDE would answer the same questions, but each brings in much of its desktop.

**What follows:**

- The same entries find web applications, such as Nodus Draw installed from a browser.
- The entries are read on a background thread when Aptus starts, and again on returning to its window if any of the folders have changed.
- Each terminal has its own way of being told what to run, so `linux_programs.rs` knows the common ones.  Others are given `-e`, which most understand.
- `aptus.toml` has the same form on both systems, but a different example, with Linux's paths and without the items that Linux lacks.

### Speed targets

These are starting points, to be revised after the prototype and measured on the owner's PC.

| Action | Target |
| --- | --- |
| Start to a usable window with tabs restored | 300 ms, or 150 ms if recently run |
| Open a local folder of 1,000 files | 50 ms |
| Open a local folder of 10,000 files | 200 ms |
| Switch tabs | 16 ms (one frame) |
| Open the right-click menu | 50 ms |
| Longest UI freeze with a network drive unavailable | 50 ms |

## 6. Interpretation of the requirements

These were proposed in the requirements review and stand unless the owner objects.

| Requirement | Issue | Proposed interpretation |
| --- | --- | --- |
| Right-click menu "for a folder" | The list (New Folder, View, Sort by) fits the empty background of a folder.  Right-clicking a folder *item* also needs Open, Open in new tab, Cut, Copy, Rename and Delete | Three separate menus: file, folder item, and folder background.  Tree folders use the folder item menu |
| Old Windows menu "where no customisation has been carried out" | Conflicts with the specified menus and with opening quickly, since building the old menu loads every extension | The menus listed in the requirements are the default.  The old menu is always available through "Show more options" |
| Paste on a file | Unclear destination | Pastes into the folder being viewed |
| Delete to Recycle Bin | Network drives normally have no Recycle Bin, so files are deleted permanently.  This matters for the owner's `H:` drive | Ask for confirmation whenever a plain Delete would be permanent |
| Shift-Delete | Tablacus sometimes recycles instead | Always permanent, with one confirmation, and covered by an automated test |
| Address bar: path or command | Text could be either | An existing path wins; otherwise run it as a command.  Prefixing with `>` forces a command |
| Commands in the address bar | Shell not specified, and `cmd.exe` cannot use a `\\server\share` path as its current folder | Configurable shell, `cmd.exe` by default.  Warn on `\\server` paths instead of running in the wrong folder |
| Tab key adds a trailing `/` | Windows uses `\` | Accept both when typing; insert `\` unless the path already uses `/` |
| Wait for an unavailable folder | "Unavailable" and "deleted" need different handling | Show the reason in the tab with "Go to nearest available folder" and "Retry" buttons.  Load automatically when it returns.  Never change the tab's location unasked |
| Undo close tab is Shift-Ctrl-W | Browsers use Ctrl-Shift-T | Support both |
| Configuration next to the executable | Tab state changes constantly, and the folder may be read-only | Two files: `aptus.toml` for settings you edit and `aptus-state.toml` for tabs and tree state.  If the folder is read-only, say so clearly and carry on without saving |
| Split view | Unclear which side the toolbar and address bar act on | They act on the active side, which is visibly highlighted |
| Distinguishable 0/O/o and l/I/1 | Segoe UI, the Windows default, has near-identical `I` and `l`.  Menus drawn by Windows use the system font | Bundle an openly licensed font (Atkinson Hyperlegible, in two widths) and draw our own menus with it.  "Show more options" and Windows dialogues keep the system font |
| Edit with Vim, Cmder, Cygwin and so on | Install locations vary | Built-in detection that can be overridden in `aptus.toml`.  A "Check external commands" window lists what was found, what was not, and where it looked |

## 7. Menu items needing care

- **7-Zip:** rebuild the usual submenu ourselves and run 7-Zip's own program.
- **Beyond Compare:** remember the left file in Aptus, then start Beyond Compare with both files.  A left file chosen in Explorer would not be shared with Aptus.
- **Send to Bluetooth Device:** use Windows' own "Send to" entry.  This needs checking on a real PC with Bluetooth.
- **Open with \<Name of App\>:** a cached registry lookup, so it should not slow the menu.

### Menus as lists of names

**Chosen:** each right-click menu is a list of item names.  The usual menus are written in the same form as those in `aptus.toml`, so customising is editing a list, and the usual lists can be copied from the example file.

**Alternative:** settings that hide or add single items need less typing for small changes, but cannot change the order, and it is harder to tell what the result will be.  The cost of whole lists is that items added to Aptus later would not appear in a customised menu.  So `version` in `[menus]` says which items existed when the lists were made, and newer ones are added when the file is read (`NEWCOMERS` in `menu`).  Once the Options window has written a menu, the version is current, and an item that the user has removed stays away.

### Other programs

- Vim is often installed in an unusual folder, so it is also found through whatever it has registered: its "Edit with Vim" extension, its entry in "Open with", a command on the menu of all files, or being the program that opens text files.
- Cmder has no installer, and only sets `CMDER_ROOT` for programs started from its own window.  Relying on that variable made "Cmder here" come and go with the way that Aptus was started.  It is therefore also found through its own command for folders, a shortcut in the Start menu, on the desktop or on the taskbar, or its folder in the first two levels of folders on the system's drive.
- Nodus Draw can be a desktop application or a web application.  The desktop one is found like other programs, and is given any file that it supports (`nodus_draw` in the core has the list, from its source code).  A web application has no fixed place, and its browser only accepts the types in its manifest, so Aptus looks for its name among the programs that Windows lists for the file, and has Windows start it.  The desktop one is preferred if both are installed, as it supports more types.  Either one is recognised as the usual program by its name.
- Windows sends a message when a type of file is given to another program.  Aptus then forgets the icons, type names and "Open with" lists that it has collected, and asks again.
- Programs are found by reading the registry and looking in the usual folders, on a background thread after starting and whenever `aptus.toml` changes.  Menus only use the results.  The rules are in the core (`programs`), and are tested against imaginary computers.
- The programs that open each type of file are looked up when a folder containing that type is first shown.  If a menu is opened sooner, it just says "Open".
- Files are always passed to other programs as full paths and as separate arguments, never through a command interpreter, so unusual names cannot be mistaken for options or commands.
- 7-Zip gets very long selections through a temporary list file, because Windows limits the length of a command line.
- Properties, "Open with" and "Show more options" can load other vendors' extensions, so they run in the helper.

### Pictures in menus and on the toolbar

**Chosen:** every picture comes from Windows or from the user's own programs, when Aptus runs.  A program's item has the icon of its file, and "New Folder" and "New Text File" have the icons of a folder and of a text file, with a plus sign drawn on top.  So the latter shows Vim's own icon if Vim opens text files.  Nothing has to be copied from other programs, and the pictures match what is installed.

**What follows:**

- Icons are read in the background, after the programs are found and when the types of file in a folder are looked up.  A menu never waits for one.
- Programs from the Windows Store need care.  Windows Terminal is started through a link that has no icon, so the icon is read from the file behind it.  Others have a name instead of a path, which Windows can also give an icon for.
- The buttons on the toolbar have no labels, which leaves more room for the address.  Their names and shortcuts appear when the pointer rests on them.

### The icon of Aptus

**Chosen:** a folder with a directory tree that forms a letter A.  It is teal because Explorer's is yellow.  `icon/aptus.svg` is the original, and `icon/aptus.ico` holds it at the sizes that Windows uses.

### Version numbers

**Chosen:** the build script of the front end asks Git for the version, so that it is always right without anyone maintaining it, and every copy can be traced to its source code.  Cargo runs it again after a commit, a new tag or a change to the code.

**Alternative:** a shell script whose result is passed to the build.  That would need bash when building on Windows without Docker, and another way for the container to receive it.

### The Options window

**Chosen:** one window with a list of pages, made of ordinary Windows controls so that the keyboard and screen readers work as usual.  It changes a draft, which takes effect only with OK.  The main window waits meanwhile, so that nothing changes behind the draft.

**What follows:**

- `aptus.toml` belongs to the user, who may have arranged it and added comments.  So only the differences between the draft and the settings as they were are applied to its text, by the `toml_edit` library (`settings_edit` in the core).
- A menu that has its usual items is not written down, so that it gains any that a later version adds.  One that the user has arranged gains them too: see [Menus as lists of names](#menus-as-lists-of-names).
- Windows cannot draw the names of tick boxes in dark mode, so Aptus draws those.
- "Browse" shows Windows' own window for choosing a file, which loads other vendors' extensions.  It therefore runs in a process of its own, like the other parts that do so.

**Alternatives:** applying each change at once needs no OK button, but gives no way back from an experiment with the menus.  Editing only the text file, as before, is still possible.

### The user's own commands

**Chosen:** a command can have patterns for the names of its files, and is left out of the menu unless every selected file matches.  Commands already in Windows' menus can be copied from the registry, once, and then belong to Aptus.

**What follows:**

- Windows starts a program once for each file when its command contains `%1`, so Aptus does the same for `{path}`, with the same limit of 15 files.
- Windows' command interpreter has its own rules for quotation marks, and acts on symbols such as `&` in names.  A command that uses it is therefore put together separately, with every path between quotation marks.
- Only commands written in the registry can be copied.  Those of extensions would need the extensions to be loaded.

**Alternative:** showing everything from the registry in Aptus' menus at all times.  The menus would then fill up with entries that other programs add, which is what a menu of one's own avoids.

### Questions and sounds

**Chosen:** questions use a task dialogue with an icon that Aptus supplies, and `MessageBeep` only if sounds are wanted.  A message box with a warning icon always makes a sound.  Without the icon it would be silent, but would no longer look like a warning.

### Right-clicking in a full folder

**Chosen:** right-clicking to the right of a name acts on the folder, unless that file is selected.  Otherwise a folder that fills its list would have nowhere to click.  Left-clicking anywhere on a row still selects the file, which is an easy target.  The alternative was to select only when a name is clicked, which would make selecting harder.

## 8. Building and testing

- `docker compose` cross-compiles the Windows executable, using the MinGW ("GNU") target, which needs no Microsoft SDK download.  The alternative, the MSVC target, is closer to Microsoft's own tools and remains available if a problem appears.  See [building.md](building.md).
- Core tests run on Linux, and a basic UI test runs under Wine.  Real shell extensions, phones, Bluetooth and network behaviour need a short checklist run on a Windows PC for each milestone.
- The executable is unsigned, so Windows SmartScreen may warn when it is first run after being downloaded.

## 9. Main window layout

**Chosen by the owner:** the classic layout.  From top to bottom:

1. The ordinary Windows title bar.
2. A menu bar: File, Edit, View, Favourites, Tools and Help.
3. A toolbar with Back, Forward, Up, New Folder and New Text File buttons, the address bar and the filter box.
4. The tabs, each showing its drive letter on its icon, and a pin if locked.  They use as many rows as they need.
5. The directory tree, with pinned folders in a separate area at the top, and the file list.  In a split tab, each side has its own tree, list and path heading, and the active side is highlighted.
6. The status bar.

**Alternative:** a compact layout with the tabs in the title bar and the menus behind a single button.  It leaves room for about two more rows of files, but Aptus would have to draw its own title bar.

**What follows:** Windows has no documented way to make a menu bar dark, so Aptus will draw the menu bar itself, as it already does for its right-click menu.  That also lets it use the bundled font.

### Drawing and commands

The menu bar, toolbar, tabs and status bar are drawn by one module (`chrome`) onto the main window, so that they share the bundled font and colours.  The file list and address box are Windows controls.

Every action is a `Command` in the core, with an identifier and default shortcuts.  Menus, buttons, shortcuts and the self-test all run the same commands.

A new tab shows the same folder as the current one, on the grounds that the next folder is often nearby.  This PC was the alternative.

### Tabs and the width of text

**Chosen:** tabs are as wide as their names, and continue on further rows when the first is full.  The rows never change places, so choosing a tab moves nothing.  Shortening the names, as web browsers do, makes folders hard to tell apart.

Each tab is kept narrow: the drive letter is drawn on the folder icon, and the cross for closing it covers the end of the name while the pointer is there, so it needs no space of its own.  The rules for the rows are in the core (`tab_rows`).

**Chosen:** a condensed version of the bundled font, with a choice in the View menu.  Atkinson Hyperlegible has no condensed version, so `scripts/condense-fonts.py` makes one, by reducing the width of every letter to 88%.  The font's licence allows this.

**Alternatives:** IBM Plex Sans Condensed is about 8% narrower than the original instead of 12%, and has no mark in its zero, so 0 and O look alike.  Windows can narrow a font by itself, but only by whole pixels, which on an ordinary screen is a choice between 83% and 100%.

### The address box

- Typed text is looked up in the background.  If a full path takes longer than 0.4 seconds, the tab goes there anyway and shows that it is waiting, as for any slow drive.  A full path that does not exist is treated in the same way, not as a command.
- Commands run with `cmd.exe /k`, which leaves its window open.  The alternative, `/c`, would close the window before any results could be read.  Programs that have their own windows are recognised first and started directly, so they leave no empty console behind.
- Tab lists several matches in the status bar.  A pop-up list was the alternative, but needs more keys and covers the files.

### The filter box

The filter belongs to one side of a tab and only applies to the folder being viewed, so files never seem to be missing somewhere else later.  While it is in use its box is outlined, and the status bar mentions it.

### Pictures over icons

**Chosen:** a process of its own loads the extensions that supply them, asks each about the files on screen, and tells Aptus which picture to draw.  Aptus draws it over the icon.

**Alternatives:** Windows can do all of this in one call, but would load the extensions into Aptus itself, where one of them could crash or delay it.  Sharing the helper used for menus would mean that a slow extension could hold up a menu.

**What follows:**

- Files are drawn at once, and again when the answer arrives.
- Only files on screen are asked about, up to 100 at a time.
- If the process fails three times, Aptus carries on without the pictures.
- If no program on the computer supplies any, the process ends at once.
- Explorer uses only the first 15 or so extensions on a computer.  Aptus asks all of them, in order of their priority.

### Favourites and pinned folders

- Both lists are the same in every tab, and are saved in `aptus-state.toml`, because they are changed from menus.  `aptus.toml` only holds what the user has decided, in the Options window or as text.
- Pinned folders are links that cannot be opened in place, as the same folder is also in the tree below.  Opening them in place would let the pinned area grow without limit.
- They are drawn by `chrome` while they stay on screen, and are otherwise ordinary rows of the tree.
- Both lists follow a folder that is renamed in Aptus.

### Views and split tabs

- The view belongs to one side of a tab, like its sorting, and is kept when going to another folder.  The alternative was to return to details in every new folder.  That was rejected because the change would itself be automatic.
- Large icons are the icons that Windows supplies for each type of file, not pictures of the contents.  Reading the contents would be slow on network drives.
- Splitting a tab shows the same folder on both sides, with a copy of the tree.  The new side starts with no history.
- The two trees share one width.

## 10. Milestones

Each is one or more pull requests, linked to an issue.

| Milestone | Contents | Finished when |
| --- | --- | --- |
| **M0 Prototype** | Docker build; list with 100,000 rows, headings, bundled font and dark mode; helper process showing the old menu; timing log | You have run it, and the stack and speed targets are confirmed |
| **M1 Browsing** | Tabs, tree, details view, sorting, icons, address bar, Back/Forward/Up, saved state, live updates, unavailable drives | You can browse all day without F5 |
| **M2 File operations** | Copy, move, delete, rename, New Folder, New Text File, drag and drop, Undo, status bar | It can replace Tablacus for basic use |
| **M3 Menus** | All right-click menus, customisation, "Show more options", external command check | The menu requirements are complete |
| **M4 Refinement** | Split view, locked and renamed tabs, Favourites, pinned folders, large icons, grouping, path completion, address bar commands, dark mode, then phone browsing, overlays and the filter box | All the requirements are met |
| **M5 Linux** | Tabs, tree, details view, saved state, file operations with the wastebasket and Undo, and the main menu items for other programs, using Qt 6 | It can be used daily on Linux |

M0 to M4 are complete.  M5 is written, but has yet to be tried on a real desktop.
