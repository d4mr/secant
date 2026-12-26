#!/bin/sh
# Drive the demo app in the simulator with the UI tests in
# examples/demo/tests: taps, drags, typing on the software keyboard,
# rotation, the background. There is no Xcode project: this lays out the test
# runner Xcode would have built.
#
#   ios/test.sh [--release] [--udid UDID] [TEST...]
#
# Screenshots the tests keep go to out/ios-tests/, and with
# SECANT_KEEP_RECORDINGS=1 a recording of each test.
set -eu
cd "$(dirname "$0")/.."

release= udid=
while [ $# -gt 0 ]; do
  case $1 in
    --release) release=--release ;;
    --udid) udid=$2; shift ;;
    -*) echo "test.sh: no option $1" >&2; exit 2 ;;
    *) break ;;
  esac
  shift
done

ios/run.sh $release --build-only
target=${CARGO_TARGET_DIR:-$PWD/target}
products=$target/aarch64-apple-ios-sim/debug
[ -n "$release" ] && products=$target/aarch64-apple-ios-sim/release
if [ -z "$udid" ]; then
  udid=$(xcrun simctl list devices available | sed -n 's/^ *iPhone.*(\([0-9A-F-]\{36\}\)).*/\1/p' | head -1)
fi

platform=$(xcrun --sdk iphonesimulator --show-sdk-platform-path)
runner=$products/SecantDemoUITests-Runner.app
bundle=$runner/PlugIns/SecantDemoUITests.xctest
rm -rf "$runner"
cp -R "$platform/Developer/Library/Xcode/Agents/XCTRunner.app" "$runner"
mkdir -p "$bundle"
plutil -replace CFBundleIdentifier -string dev.secant.demo.uitests.xctrunner "$runner/Info.plist"
plutil -replace CFBundleExecutable -string XCTRunner "$runner/Info.plist"
cat > "$bundle/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
	<key>CFBundleExecutable</key><string>SecantDemoUITests</string>
	<key>CFBundleIdentifier</key><string>dev.secant.demo.uitests</string>
	<key>CFBundleName</key><string>SecantDemoUITests</string>
	<key>CFBundlePackageType</key><string>BNDL</string>
	<key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
</dict></plist>
PLIST
xcrun --sdk iphonesimulator swiftc -swift-version 5 -target arm64-apple-ios26.0-simulator -module-name SecantDemoUITests \
  -emit-library -Xlinker -bundle -F "$platform/Developer/Library/Frameworks" -I "$platform/Developer/usr/lib" \
  -L "$platform/Developer/usr/lib" -framework XCTest -framework XCUIAutomation -lXCTestSwiftSupport \
  ios/examples/demo/tests/UITests.swift -o "$bundle/SecantDemoUITests"
codesign --force --sign - --timestamp=none "$bundle" 2>/dev/null
codesign --force --sign - --timestamp=none "$runner" 2>/dev/null

run=$products/SecantDemo.xctestrun
recordings=deleteOnSuccess
[ -n "${SECANT_KEEP_RECORDINGS:-}" ] && recordings=keepAlways
cat > "$run" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
	<key>__xctestrun_metadata__</key><dict><key>FormatVersion</key><integer>1</integer></dict>
	<key>SecantDemoUITests</key><dict>
		<key>TestHostPath</key><string>__TESTROOT__/SecantDemoUITests-Runner.app</string>
		<key>TestHostBundleIdentifier</key><string>dev.secant.demo.uitests.xctrunner</string>
		<key>TestBundlePath</key><string>__TESTHOST__/PlugIns/SecantDemoUITests.xctest</string>
		<key>UITargetAppPath</key><string>__TESTROOT__/SecantDemo.app</string>
		<key>UITargetAppBundleIdentifier</key><string>dev.secant.demo</string>
		<key>DependentProductPaths</key><array>
			<string>__TESTROOT__/SecantDemo.app</string>
			<string>__TESTROOT__/SecantDemoUITests-Runner.app</string>
		</array>
		<key>ProductModuleName</key><string>SecantDemoUITests</string>
		<key>IsUITestBundle</key><true/>
		<key>IsXCTRunnerHostedTestBundle</key><true/>
		<key>SystemAttachmentLifetime</key><string>RECORDINGS</string>
		<key>UserAttachmentLifetime</key><string>keepAlways</string>
		<key>TestingEnvironmentVariables</key><dict>
			<key>DYLD_FRAMEWORK_PATH</key><string>__PLATFORMS__/iPhoneSimulator.platform/Developer/Library/Frameworks:__PLATFORMS__/iPhoneSimulator.platform/Developer/Library/PrivateFrameworks</string>
			<key>DYLD_LIBRARY_PATH</key><string>__PLATFORMS__/iPhoneSimulator.platform/Developer/usr/lib</string>
		</dict>
	</dict>
</dict></plist>
PLIST

sed -i '' "s/RECORDINGS/$recordings/" "$run"

results=$PWD/out/ios-tests
rm -rf "$results"
mkdir -p "$results"
only=
for test in "$@"; do only="$only -only-testing:SecantDemoUITests/UITests/$test"; done
status=0
# shellcheck disable=SC2086
xcodebuild test-without-building -xctestrun "$run" -destination "id=$udid" -parallel-testing-enabled NO \
  -resultBundlePath "$results/results.xcresult" $only > "$results/log.txt" 2>&1 || status=$?
grep -E "error:|^Test Case.*(passed|failed)|Executed" "$results/log.txt" || tail -20 "$results/log.txt"
errors=$(xcrun simctl get_app_container "$udid" dev.secant.demo data 2>/dev/null || true)/Documents/errors.txt
grep "^frames:" "$errors" 2>/dev/null || true
grep -A40 "^demo:\|panicked" "$errors" 2>/dev/null || true
xcrun xcresulttool export attachments --path "$results/results.xcresult" --output-path "$results" >/dev/null 2>&1 || true
exit $status
