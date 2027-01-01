#!/usr/bin/env bash
# Runs the program's own checks under Wine.
#
# This exercises the real window, list, folder reading and helper process.  It
# says nothing useful about speed on Windows.
set -euo pipefail

work="$(mktemp -d)"

finish() {
    # Wine's background processes write to the folder until they stop.
    env -i PATH="${PATH}" WINEPREFIX="${work}/wine" wineserver --kill 2>/dev/null || true
    env -i PATH="${PATH}" WINEPREFIX="${work}/wine" wineserver --wait 2>/dev/null || true
    rm -rf "${work}"
}
trap finish EXIT

cp dist/aptus.exe "${work}/aptus.exe"
export WINEPREFIX="${work}/wine" WINEDEBUG=-all WINEDLLOVERRIDES="mscoree,mshtml="

# Wine can crash on inherited environment variables, so pass only what it needs.
status=0
env -i HOME="${work}" PATH="${PATH}" WINEPREFIX="${WINEPREFIX}" WINEDEBUG="${WINEDEBUG}" \
    WINEDLLOVERRIDES="${WINEDLLOVERRIDES}" \
    timeout 90 xvfb-run --auto-servernum sh -c \
    "wineboot --init >/dev/null 2>&1; cd '${work}' && wine aptus.exe --self-test" || status=$?

log="${work}/aptus-log.txt"
if [[ ! -f "${log}" ]]; then
    echo "FAILED: the program wrote no log (exit code ${status})" >&2
    exit 1
fi
cat "${log}"
if [[ "${status}" -ne 0 ]]; then
    echo "FAILED: exit code ${status}" >&2
    exit 1
fi
if grep --quiet --extended-regexp "CRASH|FAULT|FAILED" "${log}"; then
    echo "FAILED: the log reports a problem" >&2
    exit 1
fi
if ! grep --quiet --fixed-strings "Self-test passed" "${log}"; then
    echo "FAILED: the self-test did not finish" >&2
    exit 1
fi
echo "UI test passed"
