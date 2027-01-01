#!/usr/bin/env bash
# Build hello-ios, wrap it in an .app and start it on an iOS simulator.
#
#   examples/hello-ios/run-sim.sh                 # the booted simulator
#   DEVICE=<udid> examples/hello-ios/run-sim.sh   # that one, booted if need be
#   BUNDLE_ONLY=1 examples/hello-ios/run-sim.sh   # just print the .app's path
#
# Extra arguments go to cargo (e.g. --release).
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
DEVICE="${DEVICE:-booted}"
BUNDLE_ID=dev.rinch.hello-ios
# A deployment target of our own: cc and the linker otherwise use the SDK's.
export IPHONEOS_DEPLOYMENT_TARGET="${IPHONEOS_DEPLOYMENT_TARGET:-15.0}"

# The simulator runs the Mac's own architecture.
case "$(uname -m)" in
    arm64) TARGET=aarch64-apple-ios-sim ;;
    *) TARGET=x86_64-apple-ios ;;
esac

PROFILE=debug
for arg in "$@"; do
    [[ "$arg" == --release ]] && PROFILE=release
done

cd "$ROOT"
cargo build -p hello-ios --target "$TARGET" "$@"

OUT="${CARGO_TARGET_DIR:-$ROOT/target}/$TARGET/$PROFILE"
APP="$OUT/HelloIos.app"
mkdir -p "$APP"
cp "$OUT/hello-ios" "$APP/hello-ios"
cp "$HERE/Info.plist" "$APP/Info.plist"
codesign --force --sign - "$APP"
echo "$APP"

if [[ -n "${BUNDLE_ONLY:-}" ]]; then
    exit 0
fi
if [[ "$DEVICE" != booted ]]; then
    xcrun simctl bootstatus "$DEVICE" -b
fi
xcrun simctl install "$DEVICE" "$APP"
xcrun simctl launch --console-pty "$DEVICE" "$BUNDLE_ID"
