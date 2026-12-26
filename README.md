# LakeDeck

DIY 3×3 USB macropad built on **RP2040-Zero**, **SSD1315 128×64 OLED** (yellow top 16 px / blue bottom 48 px), **EC11 rotary encoder**, and a **24-LED WS2812B ring**, paired with the cross-platform **LAKE Deck** desktop studio (Windows / macOS / Linux).

## Quick-Start Tutorial

https://github.com/user-attachments/assets/a0a48ea9-96f8-4038-9954-bb4a434792a0

> Need the full 1080p file offline? [Download `lake-deck-tutorial_en_v01.mp4` (`1:32`, 16.4 MB)](https://github.com/Kostyak29/LakeDeck/releases/download/v1.3.0/lake-deck-tutorial_en_v01.mp4) from Release `v1.3.0`.

## Repository Structure

| Path | Description |
|---|---|
| `lake-deck/` | Tauri v2 + React + Rust desktop app (**LAKE Deck** v1.2.0) |
| `firmware/` | CircuitPython 11 + KMK firmware (`boot.py`, `code.py`, `lake_host.py`, `lake_rgb.py`) & offline `LAKE_Studio.html` |
| `scheme/` | KiCad 8 schematic & 70×50 mm perfboard PCB layout |
| `3D_models/` | Print-ready 3D CAD files (`.stl`, `.3mf`) including case, bezel, diffuser, TPU feet, knob & USB cover |
| `renders/` | Latest V2 enclosure renders |
| `ARCHITECTURE.md` | Desktop app architecture overview |
| `HARDWARE_PROTOCOL.md` | USB CDC framed binary protocol between host & RP2040 |
| `.github/workflows/release.yml` | Automated release build for Windows (`.exe` / `.msi`), macOS (`.dmg`), Linux (`.AppImage` / `.deb`), and RP2040 firmware `.zip` |

## Hardware Pinout (RP2040-Zero)

| Component | RP2040-Zero Pins | Power |
|---|---|---|
| OLED SSD1315 (I2C0) | `SDA → GP0`, `SCL → GP1` | `3V3` + `GND` |
| WS2812B 24-LED Ring | `DI → GP2` (`DO` NC) | `5V` + `GND` |
| 3×3 Switches (direct pin) | `GP3` – `GP11` | common `GND` |
| EC11 Rotary Encoder | `A → GP13`, `B → GP12`, `SW → GP14` | common `GND` |

## Features

- **Dual Mode:** live USB CDC host streaming via **LAKE Deck** + automatic fallback to standalone **KMK** (`config.json` + `oled.bmp` on `CIRCUITPY`) when disconnected.
- **Multi-Page Layers & Folders:** unlimited pages (default: `MAIN` and `RGB & FX`), nested folders, sticky slots, and encoder remapping.
- **OLED & RGB Studio:** yellow/blue dual-zone Smart Grid, custom text, GIF/image dithering, screensaver, WS2812B effects & reactive flash.
- **Plugin System:** OpenAction / Stream Deck WebSocket v2 compatible (`.streamDeckPlugin` / `.zip`).
- **One-Button OTA Updates:** Settings → **UPDATES (OTA)** → **`UPDATE ALL (APP + FW)`** checks [`Kostyak29/LakeDeck`](https://github.com/Kostyak29/LakeDeck/releases) Releases, flashes newer RP2040 firmware first (with automatic backup + soft reboot), and then downloads & launches the new desktop app installer.

## Building LAKE Deck Locally

Prerequisites: Node.js 20+, Rust stable, and Tauri v2 platform prerequisites (WebView2 on Windows, Xcode CLT on macOS, webkit2gtk/udev/asound2 on Linux).

```bash
cd lake-deck
npm ci
npm run build
cargo test --manifest-path src-tauri/Cargo.toml
npx tauri build
```

## Windows Installers & Releases

Push a matching tag (e.g. `v1.2.0` matching `lake-deck/package.json`, `lake-deck/src-tauri/tauri.conf.json`, and `lake-deck/src-tauri/Cargo.toml`):

```bash
git tag v1.2.0
git push origin v1.2.0
```

GitHub Actions (`.github/workflows/release.yml`) will automatically:
1. Package `lake-macropad-fw-v1.2.0.zip` (`boot.py`, `code.py`, `lake_host.py`, `lake_rgb.py`).
2. Run frontend build and `cargo test` on Windows, macOS, and Linux.
3. Build and attach Windows NSIS (`.exe`, per-user install), Windows WiX (`.msi`), macOS (`.dmg`), and Linux (`.AppImage` / `.deb`) installers to a single GitHub Release for one-button OTA updates.

> Note: Sleep mode is temporarily disabled while being reworked; OLED screensaver (`SS(s)`) remains active.

## Standalone Firmware Setup (Optional)

1. Flash CircuitPython 11 for **Waveshare RP2040-Zero**.
2. Copy `kmk/` and required CircuitPython libraries (`neopixel`, `adafruit_displayio_ssd1306`, `adafruit_display_text`, `adafruit_bus_device`, `adafruit_ticks`).
3. Copy `firmware/boot.py`, `firmware/code.py`, `firmware/lake_host.py`, and `firmware/lake_rgb.py` to `CIRCUITPY/`.
