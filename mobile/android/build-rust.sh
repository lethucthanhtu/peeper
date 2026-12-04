#!/usr/bin/env bash
# Builds the Rust engine (camdeck-mobile) for Android and generates the Kotlin bindings.
# POSIX counterpart of build-rust.ps1, used by CI. Usage: build-rust.sh [--release]
# Needs cargo, cargo-ndk, ANDROID_NDK_HOME (or ANDROID_HOME with an ndk folder) on the PATH/env.
set -eu

here="$(cd "$(dirname "$0")" && pwd)"
repo="$(cd "$here/../.." && pwd)"

profile=debug
profile_args=""
if [ "${1:-}" = "--release" ]; then
    profile=release
    profile_args="--release"
fi

target_dir="${CARGO_TARGET_DIR:-${CAMDECK_TARGET_DIR:-$repo/target}}"
export CARGO_TARGET_DIR="$target_dir"

# 16 KB page alignment for Android 15 devices (NDK r27 still defaults to 4 KB).
# Set per target so the host-side bindgen build is left alone.
export CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS="${CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS:-} -C link-arg=-Wl,-z,max-page-size=16384"
export CARGO_TARGET_X86_64_LINUX_ANDROID_RUSTFLAGS="${CARGO_TARGET_X86_64_LINUX_ANDROID_RUSTFLAGS:-} -C link-arg=-Wl,-z,max-page-size=16384"

jni_libs="$here/app/src/main/jniLibs"
out_dir="$here/app/build/generated/uniffi/kotlin"

cd "$repo"
# shellcheck disable=SC2086
cargo ndk -t arm64-v8a -t x86_64 -o "$jni_libs" build -p camdeck-mobile $profile_args

library="$target_dir/aarch64-linux-android/$profile/libcamdeck_mobile.so"
[ -f "$library" ] || { echo "missing $library after the build" >&2; exit 1; }

rm -rf "$out_dir"
mkdir -p "$out_dir"
# shellcheck disable=SC2086
cargo run -p camdeck-mobile --features bindgen --bin uniffi-bindgen $profile_args -- generate \
    --library "$library" --language kotlin --config "$here/uniffi.toml" --out-dir "$out_dir"

echo "Native libraries: $jni_libs"
echo "Kotlin bindings:  $out_dir"
