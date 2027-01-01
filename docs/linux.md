# Aptus on Linux

The Linux version is newer than the Windows one and does less, but what it has works in the same way, so [Using Aptus](usage.md) applies apart from what follows.

## Installing

Copy the program `aptus` to any folder and run it.  It needs Qt 6.4 or later, which is in Debian 12, Ubuntu 24.04, Linux Mint 22 and anything newer:

```bash
sudo apt install libqt6widgets6
```

Aptus keeps [its files](files.md) next to itself if it can, and otherwise in `~/.config/aptus`.

To open a folder in a new tab, give its path: `aptus ~/Documents`.

To add Aptus to the menu of the desktop, run this once.  Run it again if you move the program.

```bash
./aptus --add-to-menu
```

It writes `aptus-explorer.desktop` and an icon to `~/.local/share`.  The desktop's own file manager then also lists Aptus among the programs that can open folders.

## What is different

- The tree shows your home folder, then Desktop, Documents and so on, then Computer, which holds "File system" and any other drives.
- Paths are written with `/`, and capital letters matter.  `~` stands for your home folder in the address box.
- Names that start with a dot are hidden.
- Icons and the names of types of file come from the desktop, so they look like those in its other programs.
- Files are deleted to the desktop's own wastebasket.  A USB drive has one of its own, in a hidden folder on it.  Network drives have none, so there Aptus asks first.
- Copies have Aptus's own progress window.  They carry on if Aptus is closed.
- When a name is taken, Aptus asks whether to replace the file, keep both or skip it.  Two folders of the same name are put together.
- "Create link" makes a symbolic link, which other programs treat like the file itself.
- "Open with" lists the programs that the desktop knows for the type of file.  "Choose another program" lists them all, and can make one the usual program.  If a file's name does not show its type, Aptus looks inside.
- "Terminal here" uses the terminal in the variable `TERMINAL`, then the system's own choice (`x-terminal-emulator`), and then any that it finds.
- "Edit with Vim" uses gvim, or vim or Neovim in a terminal.
- "Open with Nodus Draw" works with the package, with an AppImage in a folder such as `~/Applications` or `~/Downloads`, and with the web application if the browser lets it open files.
- Archives are opened and made by the desktop's own program, under "Open with", as 7-Zip has no window on Linux.
- Commands typed in the address box run in your usual shell, in a terminal that stays open.  A program with its own window needs no terminal.
- There is no Options window yet, so "Edit settings" in the Tools menu opens [`aptus.toml`](files.md) as text.  It explains itself.  Your own commands and menus work as on Windows, and "Check external commands" shows what was found.
- "Open in file manager" shows the folder in the desktop's own file manager.

## What is missing

- Split tabs, large icons, grouping, the filter box, and the Options window.
- Phones, pictures over icons and "Show more options", which depend on Windows.

## If something goes wrong

Aptus records problems in `aptus-log.txt`, where it keeps its other files.  The options `--timings` and `--self-test` work as on Windows, but the self-test writes its results to the terminal.
