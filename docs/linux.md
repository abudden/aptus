# Aptus on Linux

The Linux version is newer than the Windows one and does less, but what it has works in the same way, so [Using Aptus](usage.md) applies apart from what follows.

## Installing

Copy the program `aptus` to any folder and run it.  It needs Qt 6.4 or later, which is in Debian 12, Ubuntu 24.04, Linux Mint 22 and anything newer:

```bash
sudo apt install libqt6widgets6
```

Aptus keeps [its files](files.md) next to itself if it can, and otherwise in `~/.config/aptus`.

To open a folder in a new tab, give its path: `aptus ~/Documents`.

## What is different

- The tree shows your home folder, then Desktop, Documents and so on, then Computer, which holds "File system" and any other drives.
- Paths are written with `/`, and capital letters matter.  `~` stands for your home folder in the address box.
- Names that start with a dot are hidden.
- Icons and the names of types of file come from the desktop, so they look like those in its other programs.
- Files are deleted to the desktop's own wastebasket.  A USB drive has one of its own, in a hidden folder on it.  Network drives have none, so there Aptus asks first.
- Copies have Aptus's own progress window.  They carry on if Aptus is closed.
- When a name is taken, Aptus asks whether to replace the file, keep both or skip it.  Two folders of the same name are put together.
- "Create link" makes a symbolic link, which other programs treat like the file itself.
- "Open in file manager" shows the folder in the desktop's own file manager.

## What is missing

- Split tabs, large icons, grouping, the filter box, the Options window, and your own commands.
- Phones, pictures over icons and "Show more options", which depend on Windows.
- The menu items for other programs.  These are being written.

## If something goes wrong

Aptus records problems in `aptus-log.txt`, where it keeps its other files.  The options `--timings` and `--self-test` work as on Windows, but the self-test writes its results to the terminal.
