#!/usr/bin/env bash
# Runs the built program under Wine and checks its timing log.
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
    "wineboot --init >/dev/null 2>&1; cd '${work}' && wine aptus.exe --measure" || status=$?

log="${work}/aptus-timings.txt"
if [[ ! -f "${log}" ]]; then
    echo "FAILED: the program wrote no log (exit code ${status})" >&2
    exit 1
fi
cat "${log}"
if [[ "${status}" -ne 0 ]]; then
    echo "FAILED: exit code ${status}" >&2
    exit 1
fi
for expected in \
    "Start to first complete paint" \
    "Show 100,000 rows" \
    "Read and sort 1,000 files" \
    "Read and sort 10,000 files" \
    "Helper ready" \
    "Helper exited unexpectedly" \
    "Helper recovered from a crash" \
    "Finished"
do
    if ! grep --quiet --fixed-strings "${expected}" "${log}"; then
        echo "FAILED: the log does not contain: ${expected}" >&2
        exit 1
    fi
done
echo "UI test passed"
