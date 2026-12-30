#!/bin/bash
# Records the phone demo. Usage: demo/phone/run.sh [output folder]. See README.md.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"; harness="$(cd "$here/../.." && pwd)"; device="${DEVICE:-iPhone 17}"
out="${1:-$harness/release/phone-demo}"; mkdir -p "$out"; out="$(cd "$out" && pwd)"
export DEVELOPER_DIR="${DEVELOPER_DIR:-/Applications/Xcode.app/Contents/Developer}"
work="$(mktemp -d)"; copy="$work/harness"; booted=
finish() { if [ -n "$booted" ]; then xcrun simctl uninstall "$device" com.ccxt.phone || true; xcrun simctl status_bar "$device" clear || true; xcrun simctl shutdown "$device" || true; fi; rm -rf "$work"; }
trap finish EXIT
# The changes for the demo go into a copy, never into the app itself.
mkdir "$copy"; rsync -a --exclude node_modules --exclude ios/build --exclude ios/build-device --exclude release --exclude dist "$harness/" "$copy/"
patch -s -d "$copy" -p1 < "$here/app.patch"; ln -s "$harness/node_modules" "$copy/node_modules"
(cd "$copy" && node build.mjs > /dev/null && xcodebuild -project ios/CCXT.xcodeproj -scheme CCXT -configuration Debug -destination 'generic/platform=iOS Simulator' -derivedDataPath ios/build ${PACKAGES:+-clonedSourcePackagesDirPath "$PACKAGES"} -quiet build ARCHS=arm64)
xcrun simctl boot "$device"; booted=1; xcrun simctl bootstatus "$device" > /dev/null # fails when it is in use, rather than take it over
xcrun simctl status_bar "$device" override --time 9:41 --batteryState charged --batteryLevel 100 --cellularBars 4 --wifiBars 3
"$harness/node_modules/.bin/tsx" "$here/record.mts" "$copy" "$work/rec"
(cd "$work/rec" && node "$here/compose.mjs" && cp demo.mp4 "$out/")
echo "$out/demo.mp4"
