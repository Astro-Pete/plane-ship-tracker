#!/bin/bash
# Builds dist/plane-ship-tracker-linux-<architecture>.tar.gz. Run on Linux with Rust installed.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --release
name="plane-ship-tracker-linux-$(uname -m)"
rm -rf "dist/$name"
mkdir -p "dist/$name"
cp target/release/plane-ship-tracker assets/{60-rtl-sdr.rules,setup-linux.sh,icon-256.png} README.md "dist/$name/"
tar -C dist -czf "dist/$name.tar.gz" "$name"
echo "Built dist/$name.tar.gz"
