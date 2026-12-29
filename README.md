# Breadbin – Commodore Game Library

*Deutsch: [README.de.md](README.de.md)*

A project by [8bitcavern.de](https://8bitcavern.de). Contact: breadbin@8bitcavern.de

Breadbin is a free desktop app for Windows, macOS and Linux that keeps track of your games for the
C64, C16/Plus4, VIC-20 and Amiga: it catalogs local folders, network drives and the USB sticks of Ultimate devices, shows what
is stored where, adds descriptions and pictures, and starts games directly on an Ultimate 64,
a C64 Ultimate, a 1541 Ultimate II+, BMC64 on a Raspberry Pi or in an emulator.

The app speaks English and German (following the system language, switchable in the settings) and
has a built-in manual (“?” button or F1).

The **C16/Plus4, VIC-20 and Amiga** are supported since 0.10.0: C16/Plus4 and VIC-20 launch in VICE or on BMC64, the Amiga in Amiberry, WinUAE, FS-UAE or vAmiga with your own Kickstart ROMs.

## Works with

Breadbin has been tested with these projects:

- [Ultimate 64](https://ultimate64.com/) Elite I and Elite II, and the C64 Ultimate (Gideon's Logic)
- [BMC64](https://github.com/randyrossi/bmc64) on a Raspberry Pi 3B+ (BMC64 5.5.2 and 5.6.0) – Breadbin is listed
  among BMC64's [community projects](https://github.com/randyrossi/bmc64/blob/master/docs/COMMUNITY_PROJECTS.md#game-libraries-and-launchers)
- [BMX](https://baremetalx.de) on a Raspberry Pi 4/5 (tested by the BMX developer) and a Pi 400
- [VICE](https://vice-emu.sourceforge.io/) for launching games on your computer

## Features

**Catalog**
- Sources: local folders, mounted network drives and folders on Ultimate devices (read via FTP)
- Formats: PRG, P00, CRT, D64, D71, D81, G64, T64, TAP – also inside ZIP archives
- Disk directories (D64/D71/D81) and T64 contents are read and searchable; cartridge type for CRT
  (EasyFlash, Magic Desk, Ocean …), load address for PRG
- Title, year and publisher from file names (TOSEC patterns and variants)
- CRC32, MD5 and SHA-1 per file; identical files in several places show up once with all locations
- Rescans only read changed files (43,859 files: first run 80 s, afterwards 1.6 s); an unreachable
  network drive never deletes entries
- Quick scan for device sticks: files with the same name and size as in another source are taken
  over instead of downloaded
- Groups versions of the same game (D64, CRT, cracks …) into one row; filters, favourites,
  “recently started”, sortable columns, CSV export
- Your own lists, rating, “completed” and notes per game; back up and restore the whole library
- Mark games that need extra hardware (Ultimate only, Ultimate Audio, UPIC, REU) – badge, filter and a prompt before
  launching elsewhere
- **SID music (optional, local only):** read SID files too, e.g. the HVSC – own view with search, favourites, HVSC
  song lengths and STIL; play on the Ultimate, BMC64, BMX, TeensyROM or in VICE. SIDs are never submitted.

**Descriptions and pictures**
- **Your own details come first:** title, year, publisher, developer, genre, players, description
  and your own pictures (title screen, in-game shot, box) – for one version or all versions of a game
- **Screenshot** from an Ultimate 64 / C64 Ultimate via its video stream (Ethernet only)
- **Community:** share the details you wrote yourself as an exchange file and read other people’s
  files – matched by checksum, no account needed. Shared details are licensed under CC BY-SA 4.0.
  “Update community data” loads the shared community database from 8bitcavern.de
  (C64, C16/Plus4, VIC-20, Amiga).
- **Privacy:** at most once a day the app checks 8bitcavern.de for a new version. The server only counts these
  requests per day and app version (plus package downloads); no IP addresses, IDs or cookies are stored.
- **ScreenScraper.fr (optional):** descriptions, genres, ratings and pictures, matched by checksum
  (with your own free account); matches that only fit by name are marked “please check”.
  Several requests at once if your account allows it.

**Ultimate devices**
- Start games: PRG and CRT directly, disk images are inserted and started with a small loader
  (`LOAD"*",8,1` + `RUN`), P00/T64 are converted; files from elsewhere are copied to the device first
- Insert a disk without restarting (disk swap during a game); fetch saved games from changed disks
- Copy marked games to a folder on the device, to find them in the Ultimate menu without a computer
- Device status, switch on via Wake-on-WiFi, switch off, search the network, browse device folders

**BMC64 (Raspberry Pi)**
- Upload and start games via the BMC64 web interface (Web UI, BMC64 5.5.1 or later) – all formats including
  T64 and TAP; scan folders on the Pi's SD card or USB stick, copy games, fetch saved games, optional PIN
- Disk swap without a restart (“Insert”, drive 8) and removing a stuck cartridge need BMC64 5.5.4 or later
- Screenshots need BMC64 5.6.1 or later
- Not possible with BMC64: switching on/off

**BMX (Raspberry Pi 4/5/400)**
- Upload and start games via the BMX Remote API (turn on “Remote API” in the BMX menu, optional password): PRG, P00,
  T64, TAP, CRT and all disk images by autostart; disk swap without a restart, screenshots and automatic title
  pictures, saved games, copy games, network search
- Tested by the BMX developer. Launch folders must be under
  `disks/`, `tapes/` or `carts/` of a drive (`/USER/disks/Breadbin`, without a USER partition `/SYS/disks/Breadbin`). Not possible: switching on/off

**TeensyROM (firmware 0.9 or later)**
- Upload and start games over the TeensyROM's TCP remote protocol (port 2112, “Enable TCP Listener”): PRG, P00,
  T64, CRT and disks with a single program file; scan folders on its SD card or USB stick, copy games
- Launching and scanning confirmed by users with firmware 0.9 (0.7 did not work). Not possible: multi-file disk games, G64, TAP, disk
  swaps, saved games, screenshots, network search

**Emulator**
- Launch games without an Ultimate in an emulator on your computer, e.g. VICE (`x64sc`), Denise or C64EMUL8R – all formats
  including TAP, also from ZIP archives; saved games stay in the copy, disk sets get a flip list. Other
  emulators can be added with their own command line.

## Download and first start

Packages are on the [releases page](../../releases): macOS (universal DMG for Apple Silicon and
Intel, macOS 11 or later), Windows 10/11 64-bit (MSI or EXE installer, plus a portable ZIP version for a USB
stick) and Linux (AppImage, deb, rpm). Windows 7 and 8 do not work: Microsoft stopped shipping the required
WebView2 for them in 2023, and Breadbin fails there with errors such as `ProcessPrng`.

**Portable (Windows):** unpack `Breadbin_…_x64-portable.zip`. As long as the folder `BreadbinData` sits next to
`Breadbin.exe`, all data stays in it; a different drive letter of the stick is handled at start. Requires WebView2
(normally present on Windows 10/11).

Breadbin is not signed with a paid certificate, so the systems warn on the first start:

- **macOS:** the DMG contains `Zuerst lesen - Read me first.txt`. In short: close the message
  “Breadbin” not opened with **Done**, then (macOS 15 and later) open System Settings → Privacy &
  Security, scroll down and click **Open Anyway**; up to macOS 14, right-click the app → **Open**.
  Afterwards allow access to the **local network**, otherwise no Ultimate device can be reached.
- **Windows:** SmartScreen “Windows protected your PC” → **More info** → **Run anyway**.
- **Linux:** make the AppImage executable (`chmod +x Breadbin_*.AppImage`) or install the deb/rpm.

## Tested with

- C64 Ultimate (firmware 1.1.0) and Ultimate 64 Elite II (firmware 3.15a): starting PRG, T64, D64,
  D71, D81, G64 and CRT, disk swap, screenshots, scanning the USB stick
- Ultimate 64 Elite I (firmware 3.15a): starting PRG, D64, D71, D81, G64 and CRT
- macOS, Windows and Linux (AppImage on Fedora)
- BMC64 5.5.2 and 5.6.0 on a Raspberry Pi 3B+ (Ethernet): network search, scanning a folder on the Pi, uploading and starting
  PRG, D64, CRT and TAP, saved games, copying
- BMX on Raspberry Pi 4/5: tested by the BMX developer under Linux (network search, starting PRG, D64, G64, TAP and CRT
  incl. EasyFlash, disk swap, screenshots)
- 1541 Ultimate II+L (firmware 3.15a) and TeensyROM (firmware 0.9): launching and scanning confirmed by users. Tape images (TAP) cannot be started on the Ultimate (BMC64, BMX and the emulator can).

## License

Breadbin is free software under the GNU General Public License, version 3 or later
(`GPL-3.0-or-later`, see [LICENSE](LICENSE)). Details shared through Breadbin are licensed under
CC BY-SA 4.0. Descriptions and pictures from ScreenScraper.fr are subject to ScreenScraper’s own terms
and are not distributed with the app.

## For developers

| Folder | Contents |
| --- | --- |
| `core/` | Rust library without UI: formats, scanner, SQLite database, FTP, ScreenScraper, sharing, starting on Ultimate devices; `c64scan` for the command line |
| `core/c64/` | Loader for disk images (64tass source and built PRG) |
| `src-tauri/` | Tauri 2 app: commands for the UI, configuration, icons |
| `ui/` | User interface (HTML, CSS, JavaScript without a build step) |
| `packaging/` | Extra files for the packages (macOS “read me first”) |
| `plugin-sdk/` | Crate for plugins in Rust: protocol, manifest and plan types |
| `plugins/` | Plugins by Breadbin (sync, savegames, remote control, pin list, C64 colours) |
| `docs/` | Guides, e.g. the [plugin developer guide](docs/plugins.md) |

The database lives in the app’s data folder (macOS:
`~/Library/Application Support/de.dersedor.breadbin/spiele.sqlite`), pictures next to it in `media`.

Requirements: Rust (`rustup`) and the Tauri CLI (`cargo install tauri-cli --version "^2" --locked`);
on Linux also WebKitGTK 4.1 and the Tauri system packages.

```bash
cargo test
```

```bash
cd src-tauri && cargo tauri dev
```

```bash
cd src-tauri && cargo tauri build
```

Scanner without UI (also `ftp://<device>/USB0/folder`) and a device check without starting anything:

```bash
cargo run --release -p breadbin-core --bin c64scan -- test.sqlite /path/to/games
```

```bash
cargo run --release -p breadbin-core --bin c64scan -- --probe 192.0.2.64 /USB0/Breadbin
```

More `c64scan` commands (device search, wake, power off, start, screenshot, CSV) are listed at the top
of `core/src/bin/c64scan.rs`.

Packages are built by `.github/workflows/pakete.yml` (manually or for a `v*` tag, as a release draft).
The ScreenScraper developer credentials come from the repository secrets `SCREENSCRAPER_DEVID` and
`SCREENSCRAPER_DEVPASSWORD`; without them, users enter their own in the settings.

Rebuild the loader (only after changing `lader.asm`):

```bash
64tass --cbm-prg -a -o core/c64/lader.prg core/c64/lader.asm
```
