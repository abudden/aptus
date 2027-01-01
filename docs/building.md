# Building and testing

You need Git, bash, Docker and Docker Compose.  Everything else is downloaded into containers.

| Command | What it does |
| --- | --- |
| `scripts/build.sh` | Builds `dist/aptus.exe` for 64-bit Windows |
| `scripts/test.sh` | Runs the tests of the portable core on Linux |
| `scripts/ui-test.sh` | Runs `dist/aptus.exe` under Wine on a virtual screen and checks its timing log.  Run `scripts/build.sh` first |

The first run takes several minutes, because it downloads the Rust image.  Later runs reuse the downloads and compiled code in the `target` folder, which can be deleted at any time.

To use a different Rust image, such as one from a local mirror, set `RUST_IMAGE` before running a script.

## What the tests cover

- **Core tests:** sorting, grouping, formatting, translations and the messages exchanged with the helper process.
- **UI test:** the real window, list, folder reading, and recovery from a crash in the helper process.  It checks that they work, not how fast they are.
- **By hand, on Windows:** anything involving shell extensions, dark scroll bars and menus, network drives, or speed.  See the checklist in [prototype.md](prototype.md).
