#!/bin/bash
# Run once from the unpacked folder: lets you use the dongle, and adds the app to your menu.
#   ./setup-linux.sh --always-on       also run it all the time, for other devices on your network
#   ./setup-linux.sh --not-always-on   stop doing that
set -euo pipefail
cd "$(dirname "$0")"
folder=$PWD
service=plane-ship-tracker.service
option=${1:-}
case "$option" in
  "" | --always-on | --not-always-on) ;;
  *) sed -n '2,4s/^# *//p' "$0"; exit 1 ;;
esac
if [ "$(id -u)" = 0 ]; then
  echo "Run this as your normal user, without sudo. It asks for your password when needed."
  exit 1
fi

if [ "$option" = --not-always-on ]; then
  sudo systemctl disable --now "$service"
  sudo rm -f "/etc/systemd/system/$service"
  sudo systemctl daemon-reload
  echo "Stopped. It will no longer start by itself."
  exit
fi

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

if [ "$option" = --always-on ]; then
  group=
  if getent group plugdev >/dev/null; then group="SupplementaryGroups=plugdev"; fi
  sudo tee "/etc/systemd/system/$service" >/dev/null <<UNIT
[Unit]
Description=Plane and Ship Tracker
Wants=network-online.target
After=network-online.target

[Service]
User=$(id -un)
$group
ExecStart="$folder/plane-ship-tracker" share
Restart=always
RestartSec=10
NoNewPrivileges=yes

[Install]
WantedBy=multi-user.target
UNIT
  sudo systemctl daemon-reload
  sudo systemctl enable "$service"
  sudo systemctl restart "$service"
  sleep 3
  if ! systemctl is-active --quiet "$service"; then
    echo "It did not start:"
    sudo journalctl -u "$service" -n 15 --no-pager
    exit 1
  fi
  echo
  echo "Running now, and each time this computer starts."
  echo "Unplug the dongle and plug it back in. Then, on another device on your network, open:"
  echo "  http://$(hostname).local:8080"
  for address in $(hostname -I); do
    case "$address" in *:*) ;; *) echo "  http://$address:8080" ;; esac
  done
  echo "Anyone on your network can open it. To stop: ./setup-linux.sh --not-always-on"
else
  echo "Done. Unplug the dongle and plug it back in, then start the app from your menu."
fi
echo "Run this again if you move the folder."
