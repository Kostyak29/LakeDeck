<p align="center">
  <img src=".github/readme/logo.png" alt="LakeDeck Logo" width="88" />
</p>

<h1 align="center">LakeDeck</h1>

<p align="center">
  Cross-platform desktop studio &amp; CircuitPython/KMK firmware for the custom <strong>RP2040-Zero 3×3 macropad</strong>
</p>

<p align="center">
  <a href="https://github.com/Kostyak29/LakeDeck/releases/latest">
    <img src="https://img.shields.io/github/v/release/Kostyak29/LakeDeck?style=flat-square&color=9b6dff" alt="Latest Release" />
  </a>
  <img src="https://img.shields.io/badge/platform-Windows%20%7C%20macOS%20%7C%20Linux-2b2547?style=flat-square" alt="Platforms" />
  <img src="https://img.shields.io/badge/Rust-Tauri%20v2-f74c00?style=flat-square&logo=rust&logoColor=white" alt="Rust + Tauri v2" />
  <img src="https://img.shields.io/badge/firmware-CircuitPython%2011%20%2B%20KMK-ffd84d?style=flat-square&logo=python&logoColor=black" alt="CircuitPython 11 + KMK" />
</p>

![LakeDeck main interface](.github/readme/mainmenu.png)
<p align="center"><a href="#showcase">More screenshots</a> • <a href="https://github.com/Kostyak29/LakeDeck/releases/latest">Download v1.3.0</a></p>

**LakeDeck** pairs a DIY hardware macropad — **RP2040-Zero**, **SSD1315 128×64 dual-zone OLED** (yellow top 16 px / blue bottom 48 px), **EC11 rotary encoder**, and a **24-LED WS2812B ring** — with a fast, offline-first **Rust + Tauri v2 + React** desktop studio compatible with **Elgato Stream Deck SDK v2** and **OpenActionAPI** plugins.

> [!TIP]
> No hardware on your desk yet? Switch to **Virtual Simulator** mode inside LakeDeck to test layouts, folders, OLED rendering, dithering, GIFs, and plugins right on screen.

### Why LakeDeck?

- **Dual Mode + On-Device Persistence:** Streams live OLED frames, key labels, and RGB effects over USB CDC while automatically syncing your configuration (`lake_state.json`, `config.json`, `oled.bmp`) to `CIRCUITPY` — disconnect from the PC and standalone **KMK** keeps working.
- **Stream Deck & OpenAction Plugins:** Install `.streamDeckPlugin` or `.zip` archives (via button or drag & drop). Supports `manifest.json`, native binaries, Node.js plugins, WebSocket SDK v2 events, and `iframe` Property Inspectors.
- **Deep Hardware Control:** Multi-page layers, nested folders with automatic `Back`, sticky slots, arbitrary actions on **Long Press**, contextual **Hold Key + Turn EC11** adjustments (brightness, speed, hue, saturation, modes, volume, pages, profiles), and a one-click **Reboot Pad** button with REPL fallback.
- **OLED & RGB Studio:** Uniform pixel-crisp Smart Grid (`Press Start 2P` / `Jersey 15` bundled offline), custom text, PNG/SVG/GIF dithering (`Floyd-Steinberg`, `Atkinson`, `Threshold`), 90° source rotation, blue-zone-only framing, screensaver, and 8 WS2812B effects capped safely at `VAL_LIMIT = 220` for USB 500 mA.
- **One-Button OTA Updates:** Checks [`Kostyak29/LakeDeck`](https://github.com/Kostyak29/LakeDeck/releases) Releases for newer desktop installers and RP2040 firmware ZIPs, backing up existing firmware before flashing.
- **Written in Rust:** Fast, low-overhead backend with `tokio`, `dashmap`, non-blocking USB CDC framing, and zero Electron bloat.

## Quick-Start Tutorial

https://github.com/user-attachments/assets/a0a48ea9-96f8-4038-9954-bb4a434792a0

## Installation

Download the latest release from [GitHub Releases](https://github.com/Kostyak29/LakeDeck/releases/latest).

### Windows

- Download `LAKE.Deck_1.3.0_x64-setup.exe` (per-user NSIS installer) or `LAKE.Deck_1.3.0_x64_en-US.msi`.
- Run the installer and plug in LakeDeck via USB-C. WebView2 is downloaded automatically if missing.

### macOS

- Download `LAKE.Deck_1.3.0_aarch64.dmg` (Apple Silicon) and drag **LAKE Deck** into `Applications`.
- Because the app is not notarized with an Apple Developer ID, on first launch **right-click → Open** (or allow it in *System Settings → Privacy & Security*).
- Grant **Accessibility** permissions when prompted so hotkeys and text macros work system-wide.

### Linux

- Download the `.deb`, `.rpm`, or `.AppImage` package from the latest release.
- For non-root USB serial access to the RP2040-Zero, install the `udev` rule shown in [`HARDWARE_PROTOCOL.md`](HARDWARE_PROTOCOL.md#7-правила-udev-для-linux-без-root) (also available inside **Settings**), then reload rules:

  ```bash
  sudo udevadm control --reload-rules && sudo udevadm trigger
  ```

- For Node.js plugins on any OS, ensure `node` is installed on your `PATH`.

## Hardware Overview

Complete schematics, PCB layout, and print-ready CAD files are included in [`scheme/`](scheme/) and [`3D_models/`](3D_models/).

| Component | RP2040-Zero Pins | Power | Notes |
|---|---|---|---|
| OLED SSD1315 (I2C0) | `SDA → GP0`, `SCL → GP1` | `3V3` + `GND` | 128×64, yellow `y=0..15`, blue `y=16..63`, 400 kHz |
| WS2812B 24-LED Ring | `DI → GP2` (`DO` NC) | `5V` + `GND` | `VAL_LIMIT = 220` (~86% USB safety cap) |
| 3×3 Switches (direct pin) | `GP3` – `GP11` | common `GND` | No diodes required |
| EC11 Rotary Encoder | `A → GP13`, `B → GP12`, `SW → GP14` | common `GND` | Inverted in firmware (`is_inverted=True`) |

> [!NOTE]
> Sleep mode is temporarily disabled while being reworked; OLED screensaver (`SS(s)`) remains active.

## Support & Usage

### How do I...?

- **Bind & customize keys:** Drag actions from the right **Actions** sidebar onto any key, or drag keys onto each other to swap. Right-click a slot for Copy, Paste, Delete, Sticky, or **Create Folder**.
- **Edit icons, GIFs & Long Press:** Click a key to open the bottom **Property Inspector** (`ACTION`, `VISUAL`, `LONG PRESS` tabs). Any built-in action can be assigned to **Long Press**.
- **Adjust settings on the fly:** Hold a key configured with an adjustable action (or set `Hold Key + Turn EC11 Encoder`) and turn the knob to tweak brightness, RGB speed/hue/mode, volume, pages, profiles, or soundboard volume live.
- **Add plugins:** Open **PLUGINS** → **Install `.streamDeckPlugin`** (or drag & drop a `.streamDeckPlugin` / `.zip` file onto the window). Community OpenAction plugins are listed at [OpenActionAPI/plugins](https://github.com/OpenActionAPI/plugins), and a ready-to-test example lives at [`sample-plugins/com.lake.counter.streamDeckPlugin`](sample-plugins/com.lake.counter.streamDeckPlugin).
- **Update app & firmware:** Open **Settings → UPDATES (OTA)** and click **`UPDATE ALL (APP + FW)`** — firmware updates first (with automatic backup + soft reboot), then the desktop installer downloads and launches.
- **Reboot a frozen pad:** Click the `↻` button in the Top Bar, **Settings**, or the system tray menu (sends USB CDC soft reboot with automatic REPL `Ctrl-C`/`Ctrl-D` fallback).

### Troubleshooting

- Check that the Top Bar shows **`USB v1.3`** (real hardware) and **`SYNC ...KB`** (`CIRCUITPY` mounted).
- Plugin logs can be opened via the **LOG** button inside the **PLUGINS** modal, or found on disk:
  - **macOS:** `~/Library/Application Support/dev.lake.LakeDeck/logs/plugins/`
  - **Windows:** `%LOCALAPPDATA%\lake\LakeDeck\data\logs\plugins\`
  - **Linux:** `~/.local/share/lakedeck/logs/plugins/`
- If the RP2040 runs into a firmware issue, inspect the CircuitPython REPL console port (the lower-numbered `COM` port on Windows, or first `/dev/cu.usbmodem*` on macOS).
- Report bugs or hardware questions in [GitHub Issues](https://github.com/Kostyak29/LakeDeck/issues).

### Standalone Firmware Setup (Optional)

1. Flash **CircuitPython 11** for **Waveshare RP2040-Zero**.
2. Copy `kmk/` and required CircuitPython libraries (`neopixel`, `adafruit_displayio_ssd1306`, `adafruit_display_text`, `adafruit_bus_device`, `adafruit_ticks`).
3. Copy `firmware/boot.py`, `firmware/code.py`, `firmware/lake_boot.py`, `firmware/lake_host.py`, `firmware/lake_rgb.py`, and `firmware/LAKE_Deck.html` to `CIRCUITPY/` (or grab `lake-macropad-fw-v1.3.0.zip` from [Releases](https://github.com/Kostyak29/LakeDeck/releases/latest)).

### Building from Source

Prerequisites: Node.js 20+, Rust stable, and [Tauri v2 prerequisites](https://tauri.app/start/prerequisites) (WebView2 on Windows, Xcode CLT on macOS, `libwebkit2gtk-4.1-dev` / `libappindicator3-dev` / `librsvg2-dev` / `libasound2-dev` / `libudev-dev` / `xdotool` on Linux).

```bash
cd lake-deck
npm ci
npm run build
cargo test --manifest-path src-tauri/Cargo.toml
npx tauri build
```

Push a version tag matching `lake-deck/package.json`, `lake-deck/src-tauri/tauri.conf.json`, and `lake-deck/src-tauri/Cargo.toml` to trigger [`.github/workflows/release.yml`](.github/workflows/release.yml):

```bash
git tag v1.3.0
git push origin v1.3.0
```

## Repository Structure

| Path | Description |
|---|---|
| [`lake-deck/`](lake-deck/) | Tauri v2 + React + Rust desktop app (**LakeDeck** v1.3.0) |
| [`firmware/`](firmware/) | CircuitPython 11 + KMK firmware (`boot.py`, `code.py`, `lake_boot.py`, `lake_host.py`, `lake_rgb.py`) & `LAKE_Deck.html` |
| [`sample-plugins/`](sample-plugins/) | Example Stream Deck SDK v2 / OpenAction plugin (`com.lake.counter.streamDeckPlugin`) |
| [`scheme/`](scheme/) | KiCad 8 schematic & 70×50 mm perfboard PCB layout |
| [`3D_models/`](3D_models/) | Print-ready 3D CAD files (`.stl`, `.3mf`): case, bezel, diffuser, TPU feet, knob & USB cover |
| [`renders/`](renders/) | V2 enclosure renders & tutorial preview assets |
| [`ARCHITECTURE.md`](ARCHITECTURE.md) | Desktop app architecture & threading model |
| [`HARDWARE_PROTOCOL.md`](HARDWARE_PROTOCOL.md) | USB CDC framed binary protocol & Linux `udev` rules |
| [`.github/workflows/release.yml`](.github/workflows/release.yml) | Automated Windows, macOS, Linux & RP2040 firmware release pipeline |

## Showcase

| Main Workspace & Folders | OLED / RGB Studio |
|---|---|
| ![LakeDeck main workspace](.github/readme/mainmenu.png) | ![LakeDeck RGB Studio](.github/readme/rgbfx.png) |
