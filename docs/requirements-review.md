# Requirements review and suggested approach

Status: **proposal, awaiting the owner's decisions**.  This reviews [requirements.md](requirements.md) and the Tablacus screenshots in the aptus-samples repository.  Once the approach is agreed, the decisions move into `docs/design.md`, the clarifications are folded into `requirements.md`, and this file can be deleted.

## 1. Summary

- **The requirements are achievable** and mostly consistent.  Three things will determine whether Aptus is better than Tablacus: never waiting for a disk or network on the UI thread, never loading other vendors' shell extensions into the main process, and identifying folders by path rather than by position on screen.
- **Suggested stack:** Rust, using native Win32 controls through Microsoft's `windows` crates, cross-compiled in Docker.
- **Linux:** keep the core portable from the start, but write a Linux front end only after the Windows version is in daily use.
- **First step:** a small prototype to run on your PC, to measure speed and test the riskiest assumptions before building features.
- **Section 2 has seven questions** that need your answer.  Section 3 lists smaller assumptions that stand unless you object.

## 2. Questions for the owner

### Q1. Real folders only, or everything Explorer can show?

Tablacus shows virtual items such as Home, Gallery, This PC and the MEGA entry.  Supporting arbitrary virtual folders (phones, the inside of zip files, control panels) means reading them through shell extensions, which is a major source of slowness and crashes.

**Recommendation:** support drives, network shares and real folders, plus This PC and the usual known folders (Desktop, Documents, Downloads and so on).  Anything else opens in Windows Explorer.

### Q2. Are the sync and version-control overlays needed?

The screenshots show green ticks on files and folders, apparently from TortoiseHg, MEGA or Insync.  The requirements only mention the associated icon.  Overlays also come from shell extensions.

**Recommendation:** include them, but load them in the helper process (section 4.3) and draw them when they arrive, so a slow extension delays only its own ticks.

### Q3. Is the directory tree shared, or separate for each tab?

"Which folders were opened and closed should be maintained between tabs" could mean that all tabs share one set of expanded folders, or that each tab remembers its own.

**Recommendation:** one shared set, saved between sessions.  Each tab (and each side of a split) keeps its own selection and scroll position.

### Q4. What exactly does locking a tab prevent?

**Recommendation:** any navigation from a locked tab (double-click, tree, address bar, Back, Up) opens a new tab.  A locked tab also ignores Ctrl-W and middle-click until it is unlocked.  The second part is not in the requirements.

### Q5. Does "filenames must always be shown in full" also rule out truncation?

Showing every extension is straightforward.  A name longer than its column is a separate problem.

**Recommendation:** always show extensions, including `.lnk` and `.url`, which Explorer hides.  Size the Name column to the longest name by default.  If you make the column narrower, shorten the name in the middle so the extension stays visible, with the full name in a tooltip.

### Q6. Which Windows versions, and can more than one window be open?

The screenshots appear to be Windows 11.

**Recommendation:** 64-bit Windows 11, with Windows 10 on a best-effort basis.  One process with one window at first; starting Aptus again brings that window forward and opens a tab if a folder was given.  This also avoids two copies overwriting each other's saved tabs.

### Q7. Which of these unlisted features do you rely on?

| Feature | Recommendation |
| --- | --- |
| Drag and drop, within Aptus and to or from other programs | Include early; essential in daily use |
| Copy/move progress, conflict prompts and Undo (Ctrl-Z) | Include, using the standard Windows dialogues |
| Up button | Include; Tablacus has one |
| Filter box for the current folder | Include; Tablacus has one and it is cheap |
| Drive letter on tab icons (C, D, H in the screenshots) | Include |
| Recursive search | Leave out at first |
| Preview pane, bulk rename, folder size calculation | Leave out |

## 3. Ambiguities, with proposed interpretations

| Requirement | Issue | Proposed interpretation |
| --- | --- | --- |
| Right-click menu "for a folder" | The list (New Folder, View, Sort by) fits the empty background of a folder.  Right-clicking a folder *item* also needs Open, Open in new tab, Cut, Copy, Rename and Delete | Three separate menus: file, folder item, and folder background.  Tree folders use the folder item menu |
| Old Windows menu "where no customisation has been carried out" | Conflicts with the specified menus and with opening quickly, since building the old menu loads every extension | The menus listed in the requirements are the default.  The old menu is always available through "Show more options" |
| Paste on a file | Unclear destination | Pastes into the folder being viewed |
| Delete to Recycle Bin | Network drives normally have no Recycle Bin, so files are deleted permanently.  This matters for your `H:` drive | Ask for confirmation whenever a plain Delete would be permanent |
| Shift-Delete | Tablacus sometimes recycles instead | Always permanent, with one confirmation, and covered by an automated test |
| Address bar: path or command | Text could be either | An existing path wins; otherwise run it as a command.  Prefixing with `>` forces a command |
| Commands in the address bar | Shell not specified, and `cmd.exe` cannot use a `\\server\share` path as its current folder | Configurable shell, `cmd.exe` by default.  Warn on `\\server` paths instead of running in the wrong folder |
| Tab key adds a trailing `/` | Windows uses `\` | Accept both when typing; insert `\` unless the path already uses `/` |
| Wait for an unavailable folder | "Unavailable" and "deleted" need different handling | Show the reason in the tab with "Go to nearest available folder" and "Retry" buttons.  Load automatically when it returns.  Never change the tab's location unasked |
| Undo close tab is Shift-Ctrl-W | Browsers use Ctrl-Shift-T | Support both |
| Configuration next to the executable | Tab state changes constantly, and the folder may be read-only | Two files: `aptus.toml` for settings you edit and `aptus-state.toml` for tabs and tree state.  If the folder is read-only, say so clearly and carry on without saving |
| Split view | Unclear which side the toolbar and address bar act on | They act on the active side, which is visibly highlighted |
| Distinguishable 0/O/o and l/I/1 | Segoe UI, the Windows default, has near-identical `I` and `l`.  Menus drawn by Windows use the system font | Bundle an openly licensed font (candidate: Atkinson Hyperlegible) and draw our own menus with it.  "Show more options" and Windows dialogues keep the system font |
| Edit with Vim, Cmder, Cygwin and so on | Install locations vary | Built-in detection that can be overridden in `aptus.toml`.  A "Check external commands" window lists what was found, what was not, and where it looked |

### Proposed speed targets

"Very fast" needs numbers to be testable.  These are starting points, to be revised after the prototype and measured on your PC:

| Action | Target |
| --- | --- |
| Start to a usable window with tabs restored | 300 ms, or 150 ms if recently run |
| Open a local folder of 1,000 files | 50 ms |
| Open a local folder of 10,000 files | 200 ms |
| Switch tabs | 16 ms (one frame) |
| Open the right-click menu | 50 ms |
| Longest UI freeze with a network drive unavailable | 50 ms |

## 4. Suggested approach

### 4.1 Language and UI toolkit

| Option | For | Against |
| --- | --- | --- |
| **Rust with native Win32 controls** (recommended) | Small and quick to start; memory safe; direct access to the shell; keyboard and accessibility support come with the controls | Windows only, so Linux needs a second front end; complete dark mode takes extra work |
| Rust with Slint or egui | One UI for Windows and Linux; easy dark mode | Drag and drop, shell menus, and Explorer-like lists and trees need substantial custom work; more to load at startup |
| Go with Fyne | Simple language; cross-platform | Draws its own controls through OpenGL; shell (COM) programming is awkward; looks least like a Windows program |
| C++ with Win32 or Qt | The most mature route to the Windows shell | Memory errors are easier to introduce, and stability is a main aim |

The recommendation puts Windows speed and shell integration ahead of sharing a UI with Linux, because Windows is the minimum and Linux is "desirable".  If Linux matters as much to you, Slint deserves a second prototype.

Two known limitations will shape the design:

- Windows' fast "virtual" list [does not support its built-in grouping](https://learn.microsoft.com/en-us/windows/win32/controls/lvm-enablegroupview).  "Group by" would use our own heading rows.
- Dark mode for these controls [relies partly on undocumented Windows features](https://learn.microsoft.com/en-us/answers/questions/1153309/is-microsoft-plans-to-support-dark-mode-in-its-own), so some parts would need custom drawing.

If the prototype shows either is unworkable, the fallback is to draw the file list ourselves and keep the rest.

### 4.2 Structure

- **`aptus-core`**: tabs, history, locking, tree state, sorting, grouping, path completion, menu definitions, configuration and translations.  It has no Windows code, so its tests run on Linux.
- **`aptus-platform`**: interfaces for listing and watching folders, icons, file operations and launching programs, with a Windows implementation and a fake one for tests.  The fake can simulate slow, failing and vanishing drives.
- **`aptus-win`**: the windows, controls and menus.  It contains as little logic as possible.
- **Helper mode**: the same executable started with a hidden option (section 4.3), so there is still only one file to copy.

### 4.3 How this addresses the Tablacus problems

| Problem | Approach |
| --- | --- |
| Crashes | Third-party extensions run only in the helper process.  If it crashes or hangs, Aptus restarts it and the window is unaffected |
| Slow to start | Show the window first, load only the visible tab, and load icons, overlays and the helper afterwards |
| Slow right-click menu | Our menus are built from the configuration and cached registry lookups, with no extensions loaded.  "Show more options" asks the helper, so only that waits |
| Needs F5 | Watch the open folders for changes.  Windows can [drop notifications when many changes arrive at once](https://learn.microsoft.com/windows/win32/api/winbase/nf-winbase-readdirectorychangesw), and network servers vary, so also rescan after an overflow, when the window regains focus, and periodically on network drives |
| Unavailable network drives | All disk access happens on background threads, kept separate for each drive or share, so one dead server cannot block other tabs.  Late results for a folder you have left are discarded |
| Tree click opens the wrong folder | The target is fixed as a path when the mouse button goes down.  Navigating never collapses folders or moves the tree under the pointer |
| Unreliable Shift-Delete | Recycle and permanent delete are separate commands with explicit settings; neither checks the Shift key later |

Tabs are saved shortly after each change, by writing a new file and swapping it into place, with the previous copy kept.  A crash should lose at most about a second of changes.

### 4.4 Menu items needing care

- **7-Zip:** rebuild the usual submenu ourselves and run 7-Zip's own program.
- **Beyond Compare:** remember the left file in Aptus, then start Beyond Compare with both files.  A left file chosen in Explorer would not be shared with Aptus.
- **Send to Bluetooth Device:** use Windows' own "Send to" entry.  This needs checking on a real PC with Bluetooth.
- **Open with \<Name of App\>:** a cached registry lookup, so it should not slow the menu.

### 4.5 Building and testing

- `docker compose` cross-compiles the Windows executable on Ubuntu Server.  I suggest the MinGW ("GNU") target, which needs no Microsoft SDK download.
- **Checked during this review:** a throw-away Rust program with a 100,000-row native list cross-compiled from Linux to a self-contained 265 KB executable.
- **Not checked:** the program has not been run.  Wine in the review environment failed even on a trivial command, so there are no speed measurements yet, and Docker itself was not available to test.
- Core tests run on Linux.  Wine may help with basic UI tests, but it cannot stand in for real shell extensions, Bluetooth or network behaviour.  Those need a short checklist run on your PC for each milestone.
- The executable would be unsigned, so Windows SmartScreen may warn when it is first run after being downloaded.

## 5. Suggested milestones

Each is one or more pull requests, linked to an issue.

| Milestone | Contents | Finished when |
| --- | --- | --- |
| **M0 Prototype** | Docker build; list with 100,000 rows, headings, bundled font and dark mode; helper process showing the old menu; timing log | You have run it, and the stack and speed targets are confirmed |
| **M1 Browsing** | Tabs, tree, details view, sorting, icons, address bar, Back/Forward/Up, saved state, live updates, unavailable drives | You can browse all day without F5 |
| **M2 File operations** | Copy, move, delete, rename, New Folder, New Text File, drag and drop, Undo, status bar | It can replace Tablacus for basic use |
| **M3 Menus** | All right-click menus, customisation, "Show more options", external command check | The menu requirements are complete |
| **M4 Refinement** | Split view, locked and renamed tabs, Favourites, pinned folders, large icons, grouping, path completion, address bar commands, overlays, dark mode | All the requirements are met |
| **M5 Linux** | Choose a toolkit and build the front end on the existing core | To be decided |

Mocked-up screenshots of the main window would accompany M0, with options for you to choose from before M1 begins.
