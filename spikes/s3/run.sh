#!/usr/bin/env bash
# Guarded run of the ezviz-cas helper: snapshot the Studio folder, run the helper (it relaunches
# itself at low IL; cwd/TMP = spikes/s3/scratch/run), snapshot again, diff.
# Usage: run.sh <label> <helper args...>. Exits 99 and prints STOP if the Studio folder changed.
# Build first: cargo build --manifest-path helpers/ezviz-cas/Cargo.toml --target i686-pc-windows-msvc
set -u
here="$(cd "$(dirname "$0")" && pwd)"
label="$1"; shift
studio='E:\Applications\Ezviz Studio'
exe="${EZVIZ_CAS_EXE:-/e/Applications/CargoTarget/camdeck/s3-netstream-re/i686-pc-windows-msvc/${PROFILE:-debug}/ezviz-cas.exe}"
mkdir -p "$here/scratch/run" "$here/scratch/snaps"
# Low-IL processes may only write to low-labelled folders.
icacls "$(cygpath -w "$here/scratch/run")" //setintegritylevel '(OI)(CI)low' >/dev/null
n=$(date +%H%M%S)
pre="$here/scratch/snaps/$n-$label-pre.txt"; post="$here/scratch/snaps/$n-$label-post.txt"
powershell -NoProfile -File "$here/../s2/snapshot.ps1" -Root "$studio" -Out "$(cygpath -w "$pre")"
( cd "$here/scratch/run" && TMP="$(cygpath -w "$here/scratch/run")" TEMP="$(cygpath -w "$here/scratch/run")" \
  timeout "${RUN_TIMEOUT:-60}" "$exe" "$@" )
rc=$?
powershell -NoProfile -File "$here/../s2/snapshot.ps1" -Root "$studio" -Out "$(cygpath -w "$post")"
if ! diff -q "$pre" "$post" >/dev/null; then
  echo "!!!!! STOP: Studio folder changed during run '$label'"; diff "$pre" "$post"; exit 99
fi
echo "[guard] Studio folder unchanged (rc=$rc)"; exit $rc
