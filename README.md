<p align="center">
  <img src="assets/icon-256.png" width="160" alt="Plane and Ship Tracker icon">
</p>

<h1 align="center">Plane &amp; Ship Tracker</h1>

<p align="center">
  <b>See the aircraft and ships around you on a live map, from a cheap RTL-SDR USB dongle.</b><br>
  For Mac, Windows, Linux and Raspberry Pi. One download, no other SDR software needed.
</p>

<p align="center">
  <a href="https://github.com/Astro-Pete/plane-ship-tracker/releases/latest"><b>Download</b></a> ·
  <a href="docs/user-guide/Plane%20and%20Ship%20Tracker%20V0.6.0%20User%20Guide.pdf"><b>User Guide (PDF)</b></a> ·
  <a href="docs/Antenna%20lengths.txt"><b>Antenna lengths</b></a>
</p>

![The live map with aircraft coloured by altitude, ships by type, and range rings](docs/user-guide/assets/map-aircraft.jpg)

It receives the signals that aircraft (ADS-B, 1090 MHz) and ships (AIS, 162 MHz) send out themselves, decodes them
on your computer and shows them in your web browser. The decoders are its own, written in Rust.

## Features

- **Live map** with aircraft coloured by altitude and ships by type, their tracks, and range rings around your home.
- **Follow a target:** keep an aircraft or ship in the middle of the map, show its track alone, and hide the side panel for a
  larger map.
- **One dongle or two.** One can take turns between aircraft and ships; two receive both all the time.
- **Flight details:** airline, route, model, registration and owner, looked up from [adsbdb](https://www.adsbdb.com)
  and [Virtual Radar Server](https://github.com/vradarserver/standing-data). It picks the route that best fits how the
  aircraft is flying, and warns you when none does.
- **The real flight** for any aircraft you click, if you add your own FlightAware AeroAPI key, with a monthly limit. You can
  add another source of routes too.
- **Ship details:** name, type, status, destination, ETA and size, straight from the ship's own signal.
- **Filters and a full table:** search for `helicopter`, `airbus spain` or `fishing`.
- **Emergency alerts:** an aircraft squawking 7700, 7600 or 7500, or an active distress beacon at sea, gets a pulsing red ring and, if
  you like, an alarm sound. Emergencies are logged, along with ships in difficulty and safety messages, and the log downloads as a CSV
  file. This is for interest only: do not rely on it for safety.
- **History:** play back the last day or more on the map at up to 300 times speed, or download it as a CSV file. It stays on
  your computer, and can be turned off.
- **Signal display** with a spectrum, waterfall and automatic gain, to get the best from your antenna.
- **Reception test and antenna calculator**, to compare antennas and places.
- **Always on:** leave a Raspberry Pi by the antenna and open the map on any phone or computer at home.
- **Feeds tracking sites:** pass aircraft on to FlightAware and others through their own feeders, and ships to sites
  such as MarineTraffic. Off unless you turn it on.
- **Light and dark themes.**

| Ships in harbour | Spectrum and waterfall |
|---|---|
| ![Ships moored in a harbour, with their names](docs/user-guide/assets/map-ships.jpg) | ![Aircraft and ship signals on the waterfall](docs/user-guide/assets/signal.jpg) |
| **Everything in a table** | **Reception test, antenna lengths and feeding** |
| ![Aircraft and ships in the table](docs/user-guide/assets/table.png) | ![The Tools page](docs/user-guide/assets/tools.png) |
| **A larger map, with one track** | **Playing back the history** |
| ![The map with the side panel hidden and the details over it](docs/user-guide/assets/map-expanded.jpg) | ![An earlier time on the map, with the playback controls](docs/user-guide/assets/playback.jpg) |
| **A ship not under command** | **The emergency log** |
| ![A ship with an amber ring, and its details](docs/user-guide/assets/ship-notice.jpg) | ![The log, with a ship, a safety message and an aircraft emergency](docs/user-guide/assets/emergency-log.png) |

## What you need

- **An RTL-SDR dongle** with an R820T, R820T2, R860 or R828D tuner. Tested with the Nooelec NESDR SMArt v5 and,
  for aircraft, the FlightAware Pro Stick Plus; the RTL-SDR
  Blog V3 and V4 should work too. Airspy, HackRF and SDRplay do not.
- **An antenna.** A telescopic one does everything: about 6.5 cm for aircraft, 44 cm for ships, or 47 cm for both.
- **For ships**, a spot within about 10 to 40 miles of them, with a clear view of the water.

## Download

From the [latest release](https://github.com/Astro-Pete/plane-ship-tracker/releases/latest):

| Your computer | File | Before the first start |
|---|---|---|
| Mac, Apple silicon or Intel | `plane-ship-tracker-macos-v0.6.0.zip` | Open it, then allow it in **System Settings > Privacy & Security** |
| Windows 10 or 11, 64-bit | `plane-ship-tracker-windows-x64-v0.6.0.zip` | Install the WinUSB driver for the dongle with [Zadig](https://zadig.akeo.ie) |
| Linux, 64-bit Intel or AMD | `plane-ship-tracker-linux-x86_64-v0.6.0.tar.gz` | Run `./setup-linux.sh`, then replug the dongle |
| Raspberry Pi 4 or 5, 64-bit system | `plane-ship-tracker-raspberry-pi-v0.6.0.tar.gz` | Run `./setup-linux.sh`, then replug the dongle |

The [User Guide](docs/user-guide/Plane%20and%20Ship%20Tracker%20V0.6.0%20User%20Guide.pdf) takes you through each one. The programs are not signed, so a Mac or Windows
asks you to confirm the first time. With Zadig, take care to choose the dongle: it replaces the driver of whatever is
selected.

Then open the app. The map opens in your browser, and the app stops by itself 10 seconds after you close the page.

## Leave it running on a Raspberry Pi

```bash
./setup-linux.sh --always-on
```

It starts now and at every boot, and prints the addresses to open on your other devices. Anyone on your home network can
then see the map, including your saved location. Devices on the internet are refused. `--not-always-on` undoes it.

Section 5.6 of the User Guide goes through a whole Pi station step by step, including feeding FlightAware with PiAware.

## Privacy

Your location stays on your computer. The background map comes from OpenStreetMap, whose servers can see which area you
are viewing, and aircraft callsigns and addresses are sent to adsbdb, and callsigns to adsb.lol, to look them up. Ships are never looked up.
If you turn on feeding, the messages you receive are passed on, but not your location.

## Building it, and helping

You need [Rust](https://rustup.rs). [Developer notes](docs/DEVELOPING.md) cover the build scripts, terminal commands,
code layout and tests. Problems and ideas are welcome as [issues](https://github.com/Astro-Pete/plane-ship-tracker/issues);
please attach the log if something went wrong.

## Safety

This is for interest only. Never use it for navigation, collision avoidance or flying. Some aircraft and vessels send no
signal, and what others send can be wrong.

## Credits

[rtl-sdr-rs](https://github.com/ccostes/rtl-sdr-rs) controls the dongle and [nusb](https://github.com/kevinmehall/nusb)
handles USB; both are included with small fixes (see [vendor](vendor/README.md)). [Leaflet](https://leafletjs.com) draws
the map, with map data © [OpenStreetMap contributors](https://www.openstreetmap.org/copyright). The layout was inspired by
[ESPsoup](https://github.com/pit711/ESPsoup). Not affiliated with any of them.

## Licence

[GPL-3.0](LICENSE). You may use, change and share it; if you pass on a changed version, share its source under the same
licence. The libraries it includes keep their own licences, listed in
[THIRD-PARTY-LICENSES.txt](THIRD-PARTY-LICENSES.txt).
