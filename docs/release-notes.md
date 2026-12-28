Live aircraft (ADS-B) and ships (AIS) on a map, from a cheap RTL-SDR dongle.

**Fixed in 0.3.1**
- If you send ships to a tracking site, please update. Now and then, radio noise passed the checksum by chance and was sent on as a ship message. Now only what the map would believe is sent.
- Sending ships has now been tested with MarineTraffic. The User Guide shows how to check what is being sent.
- The version is now at the bottom of the **Tools** page, and in the name of each download.

**New in 0.3: better flight routes**
- Origins and destinations now come from two free databases. The app shows the one that best fits where the aircraft is, its direction and whether it is climbing or descending, and says so when it is not certain.
- Flights with several legs show the leg being flown.
- Click an aircraft to look up the flight it is really making, with your own FlightAware AeroAPI key. You set a monthly limit, so that it can stay within FlightAware's free allowance.
- You can add another source of routes yourself.
- The Tools page has a tidier layout.

These are all under **Tools**. The FlightAware lookup is off until you add a key.

To update, replace the old version with the new one; your settings are kept.
On Linux or a Raspberry Pi, run `./setup-linux.sh` again, with `--always-on` if you used it before.

| Your computer | Download |
|---|---|
| Mac, Apple silicon or Intel | `plane-ship-tracker-macos-v0.3.1.zip` |
| Windows 10 or 11, 64-bit | `plane-ship-tracker-windows-x64-v0.3.1.zip` |
| Linux, 64-bit Intel or AMD | `plane-ship-tracker-linux-x86_64-v0.3.1.tar.gz` |
| Raspberry Pi 4 or 5, 64-bit system | `plane-ship-tracker-raspberry-pi-v0.3.1.tar.gz` |

The User Guide (PDF) is inside each download and covers installing it step by step.

**First start:** Windows needs the WinUSB driver once. Linux and the Raspberry Pi need `./setup-linux.sh` once.
The programs are not signed, so a Mac or Windows asks you to confirm the first time.

**Known limits:** two dongles at once has been tested with one real dongle and a recording, not yet with two.
Feeding has been tested with FlightAware (aircraft) and MarineTraffic (ships), but not yet with other sites.
The Intel Mac version has not been tried on an Intel Mac.

For interest only: never use it for navigation, collision avoidance or flying.
