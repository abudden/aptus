#!/usr/bin/env bash
# Runs the tests that need neither Windows nor Wine.
set -euo pipefail
cargo test --locked --package aptus-core
