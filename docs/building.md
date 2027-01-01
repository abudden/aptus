# Building and testing

You need Git, bash, Docker and Docker Compose.  Everything else is downloaded into containers.  To build on Windows, see [below](#building-on-windows).

| Command | What it does |
| --- | --- |
| `scripts/build.sh` | Builds `dist/aptus.exe` for 64-bit Windows |
| `scripts/build-linux.sh` | Builds `dist/aptus` for 64-bit Linux |
| `scripts/test.sh` | Runs the tests of the portable core on Linux |
| `scripts/ui-test.sh` | Runs `dist/aptus.exe` under Wine on a virtual screen and makes it check itself.  Run `scripts/build.sh` first |
| `scripts/ui-test-linux.sh` | Tests copying, moving and deleting with real files, and then makes `dist/aptus` check itself, without a screen.  Run `scripts/build-linux.sh` first |

The first run takes several minutes, because it downloads the Rust image.  Later runs reuse the downloads and compiled code in the `target` folder, which can be deleted at any time.

To use a different Rust image, such as one from a local mirror, set `RUST_IMAGE` before running a script, or `LINUX_RUST_IMAGE` for the Linux version.

## Version numbers

Help > About shows a version number that comes from Git when the program is built, such as `v0.1.0-3-5833e5f92dcc`: the latest tag, the number of commits since then, and the commit.  A `+` at the end means that files had been changed since that commit.  Without any tags it is just the commit, and without Git, as when building from a downloaded archive, it is "unknown".

So a new version only needs a tag:

```bash
git tag v0.2.0
git push origin v0.2.0
```

A clone that was made before the tag needs `git fetch --tags`.

## Building for Linux without Docker

Install Rust, a C++ compiler and the files for developing with Qt 6, and then use Cargo:

```bash
sudo apt install g++ pkg-config qt6-base-dev
```

```bash
cargo build --release --locked --package aptus-linux
```

The result is `target/release/aptus-linux`.  It only works on systems with at least the same versions of Qt and the C library.  That is why the script uses Debian 12, the oldest supported.

## Building on Windows

There are two ways.  The first needs the fewest programs and gives the same result as on Linux.  The second compiles faster, and is better for changing the code.

### With Docker

1. Install [Git for Windows](https://git-scm.com/download/win) and [Docker Desktop](https://docs.docker.com/desktop/setup/install/windows-install/), and start Docker Desktop.  Leave it set to Linux containers, which is usual.
2. In PowerShell or a command prompt, go to the folder that will hold the source code, and run:

   ```powershell
   git clone https://github.com/abudden/aptus.git
   cd aptus
   docker compose run --rm --build build
   ```

The result is `dist\aptus.exe`.  Close Aptus first if it is running from there, because Windows does not allow a running program to be replaced.

The other commands are `docker compose run --rm --build test` and `docker compose run --rm --build ui-test`.  They do the same as the scripts above, which also work in Git Bash.

Docker reads Windows folders slowly.  If you build often, clone the repository inside [WSL](https://learn.microsoft.com/windows/wsl/install) instead of on a Windows drive, turn on WSL integration in Docker Desktop's settings, and use the scripts there.

If a script fails with a message containing `\r`, the folder was cloned before the repository asked Git for Linux line endings.  The simplest cure is to clone it again.

### With Rust installed

1. Install Microsoft's C++ build tools, which include the linker and the Windows SDK, and then Rust:

   ```powershell
   winget install Microsoft.VisualStudio.2022.BuildTools --override "--wait --passive --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
   winget install Rustlang.Rustup
   ```

2. Open a new window, so that `cargo` can be found.  In the folder of the repository, run:

   ```powershell
   cargo build --release --locked --package aptus-win
   ```

The result is `target\release\aptus.exe`.  Without `--release` it compiles faster but runs more slowly, and goes to `target\debug`.

To run the tests:

```powershell
cargo test --locked --package aptus-core
target\release\aptus.exe --self-test
```

The self-test opens a window for a few seconds.  Close Aptus before running it.  The results are in `aptus-log.txt`, next to the program.

A program built in this way uses Microsoft's compiler tools, while the scripts use MinGW.  It behaves the same, but needs the Visual C++ runtime, which most PCs already have.  To share a copy with others, use the one made with Docker.

## What the tests cover

- **Core tests:** tabs, history, the directory tree, saving, unavailable drives, sorting, formatting, translations and the messages exchanged with the helper process.
- **UI test:** operates the real window through its commands and checks the results, using `aptus.exe --self-test`.  The same option works on Windows.  It checks that things work, not how fast they are.
- **Linux file tests:** copy, move, delete and restore real files in temporary folders on two drives, including everything that could lose some.
- **Linux UI test:** does the same for the Linux version, with `aptus --self-test`.  It needs no screen.
- **By hand, on Windows:** anything involving shell extensions, dark scroll bars and menus, network drives, or speed.  See the checklist in [prototype.md](prototype.md).
