# Building and testing

You need Git, bash, Docker and Docker Compose.  Everything else is downloaded into containers.

| Command | What it does |
| --- | --- |
| `scripts/build.sh` | Builds `dist/aptus.exe` for 64-bit Windows |
| `scripts/test.sh` | Runs the tests of the portable core on Linux |
| `scripts/ui-test.sh` | Runs `dist/aptus.exe` under Wine on a virtual screen and makes it check itself.  Run `scripts/build.sh` first |

The first run takes several minutes, because it downloads the Rust image.  Later runs reuse the downloads and compiled code in the `target` folder, which can be deleted at any time.

To use a different Rust image, such as one from a local mirror, set `RUST_IMAGE` before running a script.

## What the tests cover

- **Core tests:** tabs, history, the directory tree, saving, unavailable drives, sorting, formatting, translations and the messages exchanged with the helper process.
- **UI test:** operates the real window through its commands and checks the results, using `aptus.exe --self-test`.  The same option works on Windows.  It checks that things work, not how fast they are.
- **By hand, on Windows:** anything involving shell extensions, dark scroll bars and menus, network drives, or speed.  See the checklist in [prototype.md](prototype.md).
