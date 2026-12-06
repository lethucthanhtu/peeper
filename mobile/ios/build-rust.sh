#!/usr/bin/env bash
# Builds the camdeck-mobile Rust crate for iOS and produces what the Xcode project needs:
#
#   build/camdeck_mobile.xcframework   static library for the device and the simulator, with the
#                                      C header and a module map for the module `camdeck_mobileFFI`
#   Peeper/Generated/camdeck_mobile.swift   the UniFFI Swift bindings, compiled into the app target
#   build/Version.xcconfig             the app version from Cargo.toml (version.sh), which
#                                      project.yml uses as its configFiles
#
# Neither is committed (see .gitignore). Run on macOS with Xcode; the Rust toolchain comes from
# rust-toolchain.toml at the repository root.
#
#   bash mobile/ios/build-rust.sh              device (arm64) + simulator (arm64)
#   SIM_X86_64=1 bash mobile/ios/build-rust.sh also an Intel simulator slice
#   DEVICE_ONLY=1 bash mobile/ios/build-rust.sh    device slice only, about half the compile time
#                                              (for release builds that never run in a simulator)
#   PROFILE=debug bash mobile/ios/build-rust.sh   faster, larger, for local work
set -euo pipefail

if [[ "$(uname -s)" != "Darwin" ]]; then
  echo "build-rust.sh needs macOS: it links against the iOS SDK and runs xcodebuild." >&2
  exit 1
fi

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
BUILD="$HERE/build"
GENERATED="$HERE/Peeper/Generated"
PROFILE="${PROFILE:-release}"
CRATE="camdeck-mobile"
LIB="camdeck_mobile"

# Must match project.yml; the Rust objects are built for the same minimum iOS.
export IPHONEOS_DEPLOYMENT_TARGET="${IPHONEOS_DEPLOYMENT_TARGET:-16.0}"

cargo_profile_flag=()
profile_dir="debug"
if [[ "$PROFILE" == "release" ]]; then
  cargo_profile_flag=(--release)
  profile_dir="release"
fi

device_targets=(aarch64-apple-ios)
sim_targets=()
if [[ "${DEVICE_ONLY:-0}" != "1" ]]; then
  sim_targets=(aarch64-apple-ios-sim)
  if [[ "${SIM_X86_64:-0}" == "1" ]]; then
    sim_targets+=(x86_64-apple-ios)
  fi
fi
# Kept as one array so an empty simulator list is safe under `set -u` in macOS's bash 3.2.
all_targets=("${device_targets[@]}")
if [[ ${#sim_targets[@]} -gt 0 ]]; then
  all_targets+=("${sim_targets[@]}")
fi

cd "$ROOT"

echo "==> Rust targets"
rustup target add "${all_targets[@]}"

for target in "${all_targets[@]}"; do
  echo "==> cargo build ($target)"
  cargo build --locked "${cargo_profile_flag[@]}" -p "$CRATE" --lib --target "$target"
done

rm -rf "$BUILD"
mkdir -p "$BUILD/device" "$BUILD/headers"

# One static library per platform; the simulator may need a fat file for two architectures.
cp "target/${device_targets[0]}/$profile_dir/lib${LIB}.a" "$BUILD/device/lib${LIB}.a"
if [[ ${#sim_targets[@]} -gt 0 ]]; then
  mkdir -p "$BUILD/sim"
  sim_libs=()
  for target in "${sim_targets[@]}"; do
    sim_libs+=("target/$target/$profile_dir/lib${LIB}.a")
  done
  if [[ ${#sim_libs[@]} -eq 1 ]]; then
    cp "${sim_libs[0]}" "$BUILD/sim/lib${LIB}.a"
  else
    lipo -create "${sim_libs[@]}" -output "$BUILD/sim/lib${LIB}.a"
  fi
fi

echo "==> UniFFI Swift bindings"
mkdir -p "$BUILD/bindings"
bindgen() {
  # $1 is the library whose embedded metadata the generator reads.
  cargo run --locked "${cargo_profile_flag[@]}" -p "$CRATE" --features bindgen --bin uniffi-bindgen -- \
    generate --library "$1" --language swift --no-format --out-dir "$BUILD/bindings"
}
# Library mode reads the metadata out of a compiled library. A static archive is tried first
# (no extra build); if the generator cannot read it, a host cdylib carries the same metadata.
if ! bindgen "$BUILD/device/lib${LIB}.a"; then
  echo "    static archive not readable, falling back to a host cdylib"
  cargo build --locked "${cargo_profile_flag[@]}" -p "$CRATE" --lib
  bindgen "target/$profile_dir/lib${LIB}.dylib"
fi

mkdir -p "$GENERATED"
cp "$BUILD/bindings/${LIB}.swift" "$GENERATED/${LIB}.swift"
cp "$BUILD/bindings/${LIB}FFI.h" "$BUILD/headers/${LIB}FFI.h"
# A framework-style module map must be called module.modulemap inside the headers directory.
cp "$BUILD/bindings/${LIB}FFI.modulemap" "$BUILD/headers/module.modulemap"

echo "==> XCFramework"
xcodebuild -create-xcframework \
  -library "$BUILD/device/lib${LIB}.a" -headers "$BUILD/headers" \
  -library "$BUILD/sim/lib${LIB}.a" -headers "$BUILD/headers" \
  -output "$BUILD/${LIB}.xcframework"

# Written last: the `rm -rf "$BUILD"` above would delete it.
bash "$HERE/version.sh" xcconfig "$BUILD/Version.xcconfig"

echo "Done."
echo "  $BUILD/${LIB}.xcframework"
echo "  $GENERATED/${LIB}.swift"
