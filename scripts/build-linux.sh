#!/bin/bash
# Builds dist/plane-ship-tracker-linux-x86_64-v<version>.tar.gz, or on 64-bit ARM
# dist/plane-ship-tracker-raspberry-pi-v<version>.tar.gz. Run on Linux with Rust installed.
# The folder inside has no version, so that an update unpacks over the old one.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --release
case "$(uname -m)" in
  aarch64) name=plane-ship-tracker-raspberry-pi ;;
  *) name="plane-ship-tracker-linux-$(uname -m)" ;;
esac
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
rm -rf "dist/$name"
mkdir -p "dist/$name"
cp target/release/plane-ship-tracker assets/{60-rtl-sdr.rules,setup-linux.sh,icon-256.png} LICENSE THIRD-PARTY-LICENSES.txt \
  docs/user-guide/*.pdf "docs/Antenna lengths.txt" "dist/$name/"
tar -C dist -czf "dist/$name-v$version.tar.gz" "$name"
echo "Built dist/$name-v$version.tar.gz"
