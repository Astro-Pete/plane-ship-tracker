<!--
File: Plane and Ship Tracker User Guide.md
Description: User guide for Plane and Ship Tracker (source of the PDF; tools/generate_user_guide_pdf.py builds it)
Created: 2026-12-23 22:05 (UTC)
Last modified: 2027-01-01 11:45 (UTC)
Change log:
  2027-01-01 11:45 - Version 0.6: distress beacons, ships in difficulty and safety messages (7.3, 7.6)
  2026-12-31 15:40 - Version 0.5.1: steadier signal meter (12.3)
  2026-12-31 12:16 - Version 0.5: following a target and single tracks (7.4, 7.5), hiding the side panel (7.1), countries in filters (9), signal meter (12.3)
  2026-12-30 10:28 - Version 0.4: emergencies (7.6), history (7.7), turn lengths (11.1), MLAT (5.8)
  2026-12-28 11:52 - Version 0.3.1: ship feeding proven with MarineTraffic (5.7), checking a feed (14.4), version in Tools and download names
  2026-12-26 11:06 - Version 0.3: two route databases (8.1), FlightAware lookups (8.3), your own source (8.4)
  2026-12-25 12:26 - Version 0.2: Pi station step by step (5.6), feeding other sites (5.7)
  2026-12-24 16:49 - Public release: downloads, Mac section, tips (12.6), log location, licence
  2026-12-23 23:15 - Always-on network mode (section 5.5; also 5.4, 13, 14.2 and 14.3)
  2026-12-23 22:45 - Raspberry Pi (sections 1, 2.3, 5.1, 5.4)
  2026-12-23 22:30 - Screenshots of the map, details and table
  2026-12-23 22:05 - Version 0.1: first guide
-->

# Plane and Ship Tracker — User Guide

Version: 0.6.0

---

## 1. What Plane and Ship Tracker Does

Plane and Ship Tracker shows the **aircraft** and **ships** around you on a live map. It receives their own radio signals with a small USB radio, an **RTL-SDR dongle**, and works out who they are, where they are and where they are going.

It runs on a Mac, a Windows PC, a Linux computer or a Raspberry Pi. The app works in the background and the map opens in your web browser.

| | Aircraft | Ships |
|---|---|---|
| Signal | ADS-B | AIS |
| Frequency | 1090 MHz | 161.975 and 162.025 MHz |
| What is sent | Callsign, altitude, speed, track, position, squawk | Name, type, speed, course, position, destination, size |
| Typical range | Often 100 miles or more | About 10 to 40 miles, so you need to be near the coast or a busy river |

- **One dongle** receives aircraft or ships, or takes turns between them.
- **Two dongles** receive both all the time.

*Safety: this is for interest only. Never use it for navigation, collision avoidance or flying. Some aircraft and vessels send no signal, and what others send can be wrong.*

## 2. What You Need

### 2.1 The Dongle

Any RTL-SDR dongle with an **R820T, R820T2, R860 or R828D** tuner should work.

| Dongle | Works? |
|---|---|
| Nooelec NESDR SMArt v5 | Yes, tested with aircraft and ships |
| RTL-SDR Blog V3 and V4 | Should work |
| FlightAware Pro Stick | Should work, best for aircraft |
| FlightAware Pro Stick Plus | Yes, tested. Aircraft only: its built-in filter blocks ships |
| Nooelec NESDR XTR, and older sticks with E4000, FC0012, FC0013 or FC2580 tuners | No |
| Airspy, HackRF, SDRplay and LimeSDR | No, these are not RTL-SDR dongles |

### 2.2 The Antenna

Aircraft and ships need **different antennas**. If yours is telescopic, set its length to suit.

| Receiving | Length of each element | Notes |
|---|---|---|
| Aircraft | About 6.5 to 7 cm | Needs a clear view of the sky |
| Ships | About 45 cm | Needs a clear view of the water |

Keep the antenna **upright**, as high as you can, and outside or by a window. Height matters more than anything else (section 12).

### 2.3 The Computer

| | Mac | Windows | Linux |
|---|---|---|---|
| System | A recent macOS, on Apple silicon or Intel | Windows 10 or 11, 64-bit | 64-bit Intel or AMD with Ubuntu 22.04 or newer, or a Raspberry Pi (section 5.4) |
| Driver | None needed | WinUSB, installed once (section 3.2) | None, but `setup-linux.sh` once (section 5.2) |
| Other | Ready-made download | Ready-made download | Ready-made download |

You also need an internet connection for the background map, and for aircraft routes and owners. The radio signals are received without it.

## 3. Installing on Windows

### 3.1 The Download

1. Open the [latest release](https://github.com/Astro-Pete/plane-ship-tracker/releases/latest) on GitHub. No account is needed.
2. Under **Assets**, download **plane-ship-tracker-windows-x64-v0.6.0.zip**.
3. Right-click it, choose **Extract All**, and put the folder somewhere simple such as `C:\PlaneShipTracker`.

### 3.2 The WinUSB Driver (Once)

Windows normally treats the dongle as a TV receiver. The app needs Windows' general-purpose **WinUSB** driver instead.

1. Plug the dongle in. Close any other SDR program.
2. Download and run [Zadig](https://zadig.akeo.ie).
3. Choose **Options > List All Devices**.
4. In the list, choose **Bulk-In, Interface (Interface 0)**. It may show the dongle's name instead.
5. Check that the box on the right says **WinUSB**, and click **Replace Driver** or **Install Driver**.

**Take care to choose the dongle.** Zadig replaces the driver of whatever is selected, and choosing a keyboard or mouse would stop it working.

You may need to do this again if you move the dongle to a different USB port, or for a second dongle.

### 3.3 Starting It

Double-click **plane-ship-tracker.exe**. Windows SmartScreen may warn about an unrecognised app: click **More info**, then **Run anyway**. A small window appears for a moment, then the map opens in your browser.

## 4. Installing on a Mac

No dongle driver is needed.

### 4.1 The Download

1. Open the [latest release](https://github.com/Astro-Pete/plane-ship-tracker/releases/latest) on GitHub.
2. Under **Assets**, download **plane-ship-tracker-macos-v0.6.0.zip** and double-click it to unzip it.
3. Drag **Plane and Ship Tracker** to **Applications**.

### 4.2 Opening It the First Time

The app is not registered with Apple, so the Mac blocks it the first time.

1. Open the app. When the Mac says it could not be checked, click **Done**, not **Move to Trash**.
2. Open **System Settings > Privacy & Security** and scroll down to **Security**.
3. Next to the message about Plane and Ship Tracker, click **Open Anyway**, and confirm.

After that it opens normally. Only do this for a copy that you downloaded from the project's own page.

### 4.3 Building It Yourself

This needs the Xcode command line tools (`xcode-select --install`) and [Rust](https://rustup.rs). In the project's folder, run:

```
./scripts/build-mac-app.sh
```

This makes **Plane and Ship Tracker.app** in the `dist` folder. A copy you built yourself opens without the steps in 4.2.

## 5. Installing on Linux or a Raspberry Pi

### 5.1 The Download

Download **plane-ship-tracker-linux-x86_64-v0.6.0.tar.gz** from the [latest release](https://github.com/Astro-Pete/plane-ship-tracker/releases/latest), put it where you want to keep it, and unpack it there:

```
tar xzf plane-ship-tracker-linux-x86_64-v0.6.0.tar.gz
cd plane-ship-tracker-linux-x86_64
```

This version is for Intel and AMD computers. For a Raspberry Pi, see section 5.4.

### 5.2 Setting Linux Up (Once)

```
./setup-linux.sh
```

It asks for your password, lets you use the dongle without being an administrator, and adds the app to your menu. Then **unplug the dongle and plug it back in**. If you move the folder later, run it again.

### 5.3 Starting It

Start **Plane and Ship Tracker** from your menu, or run `./plane-ship-tracker` in its folder.

Linux has its own TV driver, which takes the dongle as soon as it is plugged in. The app takes it back by itself.

### 5.4 The Raspberry Pi

Use a Raspberry Pi 4 or 5 with the **64-bit** Raspberry Pi OS (Bookworm or newer) and its desktop. To check, run `uname -m` and `ldd --version` in a terminal: they should show `aarch64`, and 2.35 or higher.

1. Download **plane-ship-tracker-raspberry-pi-v0.6.0.tar.gz** from the [latest release](https://github.com/Astro-Pete/plane-ship-tracker/releases/latest), and put it where you want to keep it.
2. Unpack it there and run the setup:

```
tar xzf plane-ship-tracker-raspberry-pi-v0.6.0.tar.gz
cd plane-ship-tracker-raspberry-pi
./setup-linux.sh
```

3. Unplug the dongle and plug it back in, then start **Plane and Ship Tracker** from the menu.

The map opens in the Pi's own browser. To use the Pi without a screen and see the map on your other devices, set it to run all the time (section 5.5). Section 5.6 goes through a whole station, step by step.

Use the official power supply: a dongle can drop out if the Pi is short of power.

A Pi 4 receives without trouble but can be slow at drawing the map on its own screen. Turning off **Dark map with the dark theme** in **Settings** helps, and viewing it from another device helps most.

*Tested on a Raspberry Pi 4 and 5, on their own screens, and on the Pi 5 from other devices.*

### 5.5 Always On, for Your Whole Home

A Raspberry Pi, or any Linux computer, can sit near the antenna and run all the time, without a screen. You open the map from a phone, tablet or computer on the same home network. In the app's folder, run:

```
./setup-linux.sh --always-on
```

It starts now, and again whenever the Pi starts or if it ever stops by itself. Unplug the dongle and plug it back in the first time. The setup prints the addresses to open, such as:

- `http://raspberrypi.local:8080`, using the Pi's own name
- `http://192.168.1.20:8080`, using its number. Use this if the name does not work, as on some Android phones

Closing the map page does not stop it. To make it stop and no longer start by itself:

```
./setup-linux.sh --not-always-on
```

**Who can open it:** anyone on your home network can see the map, including your saved location, and can change what is received. Devices on the internet are refused. Do not open a port for it on your router: to see the map away from home, use a private VPN such as Tailscale.

**To update it**, unpack the new version in the same place and run `./setup-linux.sh --always-on` again.

On a Mac or Windows PC, the `share` command (section 13) does the same for as long as its window stays open. Close the normal map page first and wait 10 seconds, as only one copy can use the dongle. Windows may ask whether to allow it on your network: choose private networks only.

### 5.6 A Raspberry Pi Station, Step by Step

This sets up a Pi by the antenna that runs all the time, shows the map on your other devices and feeds FlightAware. It uses your present Raspberry Pi OS, so there is no need to wipe the Pi. If you do not want to feed FlightAware, stop after step 4.

**1. Unpack the tracker.** Download **plane-ship-tracker-raspberry-pi-v0.6.0.tar.gz** as in section 5.4. In the folder where you want to keep it:

```
tar xzf plane-ship-tracker-raspberry-pi-v0.6.0.tar.gz
cd plane-ship-tracker-raspberry-pi
```

**2. Set it to run all the time.** Then unplug the dongle and plug it back in:

```
./setup-linux.sh --always-on
```

**3. Open the map** on another device, at one of the addresses it prints.

**4. Set it up in the page.** Under **Tools**, choose **Set my location** and click where the antenna is. At the top, choose **Aircraft**, so that the feed has no gaps. Set the antenna for aircraft (section 2.2).

**5. Let feeders connect.** Under **Tools**, find **Feed tracking sites** and turn on **Let aircraft feeders connect**.

![The Feed tracking sites card, with one feeder connected.](assets/feed.png)

**6. Install PiAware**, FlightAware's feeder. The file name may be newer on [FlightAware's install page](https://www.flightaware.com/adsb/piaware/install):

```
wget https://www.flightaware.com/adsb/piaware/files/packages/pool/piaware/f/flightaware-apt-repository/flightaware-apt-repository_1.3_all.deb
sudo dpkg -i flightaware-apt-repository_1.3_all.deb
sudo apt update
sudo apt install piaware
```

Stop there. **Do not install dump1090-fa**, which FlightAware's page goes on to: it would take the dongle.

**7. Point PiAware at the tracker:**

```
sudo piaware-config receiver-type rtlsdr
sudo piaware-config allow-mlat no
sudo systemctl restart piaware
```

This type reads from port 30005 on the same Pi, which is where the tracker sends. PiAware may call the tracker "dump1090" in places.

**8. Check it.** After a minute or two, the card should show a connection and a rising number of messages. Then run:

```
piaware-status
```

It should say that PiAware is connected to FlightAware, and that the program on port 30005 is producing data. It is normal for **faup978** and the **mlat client** not to be running.

**9. Claim your station.** Sign in to FlightAware on the same home network and open [the claim page](https://www.flightaware.com/adsb/piaware/claim). It can stay empty even when everything works, for example with a VPN or Safari's Private Relay. If so, copy the feeder ID that `piaware-status` prints, and open this address with the ID on the end:

```
https://flightaware.com/adsb/piaware/claim/YOUR-FEEDER-ID
```

Keep that ID to yourself, as others could use it to claim your station or feed as you.

**10. Finish on FlightAware.** In **My ADS-B**, set the antenna's position and height, and choose how much of it others can see. **West of Greenwich, the longitude starts with a minus sign**, which is easy to miss: check that the pin lands on your roof.

Everything starts again by itself after a restart or a power cut. **To use the dongle for something else**, pause the tracker, and start it again afterwards:

```
sudo systemctl stop plane-ship-tracker
sudo systemctl start plane-ship-tracker
```

*Tested on a Raspberry Pi 4 with PiAware 11.1.*

### 5.7 Feeding Other Sites

Feeding works on every system, but the normal app stops when you close its page, so always-on mode suits it best. It is off until you turn it on.

**Aircraft.** Several feeder programs can connect at once. For Flightradar24, choose the receiver type **ModeS Beast (TCP)** in its feeder's setup, with the address `127.0.0.1:30005`, and answer no to MLAT. For other sites, look for a setting called Beast input, with the same address and port.

**Ships.** Sites such as MarineTraffic and AISHub give you an address and port when you join. Enter them in **Send ships to**, for example `data.example.com:1234`, and choose **Save**. Separate several with commas. The tracker sends standard NMEA messages by UDP. Sites do not confirm that they arrive, so check your station's page on the site. A new station can show as online for an hour or more before its first vessels are listed. Section 14.4 shows how to see what is being sent.

*Tested with FlightAware for aircraft and MarineTraffic for ships. Other sites should work but have not been tried.*

**Worth knowing**

- **Choose one band.** With one dongle on **Both**, each site sees gaps while the other band has its turn. Two dongles avoid this.
- **Your location** is never sent by the tracker. The sites ask for it in your account with them, and some show it to others, so check their privacy settings.
- **MLAT** has its own conditions: see section 5.8.
- **On your home network**, an always-on or shared tracker also lets feeders on your other computers connect: use the tracker's address in place of `127.0.0.1`. Devices on the internet are refused.

### 5.8 MLAT

MLAT locates aircraft that do not send a position, by comparing the exact moment that several stations hear them. It needs:

- **A dongle that only receives aircraft.** Taking turns breaks the timing, so leave MLAT off with one dongle on **Both**.
- **Your antenna's exact position and height** in your FlightAware account (step 10 of section 5.6).
- **The receiver type `rtlsdr`** in PiAware (step 7). If you set up an earlier version with `other`, change it.
- **Other stations nearby** that hear the same aircraft.

To turn it on for PiAware:

```
sudo piaware-config allow-mlat yes
sudo piaware-config mlat-results-format "beast,listen,30105 ext_basestation,listen,30106"
sudo systemctl restart piaware
```

The second line stops PiAware filling its log with "Connection refused", as it looks for a program you do not have. Wait 20 minutes, then see how it is doing:

```
sudo grep "Server status" /var/log/piaware.log | tail -n 5
```

- **"synchronized with"** a number of receivers: it works. Your station's page on FlightAware shows MLAT in green.
- **"clock unstable"**, or FlightAware saying that your timing is unreliable: check the position first. This shows what PiAware is using, and should be where your antenna is: `cat /var/cache/piaware/location.env`. Correct it in **My ADS-B**, restart PiAware and wait another 20 minutes. If it is right, check with `top` that the Pi is not too busy.
- **"not synchronized with any nearby receivers"**: normal at first. If it lasts, there may be too few stations around you.

If it will not work, set `allow-mlat` back to `no`. The normal feed is not affected either way.

*Tested on a Raspberry Pi 4 with a FlightAware Pro Stick Plus on aircraft and a second dongle on ships.*

## 6. Getting Started

### 6.1 Starting and Stopping

- **To start:** open the app. The map opens in your browser. There is no other window.
- **To stop:** close the map page. The app stops about 10 seconds later and frees the dongle.
- **Reloading** the page, or opening it again within 10 seconds, keeps the app running.
- **Opening the app twice** shows the map again. It does not start a second copy.

### 6.2 The First Time

1. Fit the right antenna, plug in the dongle and open the app.
2. Click **Aircraft** or **Ships** at the top, to match the antenna.
3. Open **Tools**, click **Set my location**, then click the map where your antenna is.

Aircraft usually appear within seconds. Ships take longer: moored ones may send their position only every three minutes, and **names arrive only every six minutes**, so a ship first shows as a number.

### 6.3 Your Location

Setting your location in **Tools** puts a house on the map, adds range rings and fills in every distance. It is saved on your computer for next time.

- **Move my location** lets you click a new place. Press **Esc** to cancel.
- **Remove** forgets it.

## 7. The Map

### 7.1 The Window

![Aircraft and ships together on the live map, in the dark theme, received with two dongles.](assets/map-aircraft.jpg)

| Part | What it does |
|---|---|
| Toolbar | Opens **Map**, **Table** (section 10), **Signal** (section 12.2), **Tools** (section 12.5), **Device** and **Settings** (section 7.5). It is down the left, or along the bottom on a phone |
| **Aircraft**, **Ships**, **Both** | Choose what to receive or show. With one dongle, **Both** takes turns (section 11) |
| Signal meter | The strongest signal in the last second, in decibels above the noise. The plane is the aircraft band and the hull is the ship band. Click it for the signal display (section 12.3) |
| Sun or moon | Changes between the light and dark themes |
| Status line | How many have been heard, or what is wrong |
| Arrows under **+** and **-** | Hide the side panel for a larger map, or bring it back. While it is hidden, the details of whatever you click open over the lower left of the map |
| Filter box | Narrows down what is shown (section 9) |
| List | Everything heard. Click one to select it and centre the map on it |
| Details | Everything known about the one selected (section 8) |

![The map with the side panel hidden. The details of the selected aircraft are over the map, and only its track is shown. The distance is hidden here.](assets/map-expanded.jpg)

**For a larger map**, click the arrows under **+** and **-**. The details then have a **×** to close them, which also deselects the aircraft or ship.

### 7.2 Aircraft

Each aircraft points the way it is flying, with its callsign beside it.

- **Colour shows altitude**, from orange near the ground, through green and blue, to purple at 40,000 feet. The key is at the bottom right.
- **Red with a pulsing ring** means the aircraft is signalling an emergency (section 7.6).
- **Faded** means it has not sent a position for 15 seconds, or a minute while one dongle is taking turns.
- **A dotted line ahead of the track** leads to an estimated position (section 11.1).
- **A round dot** means its direction is not known yet.

The shape shows the kind of aircraft: airliner, light aeroplane, fast jet, helicopter, glider, balloon, microlight, drone or ground vehicle. Heavy aircraft are drawn larger. If the kind is not known, the airliner shape is used.

An aircraft is removed two minutes after it was last heard.

### 7.3 Ships

![Ships moored in a harbour, zoomed in so that their names show.](assets/map-ships.jpg)

Ships are coloured by type: cargo green, tankers red, passenger ships blue, fishing boats orange, tugs and service vessels teal, sailing and pleasure boats purple, high-speed craft yellow, and others grey.

- **Names show when you zoom in close**, because ships crowd together in harbour. You can also point at a ship.
- **Diamonds** are navigation marks, such as buoys, and **triangles** are coast stations.
- **A round dot** means the ship is not moving and has not said which way it points.
- **A red diamond with a pulsing ring** is an active distress beacon (section 7.6).
- **An amber ring** marks a ship that is aground or not under command, or a beacon being tested. To hide these rings, turn off **Mark ships in difficulty** in **Settings**.

A ship is removed 15 minutes after it was last heard.

### 7.4 Tracks and Range Rings

![Aircraft with their tracks. The dotted parts lead to estimated positions (section 11.1).](assets/tracks.jpg)

A line shows where each one has been since the app first heard its position. Tracks survive reloading the page, but not closing the app.

To see one track at a time, turn on **Tracks for the selected target only** in **Settings**. No tracks are drawn until you select something.

The range rings are at 50, 100 and 150 nautical miles for aircraft, and 10, 20 and 30 for ships.

### 7.5 Settings

**Settings** slides out over whatever is showing. **Auto** follows your computer's light or dark theme. The switches show or hide tracks, names, your location, range rings and the colour key. **Follow the selected target** keeps whatever you select in the middle of the map until you deselect it or select another. You can still zoom, but if you drag the map it moves back. **Hold peaks for 10 seconds** steadies the signal meter (section 12.3). **Sound an alarm** is for emergencies (section 7.6). These choices are kept in the browser, so each device has its own.

![The Settings panel in the dark theme.](assets/settings.png)

### 7.6 Emergencies

**For interest only.** Do not rely on this for anyone's safety. Signals can be missed, and some are tests or mistakes.

| Aircraft squawk | Meaning |
|---|---|
| 7700 | Emergency |
| 7600 | Radio failure |
| 7500 | Unlawful interference |

| Distress beacon at sea | MMSI starts with |
|---|---|
| Man overboard beacon, worn by a person | 972 |
| Ship's emergency beacon (EPIRB-AIS) | 974 |
| Search and rescue beacon (AIS-SART), often in a liferaft | 970 |

An aircraft squawking any of these codes, or a beacon that is active, turns red with a pulsing ring, shows in a banner, sounds the alarm if you have turned it on, and goes in the log.

- **The banner** shows on every page and says which kind it is. **Show** goes to the aircraft or beacon, or the most serious if there are several. **Dismiss** hides the banner and stops the alarm, until another aircraft or beacon, or a different code.
- **The alarm** is off until you turn on **Sound an alarm** in **Settings**, which also plays it once. It repeats every 10 seconds. Browsers only allow sound after you have clicked somewhere on the page, so click once after opening it.
- **Test the sound** in **Settings** plays it at any time, and says if the browser is blocking it. The sound comes from the device showing the page, not from the Pi.
- **No sound in Safari on a Mac?** Open the **Safari** menu, choose the settings for this website and change **Auto-Play** from **Stop Media with Sound** to **Allow All Auto-Play**. Then quit Safari and open it again. Also check that the tab is not muted.
- **The log** is at the bottom of **Tools**. It shows when each was first heard, for how long, and the last known height and position. It is kept when the tracker restarts, and holds the last 1,000. Real emergencies are in red. **Download as CSV** saves it for a spreadsheet.

![A real aircraft squawking 7700, with its ring, the banner and its details. The distance is hidden here.](assets/emergency.jpg)

A code must last at least a second to count, as pilots can pass through 7700 while setting another one. Some are still tests or mistakes. Aircraft are only heard while the tracker is receiving them, so an emergency can be missed during the ships' turn.

A beacon must say it is active twice, or send a message such as `MOB ACTIVE`. Its alert lasts until 15 minutes after it was last heard. Beacons are weak and close to the water, so expect to hear them only within several miles. They send for a short time each minute, so with one dongle on **Both**, keep the aircraft turn short (section 11.1).

These go in the log without an alarm, as they are not calls for help:

- **Beacon test:** beacons are tested from time to time, which also shows that you can receive them.
- **Not under command** and **Aground:** a ship that cannot steer or move as it should, or has run aground. Crews set this by hand and can forget to change it.
- **Safety message:** text broadcast by a ship or coast station, often a routine warning or a test.

![A real ship that reported it was not under command, played back later. It has an amber ring, and its details say why. The distance is hidden here.](assets/ship-notice.jpg)

**Play back** beside an entry in the log shows that moment on the map again, if the history still goes back that far (section 7.7).

![The log in Tools, with a ship not under command, a ship's monthly test message and an aircraft emergency.](assets/emergency-log.png)

### 7.7 History

The tracker keeps where everything was for the last day, so that you can look back. Find **History** under **Tools**.

![Playing back an earlier time on the map, with the time slider and speed below it.](assets/playback.jpg)

- **Play back** starts an hour ago, or as far back as there is, at 30 times real speed. Drag the slider or enter a date and time to jump, and choose a speed from 1× to 300×. The list, table, details and filters work as usual. **Back to live** returns to now. Reception, feeds and emergency alerts carry on meanwhile.
- **Play back** beside an emergency (section 7.6) starts a minute before it was first heard.
- **Download as CSV** saves the last hour, 6 hours, 24 hours or everything, for a spreadsheet. Times are in UTC. A spreadsheet holds about a million rows, which can be less than a busy three days.
- **Go back** sets how long it is kept, from 1 to 7 days.
- **Keep a history** turns it off and on. Turning it off leaves what is already there until it is too old. **Delete the history** removes it at once.

It keeps a position every 10 seconds for each aircraft and 30 for each ship, with the height, speed, direction, squawk and names. Those that never send a position are left out. Tracks show the half hour before. Where one was not heard for over a minute, it is drawn faded along a straight line, up to about six minutes.

A day with 40 aircraft and 17 ships in range at all times takes about 20 MB, or 35 MB as CSV. It never takes more than 500 MB: the oldest goes first. It is written once a minute, to go easy on a Pi's memory card, so a power cut can lose the last minute.

## 8. Details

Click an aircraft or ship, on the map or in the list, to see its details beside the map, or over it if the side panel is hidden (section 7.1). Click it again to close them.

The **copy** button in the top right corner copies all of them, with the time, to paste into another app. In a spreadsheet they fill two columns. To copy only part, select it: the details stop updating until you click elsewhere.

### 8.1 Aircraft

![The details of an aircraft, with its route, model and owner.](assets/details-aircraft.png)

Aircraft do not send their flight number, route, model or owner. The app looks these up in free databases: [adsbdb](https://www.adsbdb.com) for all of them, and [Virtual Radar Server](https://github.com/vradarserver/standing-data) (VRS) as a second source of routes.

- **"Not known" flight numbers are common.** Many airlines fly under a callsign that differs from the ticket number, such as RYR34VE.
- **The route is the usual one for that callsign**, not a live flight plan, so it can be out of date. The app warns you if the aircraft is well away from it, or flying away from the destination.
- **The two databases sometimes disagree.** The app shows the route that best fits where the aircraft is, its direction and whether it is climbing or descending. If both fit equally well, it shows the VRS one and says "Not certain", with the other route.
- **Flights with several legs** show the leg the aircraft seems to be on, with the whole route below it, such as JFK – LGG – RUH.
- **To use only one database,** choose it under **Flight routes** on the **Tools** page. VRS is updated daily but lists fewer flights; adsbdb lists more, but more of them are out of date. Each browser remembers its own choice.
- **Private flights** usually have no route.

![The warning shown when an aircraft does not match its listed route.](assets/route-warning.png)

### 8.2 Ships

![The details of a ship, with its status, destination and size.](assets/details-ship.png)

Everything about a ship comes from the ship itself. Crews type in the **status**, **destination** and **ETA** by hand, so a boat tied up in harbour may still say "Under way".

### 8.3 The Real Flight, from FlightAware

The databases above give the usual route for a callsign. FlightAware knows the flight an aircraft is really making, including one with a different route today. When you click an aircraft, the app can look it up and show its flight number, origin, destination and when it is due to land.

This needs your own AeroAPI key. FlightAware charges $0.005 a lookup, but at the time of writing gives $5 of use a month free, or $10 if you feed it (section 5.6). Check its [current prices](https://www.flightaware.com/commercial/aeroapi/) first, as it may ask for a payment card and charges for use beyond that.

1. Sign in to FlightAware, with the account that owns your feeder if you have one. On its [AeroAPI page](https://www.flightaware.com/commercial/aeroapi/), sign up for the **Personal** plan. Your key is then in the [AeroAPI portal](https://www.flightaware.com/aeroapi/portal). It may be shown only once, so copy it straight away.
2. In the app, open **Tools** and find **FlightAware flights**.
3. Paste the key, set the most lookups you want in a month, and click **Save**. 1,000 lookups cost about $5, and 2,000 about $10.

- **Only aircraft you click are looked up,** and each one once an hour at most. The result is shared by everyone viewing the tracker, and so is the limit.
- **At the limit, lookups stop** until the next month begins (UTC). The card shows how many have been used. It counts only this tracker, so use of the same key elsewhere is extra.
- **The key stays on the computer running the tracker** and is never shown again. If you enter it from another device, it crosses your home network without encryption, so do that only on a network you trust.

### 8.4 Adding Your Own Source

If you know of another service that gives routes, you can add it on the **Tools** page, under **Flight routes** and **Your own source**. The app comes with none set up. Check that the service's terms allow your use: some are free for personal use only.

| Box | What to enter |
|---|---|
| **Name** | Anything short, for the button |
| **Address** | The service's https address, with `{callsign}` where the callsign goes, such as `https://example.com/routes/{callsign}` |
| **Key** | Only if the service needs one |
| **Header for the key** | The header name the service asks for, such as `X-API-Key`. Leave it empty if the key goes in the address, and put `{key}` there instead |

**Save and test** tries it with a flight being heard now, and shows the route it found. The answer must be JSON with an origin and destination, a list of airports, or text such as `EGLL-LFPG`; the app recognises most common layouts. Your source then has its own button, and **Automatic** includes it.

It is asked about every flight you receive, at most one a second for each open page, and each answer is kept for a day.

## 9. Filters

Type in **Filter by anything** to search every text detail at once. Words can be in any order: `airbus spain` finds Airbus aircraft with Spain at either end of their route.

![Two of the 26 heard match the text "EZ".](assets/filters.png)

Click **More filters** for separate boxes, which can be combined:

| Showing | Filters |
|---|---|
| Aircraft | Callsign, airline, origin, destination, aircraft type, kind, registration, owner, squawk, altitude from and to |
| Ships | Name, type, status, destination, callsign, MMSI, station, speed from and to |
| Both | Name or callsign, aircraft or ship, type, origin, destination, distance from and to |

- **Airports** can be a city, a code or a country: `Malaga`, `AGP` or `Spain`.
- **Countries of several words** need at least the first two in **Filter by anything**: `united kingdom`. `united` alone finds United Airlines, not every flight to the United Kingdom.
- Filters apply to the **map, the list and the table**.
- The number that match is shown underneath. It also says if any are still being looked up.
- **Clear** removes every filter.

## 10. The Table

Click **Table** in the toolbar to see every value for everything heard, and **Map** to go back.

![Aircraft and ships together in the table, sorted by name. Ships shown as numbers have not sent their names yet.](assets/table.png)

- **Click a heading** to sort by it. Click again to reverse the order.
- **Click a row** to see its details. When you return to the map, it centres on that one.
- **A dash** means the value is not known. **Three dots** mean it is still being looked up.
- **Grey rows** have not been heard recently.

## 11. Aircraft and Ships Together

### 11.1 With One Dongle

Click **Both**, and the dongle takes turns: 10 seconds on aircraft, then 20 on ships. The page shows which it is listening for.

**To change the turns**, open **Tools**, find **Taking turns** and enter from 5 to 300 seconds for each. The change takes effect at once. Aircraft send their position twice a second, so short turns suit them. Ships send theirs every few seconds to minutes, so need longer.

- **Nothing disappears between turns.** Aircraft stay for two minutes after they were last heard, plus the length of the ships' turn, and ships for 15 minutes.
- **Aircraft keep moving during the ships' turn.** They are drawn slightly faded, at an estimated position along their last known course, with a dotted line from the last real one. This stops after a minute without a signal. Estimates never become part of the track, and a turning aircraft will jump when it is next heard.
- **Some ship messages are missed**, so names and moored ships take longer to appear.
- **Use one antenna length for both:** about 47 cm for each element. It is a compromise, and aircraft may fade at some distances.

### 11.2 With Two Dongles

With two dongles plugged in, one receives aircraft and the other ships, all the time. There is nothing to set up: click **Both** to see them together. **Device** shows which dongle is doing what.

![The Device page with two dongles, one for each job. The serial numbers are hidden here.](assets/device.png)

- **If the antennas are the wrong way round**, open **Device** and click **Swap dongles**. The choice is remembered.
- **You can add the second dongle at any time**, while the app is running.
- **If one drops out**, the other carries on. After 30 seconds without it, the app goes back to working with one.

Dongles are told apart by serial number. Two with the same number still work, but they may change places when unplugged, so check that each has the right antenna.

*Tested on a Raspberry Pi 4 with a FlightAware Pro Stick Plus on aircraft and a Nooelec NESDR SMArt v5 on ships.*

## 12. Better Reception

### 12.1 The Antenna

- **Height comes first.** These signals travel in straight lines, so hills and buildings block them. An upstairs window beats a desk, and outside beats both.
- **Use the right antenna.** The wrong one may still pick up a few strong signals, but far fewer.
- **Keep the antenna cable short**, and use a USB extension to move the dongle closer to the antenna instead.
- **Keep away from** computers, USB 3 drives and power supplies, which make radio noise.

### 12.2 The Signal Display

**Signal** shows what the dongle is hearing, ten times a second. It is the quickest way to see whether an antenna is working.

![Real signals: aircraft on the left, and ships on their two channels on the right.](assets/signal.jpg)

- **The upper graph** is strength across the band. Blue is the average, and orange holds the peaks for a moment.
- **The waterfall** below shows the last 30 seconds of listening, newest at the top. Stronger signals are brighter.
- **Aircraft** appear as many short flecks around 1090 MHz, which can blend into bright bands when it is busy.
- **Ships** appear as short bars on two channels, marked A and B.
- **A solid, unbroken vertical line** is usually interference from something nearby, such as a computer or power supply.
- **Overload** means the signal is too strong for the dongle at the present gain. See section 12.4.

**Colour range** changes how strong a signal must be to look bright. **Pause** holds the picture still. With one dongle on **Both**, each band waits while the other has its turn.

### 12.3 Reading the Signal Meter

The meter at the top shows the strongest signal in the last second, in decibels above the noise. **On Both** it has two parts, one for aircraft and one for ships, each marked with its symbol.

**With ships it rises and falls. This is normal.** Each transmission lasts about 1/40 of a second, and there can be seconds of silence in between:

| Transmitting | How often |
|---|---|
| Moving ship | Usually every 2 to 10 seconds |
| Moored or anchored ship | About every 3 minutes |
| Aircraft | Several times a second, so the meter looks steadier |

- **How high it jumps** depends on the ship. A nearby one with a clear path reads high; a distant or low-powered one reads low.
- **Each bar in the waterfall** on channel A or B is one transmission, and the meter should jump as it appears.
- **On Both with one dongle**, the part waiting for its turn is greyed and shows no number.
- **To steady it**, turn on **Hold peaks for 10 seconds** in **Settings**. The number and an amber bar then show the recent peak, and the green bars show the signal now.

**To compare antennas with ships**, look at how high the peaks go and how many bars appear, not at one reading. The reception test is better still, but one minute is short for ships, so run it several times.

### 12.4 Gain

Gain is how much the dongle amplifies what it hears. Too little loses weak signals, and too much overloads the dongle, which also hides weak signals. The ship band has much more background noise than the aircraft band, so it usually needs less gain.

Under each band on the **Signal** page there is a **Gain** slider and an **Automatic** checkbox. Aircraft and ships each have their own.

- **Automatic** is on to begin with, and suits most antennas. It lowers the gain within seconds of an overload, and raises it again when there is room.
- **To set it by hand**, move the slider. This turns **Automatic** off for that band.
- **To find the best setting by hand**, start at the top and lower it until **Overload** says "no".
- **Your choice is remembered**, and applies to everyone viewing the same tracker.

If it still overloads at low gain, move the antenna away from the transmitter that is causing it.

### 12.5 Tools

![The Tools page, with feeders connected. The address for ships is hidden here.](assets/tools.png)

![History, further down the Tools page. The emergency log below it is shown in section 7.6.](assets/tools-more.png)

- **Reception test** listens for a minute, then lists the messages, how many aircraft or ships were heard, and the furthest. Name each test to compare antennas or places. Traffic varies, so repeat it a few times.
- **Antenna length** works out the best length and metal plate size for any frequency.
- **Flight routes** chooses where origins and destinations come from (sections 8.1 and 8.4).
- **FlightAware flights** looks up the aircraft you click (section 8.3).
- **Taking turns** sets how long one dongle spends on aircraft and on ships (section 11.1).
- **History** plays back the last day or more, or saves it as CSV (section 7.7).
- **Emergencies** lists aircraft emergencies, distress beacons, ships in difficulty and safety messages (section 7.6).
- **Feed tracking sites** passes what you receive on to sites such as FlightAware (sections 5.6 and 5.7).
- **The version** that is running is at the bottom. **Check for updates** asks GitHub whether there is a newer one. Turn on **Check once a day** to have it look by itself while the page is open: a red dot appears on **Tools** when there is one. Each browser has its own switch. Nothing is downloaded or installed until you do it.

### 12.6 Tips and Tricks

**The antenna**

- **A telescopic antenna that will not go down to 6.5 cm** can be set to **19.5 cm** for aircraft. By calculation it is as good for distant ones.
- **For both with one antenna, do not go over 47 cm.** At 50 cm, aircraft reception drops sharply. If in doubt, go slightly shorter.
- **Stand a single whip on metal.** A steel baking tray or a sheet about 30 cm square is plenty for aircraft and still helps with ships. A dipole does not need it.
- **More lengths**, for other frequencies too, are in `Antenna lengths.txt`, which comes with the app.

**Finding the best spot**

- **Test one change at a time.** Run the **Reception test** a few times in each place with the same dongle, computer and antenna length, and give each test a name such as "loft" or "back room".
- **For ships, choose the window facing the water**, even if another room is higher.
- **To track down interference**, untick **Automatic** gain, then watch **Noise** on the **Signal** page while you move the antenna or switch things off. Tick it again afterwards.
- **Move the computer, not the signal.** A Raspberry Pi beside the antenna with a long network or power cable loses nothing. A long antenna cable does.

**Finding things**

- **Search for a kind or a place**, such as `helicopter`, `airbus spain` or `fishing`.
- **Sort the table by distance** to see how far you are reaching.
- **A route that looks backwards** may be another leg of the same flight number. Compare **Track** with the direction of the destination: 90° is east, 180° south and 270° west.
- **Start the app early for ships.** Names, types and destinations fill in over the first six minutes or so.
- **On a phone**, add the page to your home screen to open it quickly (always-on mode, section 5.5).

## 13. Command-Line Tools

These run in Terminal or a command prompt, in the app's folder. On Windows start each with `.\plane-ship-tracker.exe`, and on Linux with `./plane-ship-tracker`. On a Mac, start each with `"/Applications/Plane and Ship Tracker.app/Contents/MacOS/plane-ship-tracker"`, quotation marks included.

| Command | What it does |
|---|---|
| `app` | Opens the map, the same as double-clicking |
| `share` | Keeps running, and lets other devices on your home network open the map (section 5.5) |
| `devices` | Lists the dongles that are plugged in |
| `aircraft` | A live table of aircraft in the terminal. Add `--map` for a map as well |
| `ships` | Prints each ship message, then a list of ships at the end |
| `help` | Lists the commands. Use `aircraft --help` or `ships --help` for their options |

Useful options for `aircraft` and `ships`:

| Option | What it does |
|---|---|
| `--device 47001234` | Uses the dongle with this serial number |
| `--duration 420` | Stops after this many seconds |
| `--gain 40` | Sets the gain in dB. The default is `max`; try about 40 for ships if there is a lot of noise |
| `--record file.iq` | Also saves the raw signal, about 290 MB a minute for aircraft and 185 for ships |
| `--file file.iq` | Replays a recording instead of using a dongle |

In the aircraft table, press **s** to change the sort order and **q** to quit.

## 14. Files, Privacy and Troubleshooting

### 14.1 Where Things Are Kept

| | Settings | Log |
|---|---|---|
| Mac | `~/Library/Application Support/plane-ship-tracker` | `~/Library/Logs/Plane and Ship Tracker.log` |
| Windows | `%APPDATA%\plane-ship-tracker` | In the app's own folder |
| Linux | `~/.config/plane-ship-tracker` | In the app's own folder. In always-on mode: `journalctl -u plane-ship-tracker` |

The settings are your location, what you last viewed, the gain, which dongle does what, how long the turns are, and any feeds. The log of emergencies and the **history** folder (section 7.7) are kept with them. Delete the folder to start afresh.

The log is called **Plane and Ship Tracker.log**. Each start begins a new one and keeps the one before as **Plane and Ship Tracker (previous).log**. If the app's folder cannot be written to, the log goes in `%LOCALAPPDATA%\plane-ship-tracker` on Windows or `~/.local/share/plane-ship-tracker` on Linux.

### 14.2 Privacy

- **Only your own computer can open the map page**, unless you turn on always-on mode or `share` (section 5.5).
- **Your saved location stays on your computer.** With `share`, others on your home network can see it.
- **OpenStreetMap** supplies the background map, so its servers can see which area you are looking at.
- **adsbdb.com** is sent the callsigns and addresses of the aircraft you receive, to look them up. **adsb.lol**, which serves the VRS routes, is sent the callsigns only, unless you choose adsbdb alone.
- **FlightAware**, if you add a key, is sent the registration or callsign of the aircraft you click. **Your own source**, if you add one, is sent callsigns. Neither is sent your location.
- **Ships** are never looked up.
- **GitHub** is asked for the latest version only when you click **Check for updates**, or once a day if you turn that on. Like any website, it sees your internet address.
- **The history** stays on the computer that runs the tracker (section 7.7). With `share`, others on your home network can see it and change it, like the other settings.
- **Feeding is off** unless you turn it on. It passes on the messages you receive, but not your location (section 5.7).

### 14.3 Troubleshooting

| Problem | What to try |
|---|---|
| "No dongle connected", or the dongle is not found | Unplug it and plug it back in, try another USB port, then run `devices` (section 13). On Windows, repeat section 3.2 |
| "Could not open", or "interface is busy" | Close other SDR programs. Only one can use a dongle at a time |
| "Permission denied" on Linux | Run `setup-linux.sh` (section 5.2) and replug the dongle |
| "Reconnecting" keeps coming back | Look in the log (section 14.1). "Lost the dongle" means it is dropping off USB: try another port, another cable or a powered USB hub. "Could not change band" means the dongle refused a change: please report it, with the log |
| The Mac will not open the app | Follow section 4.2 |
| Nothing is heard | Check that the antenna suits the button you chose, and move it higher or outside |
| Aircraft are listed but not on the map | Not every aircraft sends its position. Others appear once two position messages arrive |
| Ships show only as numbers | Wait six minutes for their names |
| The map is blank or grey | Check the internet connection, then reload the page |
| Another device cannot open the map | Check that it is on the same network, not a guest one, and use the address with numbers. On the Pi, `systemctl status plane-ship-tracker` shows whether it is running |
| There is no "Feed tracking sites" on the Tools page | An older version is running. Stop it, unpack the new one and run its setup again. `pgrep -af plane-ship-tracker` shows which folder it runs from |
| "Port 30005 is not available" | Another program, often dump1090, is using it. Stop or remove that program |
| No feeder connects | Check that the switch is on, then run `piaware-status`. PiAware looks again only once a minute |
| "Lost contact with the tracker" | The app has stopped. Open it again |
| The app does not start on Windows | Read the message in the window before pressing Enter, and send the log (section 14.1) with your question |

### 14.4 Checking What a Feed Sends

If a site shows nothing, `tcpdump` shows what is really leaving the tracker's computer. These commands are for a Raspberry Pi or Linux. Install it once:

```
sudo apt install -y tcpdump
```

**Ships.** Use the port the site gave you in place of `1234`. This shows five messages, then stops:

```
sudo tcpdump -i any -n -A -c 5 udp port 1234
```

Each one has a line with the address it is going to, then the message itself, after a few odd characters:

```
IP 192.168.1.20.37349 > 203.0.113.5.1234: UDP, length 49
!AIVDM,1,1,,B,177KQJ5000G?tO`K>RA1wUbN0TKH,0*5C
```

| What you see | What it means |
|---|---|
| `!AIVDM` lines, going to the right address and port | The tracker is doing its part. If the site stays empty for a day, send it one of the lines and ask whether it arrives |
| The wrong address or port | Correct **Send ships to** on the **Tools** page |
| Nothing for a few minutes | Press **Ctrl+C**. Check that ships are on the map, that the tracker is on **Ships** or **Both**, and that **Send ships to** is saved |

Moored ships may send only every three minutes, so allow time in a quiet place. Long messages, such as those with a ship's name, take two lines. Remove your own network address before posting a capture.

**Aircraft.** The feeder collects these from the tracker on the same computer, in a form that is not readable text. This only shows whether they are flowing:

```
sudo tcpdump -i lo -n -c 5 tcp port 30005
```

Lines ending in a `length` above 0 are aircraft data. For FlightAware, `piaware-status` then shows whether it is being passed on.

## 15. Credits

Plane and Ship Tracker decodes both signals with its own code, written in Rust. It relies on:

| Project | What it is used for |
|---|---|
| [rtl-sdr-rs](https://github.com/ccostes/rtl-sdr-rs) | Controlling the dongle (MPL-2.0), with a fix for Linux |
| [nusb](https://github.com/kevinmehall/nusb) | USB (MIT or Apache-2.0), with a fix for some Windows PCs |
| [Leaflet](https://leafletjs.com) | Showing the map |
| [OpenStreetMap](https://www.openstreetmap.org/copyright) | The background map, by its contributors |
| [adsbdb](https://www.adsbdb.com) | Aircraft routes, models and owners |
| [Virtual Radar Server](https://github.com/vradarserver/standing-data) | Aircraft routes, sent in by its users and served by [adsb.lol](https://www.adsb.lol) |

**Licence:** Plane and Ship Tracker is free software under the [GNU General Public License, version 3](https://www.gnu.org/licenses/gpl-3.0.html). You may use, change and share it. If you pass on a changed version, you must share its source code under the same licence. It comes with no warranty. The licences of the libraries it includes are in `THIRD-PARTY-LICENSES.txt`.

**Problems and ideas:** open an [issue on GitHub](https://github.com/Astro-Pete/plane-ship-tracker/issues), and attach the log if something went wrong.

It is not affiliated with any of these projects, or with the makers of the dongles.

## 16. Change History

### 16.1 Version 0.6

- Alerts for distress beacons at sea, and a log of beacon tests, ships in difficulty and safety messages (section 7.6).
- Fixed: with one dongle, an emergency stayed on the screen after switching to receive only the other kind.

### 16.2 Version 0.5.1

- With one dongle on **Both**, the signal meter keeps both readings in place, and greys the one waiting for its turn (section 12.3).
- The top bar no longer shifts as the signal numbers change.

### 16.3 Version 0.5

- Tracks for the selected target only, and following the selected target (sections 7.4 and 7.5).
- A button to hide the side panel, for a larger map, with the details of whatever you click shown over the map (section 7.1).
- With two dongles, the signal meter shows aircraft and ships separately (section 12.3).
- Fixed: typing `united` in **Filter by anything** matched every flight to or from the United Kingdom or United States (section 9).

### 16.4 Version 0.4

- Emergency alerts: a pulsing ring, a banner and an optional alarm for squawks 7700, 7600 and 7500, and a log that downloads as CSV (section 7.6).
- A history of the last day or more, to play back on the map or save as CSV (section 7.7).
- You can choose how long one dongle spends on aircraft and on ships (section 11.1).
- A button to copy an aircraft's or ship's details (section 8), and a page that responds better to clicks.
- A check for updates, on request or once a day (section 12.5).
- MLAT works with FlightAware, thanks to much finer message timing (section 5.8).
- Two dongles at once have been tested with two real ones (section 11.2).
- Automatic gain no longer interrupts reception when it makes a change.

### 16.5 Version 0.3.1

- Radio noise is no longer passed on to ship sites as if it were a message.
- Sending ships has been tested with MarineTraffic (section 5.7).
- How to check what a feed sends (section 14.4).
- The version is shown at the bottom of the **Tools** page, and is part of each download's name.

### 16.6 Version 0.3

- Routes come from two free databases, and the app shows the one that best fits how the aircraft is flying (section 8.1).
- Flights with several legs show the leg being flown.
- The real flight for any aircraft you click, with your own FlightAware key and a monthly limit (section 8.3).
- You can add your own source of routes (section 8.4).
- A tidier **Tools** page.

### 16.7 Version 0.2

- Feeds FlightAware and other aircraft sites, through their own feeder programs.
- Sends ships to sites such as AISHub.
- Step-by-step guide to a Raspberry Pi station (section 5.6).

### 16.8 Version 0.1

- First version: aircraft and ships on a live map, with tracks, details, filters and a table.
- One dongle, taking turns if you want both, or two at once.
- Mac, Windows, Linux and Raspberry Pi.
- Signal display with a waterfall, light and dark themes, reception test and antenna calculator.
- Automatic gain, or a gain slider, for each band.
- Always-on mode, for opening the map from other devices at home.
