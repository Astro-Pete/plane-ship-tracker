#!/bin/bash
# Builds dist/plane-ship-tracker-linux-x86_64.tar.gz, or on 64-bit ARM
# dist/plane-ship-tracker-raspberry-pi.tar.gz. Run on Linux with Rust installed.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --release
case "$(uname -m)" in
  aarch64) name=plane-ship-tracker-raspberry-pi ;;
  *) name="plane-ship-tracker-linux-$(uname -m)" ;;
esac
rm -rf "dist/$name"
mkdir -p "dist/$name"
cp target/release/plane-ship-tracker assets/{60-rtl-sdr.rules,setup-linux.sh,icon-256.png} LICENSE THIRD-PARTY-LICENSES.txt \
  docs/user-guide/*.pdf "docs/Antenna lengths.txt" "dist/$name/"
tar -C dist -czf "dist/$name.tar.gz" "$name"
echo "Built dist/$name.tar.gz"
