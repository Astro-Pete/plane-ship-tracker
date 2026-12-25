# Developer notes

How to run, test and find your way around the code. To use the app, see the [README](../README.md).

## Building the apps

| System | Command | Makes |
|---|---|---|
| Mac | `./scripts/build-mac-app.sh` | `dist/Plane and Ship Tracker.app` (add `--release` for Apple silicon and Intel, zipped) |
| Linux, Raspberry Pi | `./scripts/build-linux.sh` | `dist/*.tar.gz` |
| Windows | `powershell -ExecutionPolicy Bypass -File scripts\build-windows.ps1` | `dist\*.zip` |

GitHub builds and tests all four on every push to `main`. Pushing a tag such as `v0.1.0` also publishes
them as a release, using `docs/release-notes.md`. After changing dependencies, run
`python3 scripts/make-notices.py` to refresh `THIRD-PARTY-LICENSES.txt`.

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
- `src/feed.rs`: passes messages on to feeders (Beast over TCP) and ship sites (NMEA over UDP)
- `src/gain.rs`: gain sliders and automatic gain
- `src/access.rs`: who may open the map
- `src/log.rs`: timed messages for the log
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
