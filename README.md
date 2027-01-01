# Aptus Explorer

A simple but fast file explorer, customised to work the way I want it to work.

## Project Status

Aptus Explorer is at an early stage of development and testing.  Most things work but I expect a lot of bugs to be found as I use it more.  It won't be getting many more features: I'd rather it reached stability and just worked than that it kept getting extra bloat that I'll never use.

See the [milestones](docs/design.md#10-milestones) for what works so far.

- [Using Aptus](docs/usage.md)
- [Aptus on Linux](docs/linux.md)
- [Requirements](docs/requirements.md)
- [Design](docs/design.md)
- [Files kept by Aptus](docs/files.md)
- [Building and testing](docs/building.md)

## Motivation

I used to use [Tablacus Explorer](https://github.com/tablacus/TablacusExplorer) as it seemed a substantial improvement over the built-in Windows Explorer (which removes all the useful stuff from the right-click menu and replaces it with stuff I never use).  However, Tablacus frequently crashed (mainly when network drives weren't available) and it has a [long-standing bug](https://github.com/tablacus/TablacusExplorer/issues/52) where clicking on a folder in the tree view takes you to a completely different one.  It can also be quite slow to do things (create folders, open the right-click menu etc).

Aptus Explorer is designed to work the way I want it to work and hence might not suit other people.  It prioritises speed and stability and has short right-click menus with just the stuff I'm interested in.  If network drives are unavailable, it patiently waits for them to come back without navigating elsewhere or crashing.  Folder views are **always** in details view by default; if you want icons you have to request it manually (one of my pet peeves of Windows Explorer is its propensity for switching to icon view).

## Licence

Aptus is licensed under the GNU General Public License, version 3 (see [LICENCE](LICENCE)).  The Linux version uses [Qt](https://www.qt.io/), under the GNU Lesser General Public License, version 3.  Aptus includes the Atkinson Hyperlegible font, and a narrower version of it, copyright 2020 Braille Institute of America, Inc., under the [SIL Open Font License](crates/aptus-win/fonts/OFL.txt).
