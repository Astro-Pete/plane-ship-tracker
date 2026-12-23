#!/bin/bash
# Run once from the unpacked folder: lets you use the dongle, and adds the app to your menu.
set -euo pipefail
cd "$(dirname "$0")"
folder=$PWD
echo "Allowing access to RTL-SDR dongles (this needs your password)"
sudo install -m 644 60-rtl-sdr.rules /etc/udev/rules.d/
sudo udevadm control --reload
menu="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
mkdir -p "$menu"
cat > "$menu/plane-ship-tracker.desktop" <<ENTRY
[Desktop Entry]
Type=Application
Name=Plane and Ship Tracker
Comment=Live map of aircraft and ships from RTL-SDR dongles
Exec="$folder/plane-ship-tracker" app
Icon=$folder/icon-256.png
Terminal=false
Categories=Network;HamRadio;
ENTRY
echo "Done. Unplug the dongle and plug it back in, then start the app from your menu."
echo "Run this again if you move the folder."
