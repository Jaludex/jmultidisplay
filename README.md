<div align="center">
  <img src="assets/logo-adaptive.svg" alt="JMultiDisplay logo" width="112" height="112" />
  <h1>JMultiDisplay</h1>
  <p>Turn an Android phone or tablet into a secondary virtual display with multitouch input for Linux and Windows over USB or encrypted local WiFi.</p>
  <p>
    <a href="https://github.com/Jaludex/jmultidisplay/actions/workflows/ci.yml"><img src="https://github.com/Jaludex/jmultidisplay/actions/workflows/ci.yml/badge.svg" alt="CI" /></a>
    <a href="LICENSE"><img src="https://img.shields.io/badge/License-GPL--3.0--or--later-blue.svg" alt="License: GPL-3.0-or-later" /></a>
    <a href="https://github.com/Jaludex/jmultidisplay/releases"><img src="https://img.shields.io/github/v/release/Jaludex/jmultidisplay?include_prereleases" alt="Releases" /></a>
  </p>
  <p><strong>English</strong> | <a href="README.es.md">Español</a> · <a href="https://jaludex.github.io/jmultidisplay/">Website</a></p>
</div>

---

<p align="center">
  <img src="assets/screenshot-host.png" alt="JMultiDisplay desktop host GUI" height="320" />
  &nbsp;&nbsp;
  <img src="assets/screenshot-android.png" alt="JMultiDisplay Android app initial screen" height="320" />
</p>

## Features

- **Native virtual displays:**
  - **Linux:** `xdg-desktop-portal` ScreenCast (KDE / GNOME Wayland with embedded cursor and `krfb-virtualmonitor` fallback), X11 (`xrandr`/`xinput`), and wlroots/Hyprland/Sway headless outputs.
  - **Windows 10/11:** `Virtual-Display-Driver` (`MttVDD`) + DXGI (`d3d11screencapturesrc`) capture with gapless automatic positioning.
- **Dual transport (USB & WiFi):**
  - **USB (`adb reverse`):** plug-and-play tunnel over USB Debugging.
  - **Local WiFi:** mDNS discovery (`_jmultidisplay._tcp`), PIN/QR pairing, `rustls` TLS control channel with SHA-256 certificate pinning, and `AES-128-GCM` encrypted UDP video with `XOR-FEC` recovery and AIMD adaptive bitrate.
- **Hardware-accelerated H.264 & HEVC (H.265):** auto-detects `NVENC`, `QuickSync`, `AMF`, `Media Foundation`, `VA-API` (with multithreaded `OpenH264` software fallback) and negotiates real Android `MediaCodec` resolution/codec limits via `HELLO`.
- **Multitouch & desktop integration:** native 10-finger touch (`/dev/uinput` bound to the virtual output on Wayland; `InjectSyntheticPointerInput` on Windows) or absolute pointer mode, hot rotation without recreating the virtual monitor, 4-side relative positioning, persistent per-device profiles, bilingual UI (`EN`/`ES`), and system tray integration.

## Download & Installation

Prebuilt packages are published on the [GitHub Releases](https://github.com/Jaludex/jmultidisplay/releases) page:

### Windows 10/11 (x64)
- **Installer (`JMultiDisplay-*-x64.msi`):** single-package installer that bundles `jmultidisplay-host.exe`, minimal GStreamer MSVC runtime, `adb.exe`, and signed `MttVDD` driver (`pnputil`), plus Start Menu shortcut and full uninstaller (removing installed files, environment entries, and MttVDD).
- **Portable (`JMultiDisplay-*-win-x64-portable.zip`):** extract and run `JMultiDisplay.cmd` (configures `PATH` and `GST_PLUGIN_PATH` for that session only). See `README-PORTABLE.txt` inside the archive if MttVDD is not yet installed on the PC.

### Linux (x86_64)
- **RPM (`jmultidisplay-*.fc*.x86_64.rpm`):** installs `jmultidisplay-host`, `.desktop` entry, `hicolor` icons, and the `uinput` udev rule (`99-jmultidisplay-uinput.rules` with `TAG+="uaccess"`).
- **Portable (`jmultidisplay-*-linux-x86_64-portable.tar.gz`):** extract and launch `./jmultidisplay.sh` (requires system GStreamer 1.0 + `adb` if using USB).

### Android
- **APK (`JMultiDisplay-*-android.apk`):** requires **Android 8.0 (API 26)+**. Install the signed release APK on your phone or tablet.

## Quick Start

### Over USB
1. Enable **USB Debugging** on your Android device (both the host panel and the Android app include a built-in step-by-step guide).
2. Connect the device via USB and accept the debugging authorization prompt.
3. Open **JMultiDisplay** on your PC, choose position/mode/codec, and click **Start streaming**, then open **JMultiDisplay** on Android (or tap **USB Connection**).

### Over Local WiFi (LAN)
1. Enable **Local WiFi (mDNS + TLS + PIN)** on the desktop host and click **Start streaming** to display the pairing PIN (and optional QR / `jmd://` URI in CLI).
2. Open **JMultiDisplay** on Android → **Wireless connection**, select the discovered host (or enter its IP/port), and enter the PIN.

## Compatibility & Benchmarks

| Platform | Virtual Display Backend | Video Encoders | Touch Input |
| :--- | :--- | :--- | :--- |
| **Linux (KDE/GNOME Wayland)** | `xdg-desktop-portal` / `krfb-virtualmonitor` | `nvh264enc`, `nvh265enc`, `vah264enc`, `vah265enc`, `openh264enc` | `/dev/uinput` Multi-Touch Type B (`outputName` bound) |
| **Linux (X11 / Sway / Hyprland)** | `xrandr` / `wlr-randr` / `hyprctl` / `swaymsg` | Same as above | `/dev/uinput` / `xinput` |
| **Windows 10/11** | `MttVDD` (`Virtual-Display-Driver`) | `nvh264enc`, `nvh265enc`, `qsvh264enc`, `qsvh265enc`, `amfh264enc`, `amfh265enc`, `mfh264enc`, `mfh265enc`, `openh264enc` | `CreateSyntheticPointerDevice` (`PT_TOUCH`) / `SendInput` |
| **Android 8.0+ (API 26+)** | `MediaCodec` (`video/hevc` & `video/avc`) | — | Non-blocking 10-finger capture |

Detailed measurements and protocol specs:
- [docs/en/benchmarks/linux-encoders.md](docs/en/benchmarks/linux-encoders.md)
- [docs/en/benchmarks/windows-encoders.md](docs/en/benchmarks/windows-encoders.md)
- [docs/en/benchmarks/wifi-vs-usb.md](docs/en/benchmarks/wifi-vs-usb.md)
- [docs/en/protocol.md](docs/en/protocol.md)

## Building from Source

See [docs/en/setup.md](docs/en/setup.md) for required system packages (GStreamer dev headers, Wayland/D-Bus on Linux, Rust MSVC + GStreamer MSVC on Windows, Android SDK).

```bash
# Host (Linux or Windows)
cargo test --manifest-path host/Cargo.toml
cargo clippy --manifest-path host/Cargo.toml --all-targets -- -D warnings
cargo build --release --manifest-path host/Cargo.toml

# Android client
cd android && ./gradlew test assembleDebug
```

Packaging scripts live under [packaging/](packaging/):
- Linux: `packaging/linux/build-rpm.sh` and `packaging/linux/build-portable.sh`
- Windows: `packaging/windows/build-msi.ps1` (requires WiX Toolset v5+) and `packaging/windows/build-portable.ps1`
- Android: `packaging/android/build-release.sh`

## License & Credits

JMultiDisplay is licensed under **GPL-3.0-or-later** — see [LICENSE](LICENSE) and [THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md) for full license texts and third-party notices.

Created by **Jaludex**, built with [Slint](https://slint.dev/) (GPL-3.0), [GStreamer](https://gstreamer.freedesktop.org/) (LGPL-2.1-or-later), [rustls](https://github.com/rustls/rustls), [Virtual-Display-Driver (MttVDD)](https://github.com/VirtualDrivers/Virtual-Display-Driver), and Android Platform Tools (`adb`).
