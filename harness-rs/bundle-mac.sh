#!/bin/bash
# Builds dist/CCXT Harness RS.app. Extra arguments go to cargo, for example --features runtime_shaders on a Mac without Xcode.
set -euo pipefail
cd "$(dirname "$0")"
cargo build --release -p harness-app "$@"
app="dist/CCXT Harness RS.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp target/release/ccxt-harness-rs "$app/Contents/MacOS/"
cat > "$app/Contents/Info.plist" <<P
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>CCXT Harness RS</string>
  <key>CFBundleDisplayName</key><string>CCXT Harness RS</string>
  <key>CFBundleIdentifier</key><string>com.ccxt.harness-rs</string>
  <key>CFBundleExecutable</key><string>ccxt-harness-rs</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>0.1.0</string>
  <key>CFBundleVersion</key><string>1</string>
  <key>LSMinimumSystemVersion</key><string>12.0</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.finance</string>
  <key>NSHighResolutionCapable</key><true/>
</dict></plist>
P
# Signed for this computer only. Sharing it needs a developer certificate and notarization.
codesign --force --deep --sign - "$app"
du -sh "$app"
