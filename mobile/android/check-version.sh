#!/usr/bin/env bash
# Checks that built APKs carry the workspace version: versionName must equal
# [workspace.package] version in the repository's Cargo.toml and versionCode must be
# major*10000 + minor*100 + patch (app/build.gradle.kts derives both from that file).
# Usage: bash check-version.sh <apk>...   (run from anywhere; needs aapt2 from the Android SDK,
# found through ANDROID_HOME or ANDROID_SDK_ROOT, or on PATH)
set -euo pipefail

[ "$#" -ge 1 ] || { echo "usage: $0 <apk>..." >&2; exit 2; }

here="$(cd "$(dirname "$0")" && pwd)"
cargo="$here/../../Cargo.toml"

expected="$(awk '
  /^\[/ { in_pkg = ($0 ~ /^\[workspace\.package\][[:space:]]*$/) ; next }
  in_pkg && /^version[[:space:]]*=/ { sub(/^[^"]*"/, ""); sub(/".*$/, ""); print; exit }
' "$cargo")"
[[ "$expected" =~ ^([0-9]+)\.([0-9]+)\.([0-9]+)$ ]] \
  || { echo "::error::no major.minor.patch version in [workspace.package] of $cargo (got '$expected')" >&2; exit 1; }
expected_code=$((10#${BASH_REMATCH[1]} * 10000 + 10#${BASH_REMATCH[2]} * 100 + 10#${BASH_REMATCH[3]}))

aapt2="$(command -v aapt2 || true)"
if [ -z "$aapt2" ]; then
  sdk="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-}}"
  [ -n "$sdk" ] || { echo "::error::aapt2 not on PATH and ANDROID_HOME is not set" >&2; exit 1; }
  bt="$(ls "$sdk/build-tools" | sort -V | tail -1)"
  aapt2="$sdk/build-tools/$bt/aapt2"
  [ -x "$aapt2" ] || aapt2="$aapt2.exe"
fi

status=0
for apk in "$@"; do
  # Whole output first, then its first line: `| head -1` under pipefail could fail with SIGPIPE.
  dump="$("$aapt2" dump badging "$apk")"
  badging="$(sed -n '1{s/\r$//;p;q}' <<< "$dump")"
  name="$(sed -n "s/.* versionName='\([^']*\)'.*/\1/p" <<< "$badging")"
  code="$(sed -n "s/.* versionCode='\([^']*\)'.*/\1/p" <<< "$badging")"
  if [ "$name" = "$expected" ] && [ "$code" = "$expected_code" ]; then
    echo "ok   $apk: versionName $name, versionCode $code (Cargo.toml $expected)"
  else
    echo "::error::$apk has versionName '$name' versionCode '$code'; Cargo.toml $expected needs versionName $expected versionCode $expected_code" >&2
    status=1
  fi
done
exit "$status"
