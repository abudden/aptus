#!/usr/bin/env bash
# Builds dist/aptus.exe.  Runs inside the "build" container.
set -euo pipefail
cargo build --release --locked --target x86_64-pc-windows-gnu --package aptus-win
mkdir -p dist
cp target/x86_64-pc-windows-gnu/release/aptus.exe dist/aptus.exe
ls -l dist/aptus.exe
