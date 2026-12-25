Live aircraft (ADS-B) and ships (AIS) on a map, from a cheap RTL-SDR dongle.

**New in 0.2: feed tracking sites**
- Pass aircraft on to FlightAware and others, through their own feeder programs such as PiAware.
- Send ships to sites such as AISHub.
- The User Guide has a new step-by-step section on setting up a Raspberry Pi station.

Feeding is off until you turn it on, under **Tools**. To update, replace the old version with the new one; your settings are kept.
On Linux or a Raspberry Pi, run `./setup-linux.sh` again, with `--always-on` if you used it before.

| Your computer | Download |
|---|---|
| Mac, Apple silicon or Intel | `plane-ship-tracker-macos.zip` |
| Windows 10 or 11, 64-bit | `plane-ship-tracker-windows-x64.zip` |
| Linux, 64-bit Intel or AMD | `plane-ship-tracker-linux-x86_64.tar.gz` |
| Raspberry Pi 4 or 5, 64-bit system | `plane-ship-tracker-raspberry-pi.tar.gz` |

The User Guide (PDF) is inside each download and covers installing it step by step.

**First start:** Windows needs the WinUSB driver once. Linux and the Raspberry Pi need `./setup-linux.sh` once.
The programs are not signed, so a Mac or Windows asks you to confirm the first time.

**Known limits:** two dongles at once has been tested with one real dongle and a recording, not yet with two.
Feeding has been tested with FlightAware, but not yet with other sites or with ships.
The Intel Mac version has not been tried on an Intel Mac.

For interest only: never use it for navigation, collision avoidance or flying.
