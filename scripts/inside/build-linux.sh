#!/usr/bin/env bash
# Builds dist/aptus.  Runs inside the "linux-build" container.
set -euo pipefail
# The other containers have a different version of Debian, whose compiled files
# cannot be mixed with these.
export CARGO_TARGET_DIR=target/linux
cargo build --release --locked --package aptus-linux
mkdir -p dist
# Replace the file rather than its contents, in case it is running.
cp --remove-destination target/linux/release/aptus-linux dist/aptus
ls -l dist/aptus
