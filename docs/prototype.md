# M0 prototype

The prototype answers questions about speed and about the riskiest parts of the [design](design.md).  It is not a usable file explorer: it has no tabs, tree, or file operations.  It never changes your files, except through a command you choose from the old Windows menu.

This describes the M0 prototype.  The test buttons and the options `--measure` and `--diagnose` have since been removed; [usage.md](usage.md) describes the current program.

**Outcome: the approach is confirmed.**  On the owner's Windows 11 PC, the prototype met the speed targets that were measured, showed the old Windows menu with real extensions, and kept responding with the network disconnected.  M1 can begin.

## What to do on Windows

Build it with `scripts/build.sh` (see [building.md](building.md)), then copy `dist/aptus.exe` to an ordinary folder on your PC.  SmartScreen may warn about it, because it is unsigned.

Timings are added to `aptus-timings.txt`, next to the program.

1. **Start-up:** restart Windows, open the program, close it, and open it again.  The lines beginning "Start to" give the times.
2. **Measure:** press the button and wait for "Finished".  This briefly creates 11,000 empty files in your temporary folder and then removes them.
3. **Real folders:** type a path at the top and press Enter.  Try a large folder and one on `H:`.
4. **Menus:** right-click a file, then choose "Show more options".  Check that 7-Zip, TortoiseHg and Beyond Compare appear, that their submenus open, and that a command works.  Do this twice, because the first time also loads the extensions.
5. **Unavailable drive:** disconnect from the network, open a path on `H:`, and check that the window still responds while it waits.
6. **Helper failures:** press "Crash helper", and then "Hang helper", which takes 10 seconds to recover.  The window should keep working throughout.  After five failures the helper stays stopped until you restart the program.
7. **Appearance:** press "Dark mode" and "Group by type".  Look for parts that stay light, and check that the font is comfortable to read.  "100,000 rows" shows made-up names containing `IlO0o1`.

Please send back `aptus-timings.txt` and anything that looked or felt wrong.

## If it fails to start

The first version stopped responding on the owner's PC (Windows 11) as its window appeared.  The most likely cause was passing Windows an empty string with no memory behind it, which Wine tolerates.  The next version skips empty text and starts normally on the same PC, although the original fault was never captured directly.

To investigate a failure, run this from a command prompt in the program's folder:

```
aptus.exe --diagnose
```

It opens the window briefly six times, first normally and then with one part of the program switched off each time.  It takes up to about 90 seconds, and says when it has finished.  `aptus-timings.txt` then shows which copies failed, the last step each one reached, and the location of any crash.  If Windows does not allow writing next to the program, the log is in the temporary folder (`%TEMP%`) instead.

## Results so far

### Under Wine

These are from a Linux container, so they show only that nothing is unexpectedly slow.  **They are not a substitute for measurements on Windows**, where virus scanning, real shell extensions and a colder start will all add time.

| Measurement | Under Wine | Target |
| --- | --- | --- |
| Start to first complete paint | 120 ms | 300 ms, or 150 ms if recently run |
| Read and sort 1,000 files (not including drawing) | 3 ms | 50 ms to open |
| Read and sort 10,000 files (not including drawing) | 29 ms | 200 ms to open |
| Show 100,000 rows, once sorted | 16 ms | None |
| Our own right-click menu | 10 ms | 50 ms |
| Recover from a helper crash | 66 ms | None |

### On the owner's PC

These come from normal use on Windows 11.  The program had been run recently, and the files being measured had only just been created, so Windows had them in memory.

| Measurement | Windows | Target |
| --- | --- | --- |
| Start to first complete paint, showing 54 items | 121 ms | 150 ms if recently run |
| Read and sort 1,000 files (not including drawing) | 0.6 ms | 50 ms to open |
| Read and sort 10,000 files (not including drawing) | 5 ms | 200 ms to open |
| Open real folders of 1 to 81 items | 21 to 62 ms, with one of 778 ms | None |
| Show 100,000 rows, once sorted | 13 to 18 ms | None |
| Change grouping of 100,000 items | 27 ms | None |
| Our own right-click menu | 8 to 14 ms | 50 ms |
| Recover from a helper crash | 38 to 46 ms | None |

The owner also checked these by hand:

- **Old Windows menu:** Edit with Vim, the 7-Zip submenu, opening an archive, and Hg Workbench on a folder all worked.
- **Unavailable drive:** the window kept responding with `H:` disconnected.
- **Dark mode:** acceptable.

Not yet measured: starting after a restart, and how long the old Windows menu takes to appear.  Beyond Compare has not been specifically confirmed.

## What has been learnt

- **Native controls look workable.**  The list copes with 100,000 rows, and group headings work as ordinary rows that the arrow keys skip.
- **Wine is not a sufficient test.**  It accepted something that very probably crashed the first version on Windows.
- **Paths must be put in standard form when entered.**  `H:/folder` and `H:` opened correctly, but the old Windows menu refused them with "The parameter is incorrect".
- **Problems in the helper must be shown.**  That failure was at first only written to the log, so choosing "Show more options" appeared to do nothing.
- **A crashed helper must end itself.**  At first, the system's crash handling kept the failed process alive, and Aptus noticed only at its 10 second limit.  The helper now exits as soon as a fault occurs.
- **Column headers are drawn by Aptus** in both appearances, instead of relying on undocumented Windows themes.
- **Real extensions work in the helper process**, so the main window never needs to load them.

## Deliberate shortcuts

These are for M1 to deal with:

- Names sort alphabetically, so `file10` comes before `file2`.
- Icons depend only on the extension, so programs and shortcuts show a general icon.
- Typing a name does not jump to it.
- A name containing characters that are not valid Unicode is shown approximately and cannot be opened.
