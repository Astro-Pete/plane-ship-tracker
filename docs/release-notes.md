Live aircraft (ADS-B) and ships (AIS) on a map, from a cheap RTL-SDR dongle.

**Fixed in 0.5.1**
- With one dongle on **Both**, the signal meter no longer flips between one reading and two at each turn. Both stay in place, and the one waiting for its turn is greyed.
- The top bar no longer shifts as the signal numbers change.

**New in 0.5**
- **Follow a target.** Keeps the aircraft or ship you select in the middle of the map. Turn it on in **Settings**.
- **One track at a time.** **Settings** can show the track of the selected target only.
- **A larger map.** A button under the zoom buttons hides the side panel. Click something and its details open over the map.
- **A clearer signal meter.** With two dongles, aircraft and ships each have their own reading.
- **Fixed:** typing `united` in **Filter by anything** listed every flight to or from the United Kingdom or United States. It now finds United Airlines.

**New in 0.4**
- **Emergency alerts.** An aircraft squawking 7700 (emergency), 7600 (radio failure) or 7500 (unlawful interference) gets a pulsing red ring on the map and a banner, and an alarm sound if you turn it on in **Settings**, where you can also test it.
- **Emergency log.** They are all kept in **Tools**, across restarts, and download as a CSV file.
- **History.** The last day, or up to 7, is kept so that you can play it back on the map or download it as CSV. A busy day takes about 20 MB. Turn it off in **Tools** if you do not want it.
- **Choose the turns.** With one dongle on **Both**, set how long it listens for aircraft and for ships, from 5 to 300 seconds each.
- **Copy button** for the details of an aircraft or ship, to paste into another app.
- **A more responsive page.** Only what has changed is redrawn, so that clicks register first time and selected text stays selected.
- **Check for updates** in **Tools**, when you ask or once a day. The daily check is off unless you turn it on.
- **MLAT with FlightAware.** Messages are now timed finely enough for FlightAware to use your station to locate aircraft that do not send a position. It needs a dongle that only receives aircraft. The User Guide shows how to turn it on.
- Automatic gain no longer interrupts reception when it makes a change.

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
| Mac, Apple silicon or Intel | `plane-ship-tracker-macos-v0.5.1.zip` |
| Windows 10 or 11, 64-bit | `plane-ship-tracker-windows-x64-v0.5.1.zip` |
| Linux, 64-bit Intel or AMD | `plane-ship-tracker-linux-x86_64-v0.5.1.tar.gz` |
| Raspberry Pi 4 or 5, 64-bit system | `plane-ship-tracker-raspberry-pi-v0.5.1.tar.gz` |

The User Guide (PDF) is inside each download and covers installing it step by step.

**First start:** Windows needs the WinUSB driver once. Linux and the Raspberry Pi need `./setup-linux.sh` once.
The programs are not signed, so a Mac or Windows asks you to confirm the first time.

**Tested with two dongles:** a FlightAware Pro Stick Plus on aircraft and a Nooelec NESDR SMArt v5 on ships, on a Raspberry Pi 4.
Feeding has been tested with FlightAware (aircraft) and MarineTraffic (ships), but not yet with other sites.
The Intel Mac version has not been tried on an Intel Mac.

For interest only: never use it for navigation, collision avoidance or flying.
