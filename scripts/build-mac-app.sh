#!/bin/bash
# Builds "dist/Plane and Ship Tracker.app". With --release, for both kinds of Mac, and zipped with the guide.
set -euo pipefail
cd "$(dirname "$0")/.."
if [ "${1:-}" = --release ]; then
  export MACOSX_DEPLOYMENT_TARGET=11.0
  targets=(aarch64-apple-darwin x86_64-apple-darwin)
  rustup target add "${targets[@]}"
  for t in "${targets[@]}"; do cargo build --release --target "$t"; done
  programs=("${targets[@]/%//release/plane-ship-tracker}")
  programs=("${programs[@]/#/target/}")
else
  cargo build --release
  programs=(target/release/plane-ship-tracker)
fi
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
app="dist/Plane and Ship Tracker.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
lipo -create "${programs[@]}" -output "$app/Contents/MacOS/plane-ship-tracker"
cp assets/icon.icns LICENSE THIRD-PARTY-LICENSES.txt "$app/Contents/Resources/"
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
if [ "${1:-}" = --release ]; then
  name=plane-ship-tracker-macos
  zip="dist/$name-v$version.zip"
  rm -rf "dist/$name" "$zip"
  mkdir "dist/$name"
  cp -R "$app" "dist/$name/"
  cp LICENSE THIRD-PARTY-LICENSES.txt docs/user-guide/*.pdf "docs/Antenna lengths.txt" "dist/$name/"
  ditto -c -k --norsrc --noextattr --keepParent "dist/$name" "$zip"
  echo "Built $zip"
fi
