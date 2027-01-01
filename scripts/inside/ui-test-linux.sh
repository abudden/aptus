#!/usr/bin/env bash
# Runs the Linux program's own checks, without a screen.
set -euo pipefail
work="$(mktemp -d)"
trap 'rm -rf "${work}"' EXIT
mkdir --mode 700 "${work}/run"
# The checks must not find the settings or folders of a real user.
export HOME="${work}" XDG_RUNTIME_DIR="${work}/run" QT_QPA_PLATFORM=offscreen
timeout 100 dist/aptus --self-test
echo "Linux UI test passed"
