#!/usr/bin/env bash
# Guarded run: snapshot Studio folder, run probe (low IL, cwd = scratch/run), snapshot, diff.
# Usage: run.sh <label> <probe args...>. Exits 99 and prints STOP if the Studio folder changed.
set -u
here="$(cd "$(dirname "$0")" && pwd)"
label="$1"; shift
studio='E:\Applications\Ezviz Studio'
n=$(date +%H%M%S)
pre="$here/scratch/snaps/$n-$label-pre.txt"; post="$here/scratch/snaps/$n-$label-post.txt"
powershell -NoProfile -File "$here/snapshot.ps1" -Root "$studio" -Out "$pre"
( cd "$here/scratch/run" && TMP="$(cygpath -w "$here/scratch/run")" TEMP="$(cygpath -w "$here/scratch/run")" \
  timeout "${PROBE_TIMEOUT:-60}" "$here/scratch/bin/${PROBE_EXE:-probe.exe}" sandbox "$@" )
rc=$?
powershell -NoProfile -File "$here/snapshot.ps1" -Root "$studio" -Out "$post"
if ! diff -q "$pre" "$post" >/dev/null; then
  echo "!!!!! STOP: Studio folder changed during run '$label'"; diff "$pre" "$post"; exit 99
fi
echo "[guard] Studio folder unchanged (rc=$rc)"; exit $rc
