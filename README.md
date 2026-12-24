# Plane and Ship Tracker

Receives aircraft (ADS-B / Mode S, 1090 MHz) and ships (AIS, 162 MHz) with an RTL-SDR
dongle, and shows them on a live map and in a table. Written in Rust, with its own
decoders; no other SDR software is needed.

**[User Guide (PDF)](docs/user-guide/Plane%20and%20Ship%20Tracker%20V0.1%20User%20Guide.pdf)**: installing, using the map, filters, two dongles and troubleshooting.

## Mac app

```bash
./scripts/build-mac-app.sh
```

This builds `dist/Plane and Ship Tracker.app`, which you can move to Applications.
Double-click it to start the tracker in the background and open the map in your browser.
It stops 10 seconds after you close the last map page; switching to another tab does not
stop it. If no page opens within a minute, it stops as well. Opening the app again while
it is running just opens another map page.

### One dongle or two

With one dongle, **Aircraft** and **Ships** at the top choose what to receive.
Each has its own best antenna, so change that too. **Both** takes turns: 10 seconds on aircraft,
then 20 on ships. Everything heard stays listed between turns, and aircraft are moved along their
last known course until they are heard again, for up to a minute. One antenna about 47 cm long
suits both; see [Antenna lengths](docs/Antenna%20lengths.txt). The app starts with whichever you
used last.

With two dongles, one receives aircraft and the other ships, all the time. **Both**
shows them together, and the page shows which dongle does what. If the antennas are the other way round, click
**Swap dongles** on the **Device** page; the choice is remembered. A second dongle can be plugged in at any time. If one
drops out, the other carries on, and after 30 seconds without it the app goes back to working with
one.

Dongles are told apart by serial number. Two with the same serial number still work, but may
change places when replugged, so check the antennas or give one a new number with `rtl_eeprom`.

Any RTL-SDR dongle with an R820T, R820T2, R860 or R828D tuner should work.

It uses the first free port from 8080 to 8089. Problems are logged to `~/Library/Logs/Plane and Ship Tracker.log`. It is built for this type of Mac
and is not notarised, so another Mac may refuse to open it.

## Windows, Linux and Raspberry Pi

GitHub builds them on every push to `main`. Open the latest run under **Actions**, and download
`plane-ship-tracker-windows-x64`, `plane-ship-tracker-linux-x86_64` or
`plane-ship-tracker-raspberry-pi` (64-bit Raspberry Pi OS, Bookworm or newer) from its
**Artifacts**. To build one yourself, run the script on that system with Rust installed:

```bash
./scripts/build-linux.sh
```

```powershell
powershell -ExecutionPolicy Bypass -File scripts\build-windows.ps1
```

They work like the Mac app: the map opens in your browser, and the tracker stops when you close it.
All are tested automatically. Windows, Linux and a Raspberry Pi 5 have also been
used with a dongle.

**Windows:** the dongle needs the WinUSB driver. Run [Zadig](https://zadig.akeo.ie), tick
**Options > List All Devices**, choose **Bulk-In, Interface (Interface 0)** and install **WinUSB**.
Take care to choose the dongle, as this replaces the driver of whatever is selected. Then
double-click `plane-ship-tracker.exe`. It is not signed, so SmartScreen may ask you to confirm.
The log is in `%LOCALAPPDATA%\plane-ship-tracker`.

**Linux and Raspberry Pi:** run the setup once, which lets your user open the dongle and adds the app to your
menu, then replug the dongle:

```bash
./setup-linux.sh
```

Start it from the menu, or with `./plane-ship-tracker`. It takes the dongle from the kernel's TV driver by itself. If it
still says the interface is busy, another SDR program is probably running. The log is in
`~/.local/share/plane-ship-tracker`.

## Always on, for your home network

On a Raspberry Pi or other Linux computer, this starts the tracker now and at every boot, and
lets other devices on your network open the map at the addresses it prints:

```bash
./setup-linux.sh --always-on
```

`--not-always-on` undoes it. On any system, `plane-ship-tracker share` does the same until you
stop it. Anyone on your network can then see the map, including your saved location, and change
what is received. Devices on the internet are refused (`src/access.rs`).

## Run from the terminal

```bash
cargo run --release -- aircraft
```

Your location gives distances and places aircraft on the ground. Set it on the map
(below), or for a single run with:

```bash
cargo run --release -- aircraft --lat 51.50 --lon -0.12
```

### Map

```bash
cargo run --release -- aircraft --map
```

Then open <http://localhost:8080>. The page needs an internet connection for the
OpenStreetMap background, and is only reachable from this computer. Use `--port` if
8080 is taken. Colours show altitude; click an aircraft for
its details. Lines show where each one has been since it was first picked up.

To mark your receiver, open **Tools**, click **Set my location** and then the map. It adds 50, 100 and
150 nm range rings, fills in distances, and is remembered for next time (in
`~/Library/Application Support/plane-ship-tracker/receiver.json`).

Flight numbers, origins and destinations are looked up by sending each airline callsign to
the free [adsbdb.com](https://www.adsbdb.com) service, at most one lookup a second while the
page is visible. Aircraft do not
broadcast their route, so this is the usual route for that callsign and can be missing or
out of date. The details warn when an aircraft is well off that route, or flying away from the
destination, as when one number covers several legs. Many airlines fly under callsigns that differ from the ticket number (such as
RYR34VE); the flight number then shows as "not known".

The same service supplies the model, registration and owner from the aircraft's address.
Icons show the kind of aircraft: airliner, light aeroplane, helicopter, glider, balloon and
so on. Common models are recognised from the lookup; otherwise the icon follows the category
the aircraft broadcasts.

Filter by anything in the search box, or open **More filters** for callsign, airline, origin,
destination, aircraft type, kind, registration, owner, squawk and altitude. Airports match on
city, code or country. Filters apply to the map, the side list and the table.

The toolbar opens:

- **Table**: every value for every aircraft. Click a heading to sort.
- **Signal**: a live spectrum and waterfall, to see what the antenna is picking up, with a gain slider and
  automatic gain for each band.
- **Tools**: your location, a one-minute reception test and an antenna length calculator.
- **Device**: the dongle in use and what it is doing.
- **Settings**: light or dark theme, and what the map shows. Kept separately in each browser.

The same page shows ships when started as an app, coloured by type, with 10, 20 and 30 nm rings and
their own filters (name, type, status, destination, callsign, MMSI, station and speed). Zoom in
to see every ship's name, or point at one. Everything about a ship comes from the ship itself;
nothing is looked up online.

### Terminal table

Keys: `q` quit, `s` change sort order, up/down scroll. Grey rows have not been heard
for 15 seconds; red rows are signalling an emergency. `*` marks airspeed instead of
ground speed. Widen the window to see more columns.

## Ships

```bash
cargo run --release -- ships --duration 420
```

Prints ships in the terminal; the app shows them on the map. Listens to both AIS channels (161.975 and 162.025 MHz), prints each message, and lists the
ships heard at the end. Use an antenna suited to 162 MHz (elements about 45 cm long).
Positions arrive every few seconds to three minutes, but names, types and destinations only
every six minutes. Crews set the status and
destination by hand, so they can be out of date. It takes the same
`--device`, `--gain`, `--ppm`, `--duration`, `--record` and `--file` options as below;
aircraft and ship recordings are not interchangeable.

## Options

| Option | Purpose |
|---|---|
| `--device <serial or index>` | Choose a dongle; list them with the `devices` command |
| `--gain max\|auto\|<dB>` | Tuner gain (default `max`) |
| `--ppm <n>` | Frequency correction |
| `--expire <seconds>` | Drop aircraft not heard for this long (default 120) |
| `--map`, `--port <n>` | Serve the live map (default port 8080) |
| `--plain` | One line per message instead of the table |
| `--duration <seconds>` | Stop automatically |
| `--record <file>` | Also save raw samples (about 290 MB per minute) |
| `--file <file>` | Replay a recording |

To compare antennas, run this with each one and compare the totals it prints.
Traffic varies, so repeat it a few times:

```bash
cargo run --release -- aircraft --plain --duration 60 > /dev/null
```

Only one program can use a dongle at a time. If the dongle drops out or is unplugged, the
app keeps running and reconnects when it returns.

## Layout

- `src/radio.rs`: dongles and recordings
- `src/receiver.rs`: runs a dongle and its decoder, and reconnects
- `src/aircraft/demod.rs`: samples to checked frames
- `src/aircraft/message.rs`: frame contents
- `src/aircraft/cpr.rs`: position decoding
- `src/aircraft/tracker.rs`: one record per aircraft
- `src/ships/`: the same steps for ships (samples, messages, one record per ship)
- `src/ui.rs`: live table
- `vendor/`: two USB libraries with fixes for Windows and Linux
- `src/settings.rs`: saved receiver location, view and dongle choices
- `src/spectrum.rs`: measures the band for the signal display, while a page is open
- `src/station.rs`: shares out one or two dongles
- `src/launcher.rs`, `src/presence.rs`: starting by double-click, and stopping when the page closes
- `src/map.rs`, `assets/map.html`: map server and page

## Tests

```bash
cargo test --release
```

To try two dongles with only one, replay a recording of the other band as a pretend dongle. Make
the recordings with `--record`; add `--no-real` to use no dongle at all,
or `--one` for a single pretend dongle taking turns:

```bash
cargo run --release --example pretend_dongle -- aircraft.iq ships.iq
```
