#!/bin/sh
# Build the demo app for iPhone, and run it in the simulator.
#
#   ios/run.sh                         build, install, launch, screenshot
#   ios/run.sh --release -- -screen page -focus
#   ios/run.sh --device                build for a phone; signs and installs nothing
#
#   --release        the optimised build: the one to measure
#   --udid UDID      which simulator (default: the first iPhone; booted if it
#                    is not, without opening Simulator.app)
#   --shot FILE      where the screenshot goes (default: out/ios.png)
#   --wait SECONDS   how long to let it run before the screenshot (default: 3)
#   --build-only     stop once the app is built
#   -- ...           arguments for the app (see examples/demo/App.swift)
#
# SECANT_IOS_CARGO_FLAGS is added to the cargo command. SECANT_IOS_LINK_FLAGS
# takes the place of -dead_strip in the final link. What the app prints goes to out/ios.log, its errors to Documents/errors.txt
# in its container.
set -eu
cd "$(dirname "$0")/.."

device= release= udid= shot=out/ios.png wait=3 build_only=
while [ $# -gt 0 ]; do
  case $1 in
    --device) device=1 build_only=1 ;;
    --release) release=1 ;;
    --udid) udid=$2; shift ;;
    --shot) shot=$2; shift ;;
    --wait) wait=$2; shift ;;
    --build-only) build_only=1 ;;
    --) shift; break ;;
    *) echo "run.sh: no option $1" >&2; exit 2 ;;
  esac
  shift
done

bundle=dev.secant.demo
minimum=26.0
target=${CARGO_TARGET_DIR:-target}
if [ -n "$device" ]; then
  triple=aarch64-apple-ios sdk=iphoneos swift_target=arm64-apple-ios$minimum
else
  triple=aarch64-apple-ios-sim sdk=iphonesimulator swift_target=arm64-apple-ios$minimum-simulator
fi
profile=debug
[ -n "$release" ] && profile=release

export IPHONEOS_DEPLOYMENT_TARGET=$minimum
# shellcheck disable=SC2086
cargo build -j "${SECANT_JOBS:-4}" -p secant-ios --example demo --target $triple ${release:+--release} ${SECANT_IOS_CARGO_FLAGS:-}

app=$target/$triple/$profile/SecantDemo.app
rm -rf "$app"
mkdir -p "$app" out
cp ios/examples/demo/Info.plist "$app/Info.plist"
# shellcheck disable=SC2086
xcrun --sdk $sdk swiftc -swift-version 5 -parse-as-library -O -module-name SecantDemo -target $swift_target \
  -import-objc-header ios/examples/demo/demo.h ios/examples/demo/App.swift \
  "$target/$triple/$profile/examples/libdemo.a" \
  -framework UIKit -framework WebKit -framework QuartzCore -framework Metal -framework CoreText \
  -framework CoreGraphics -framework IOSurface -lc++ \
  ${SECANT_IOS_LINK_FLAGS:--Xlinker -dead_strip} -o "$app/SecantDemo"
echo "built $app"
[ -n "$device" ] && exit 0
# Signed to run on this machine's simulators only.
codesign --force --sign - --timestamp=none "$app" 2>/dev/null
[ -n "$build_only" ] && exit 0

if [ -z "$udid" ]; then
  udid=$(xcrun simctl list devices available | sed -n 's/^ *iPhone.*(\([0-9A-F-]\{36\}\)).*/\1/p' | head -1)
fi
xcrun simctl bootstatus "$udid" -b >/dev/null
xcrun simctl terminate "$udid" $bundle 2>/dev/null || true
xcrun simctl install "$udid" "$app"
log=$PWD/out/ios.log
: > "$log"
xcrun simctl launch --stdout="$log" "$udid" $bundle "$@"
sleep "$wait"
xcrun simctl io "$udid" screenshot "$shot" 2>/dev/null
cat "$log" "$(xcrun simctl get_app_container "$udid" $bundle data)/Documents/errors.txt"
echo "screenshot: $shot"
running=$(xcrun simctl spawn "$udid" launchctl list | grep "$bundle" || true)
if [ -z "$running" ]; then
  echo "run.sh: the app is gone; its last words are above" >&2
  exit 1
fi
