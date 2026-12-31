#!/usr/bin/env bash
# See docs/building.md.  Runs scripts/inside/test.sh in its container.
set -euo pipefail
cd "$(dirname "$0")/.."
exec docker compose run --rm --build --user "$(id -u):$(id -g)" test
