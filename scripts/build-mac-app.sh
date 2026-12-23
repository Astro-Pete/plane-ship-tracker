#!/bin/bash
# Builds "dist/Plane and Ship Tracker.app".
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --release
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
app="dist/Plane and Ship Tracker.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp target/release/plane-ship-tracker "$app/Contents/MacOS/"
cp assets/icon.icns "$app/Contents/Resources/"
# LSUIElement: the launcher only runs for a moment, so it needs no Dock icon.
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>Plane and Ship Tracker</string>
  <key>CFBundleIdentifier</key><string>local.plane-ship-tracker</string>
  <key>CFBundleExecutable</key><string>plane-ship-tracker</string>
  <key>CFBundleIconFile</key><string>icon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>LSUIElement</key><true/>
</dict>
</plist>
PLIST
codesign --force --sign - "$app"
echo "Built $app"
