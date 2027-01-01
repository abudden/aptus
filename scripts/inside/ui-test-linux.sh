#!/usr/bin/env bash
# Runs the tests of the Linux front end, and then the program's own checks,
# without a screen.
set -euo pipefail
work="$(mktemp -d)"
trap 'rm -rf "${work}"' EXIT
mkdir --mode 700 "${work}/run"
# Anything that a test deletes goes to a wastebasket of its own.
export XDG_DATA_HOME="${work}/data"
CARGO_TARGET_DIR=target/linux cargo test --locked --package aptus-linux
# The checks must not find the settings or folders of a real user.
export HOME="${work}" XDG_RUNTIME_DIR="${work}/run" QT_QPA_PLATFORM=offscreen
timeout 100 dist/aptus --self-test
echo "Linux UI test passed"
