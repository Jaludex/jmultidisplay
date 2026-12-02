# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [1.0.1] - 2026-12-02

### Added
- **Desktop shortcut** on Windows MSI installation (`DesktopFolder`) launching `jmultidisplay-host.exe --gui`.
- **Start with system (minimized)** toggle in the desktop GUI (disabled by default; writes a quoted per-user `HKCU\...\Run` entry on Windows and `~/.config/autostart/jmultidisplay.desktop` on Linux, launching with `--gui --minimized`).

### Fixed
- **Windows MttVDD installation on clean PCs:** the MSI and portable helper (`install-vdd.ps1`) now verify `mttvdd.cat` before trusting the SignPath publisher certificate in `LocalMachine\TrustedPublisher`, create the `Root\MttVDD` root-enumerated device node idempotently via SetupAPI (`--install-vdd`), bind `MttVDD.inf` via `UpdateDriverForPlugAndPlayDevicesW`, and grant `Users` read/write permissions strictly on `C:\VirtualDisplayDriver\vdd_settings.xml`.
- **Clean shutdown and uninstallation on Windows:** closing the main window (`X`) now always stops the server and exits (keeping the dedicated **Hide** button for minimizing to tray), properly drops the Windows `TrayIcon`, runs `adb kill-server` on exit for the bundled `adb.exe`, removes `Root\MttVDD` + `HKCU\...\Run\JMultiDisplay` on uninstall, and closes any running host via WiX `CloseApplication`.

## [1.0.0] - 2026-12-02

### Added
- **Initial release** of **JMultiDisplay** under **GPL-3.0-or-later**.
- **Desktop host (`jmultidisplay-host` in Rust + Slint):**
  - Native virtual monitors on **Linux** (`xdg-desktop-portal` ScreenCast with `krfb-virtualmonitor` fallback, X11 `xrandr`/`xinput`, and wlroots/Hyprland/Sway) and **Windows 10/11** (`MttVDD` + DXGI capture).
  - Hardware-accelerated **H.264** and **HEVC (H.265)** encoding (`NVENC`, `QuickSync`, `AMF`, `Media Foundation`, `VA-API`) with multithreaded `OpenH264` software fallback and decoder limit negotiation (`HELLO` v2).
  - Dual transport: **USB (`adb reverse`)** and **encrypted local WiFi** (mDNS discovery, PIN/QR pairing, `rustls` TLS with SHA-256 pinning for control, and `AES-128-GCM` UDP video with interleaved `XOR-FEC` and adaptive AIMD bitrate).
  - Native 10-finger multitouch (`/dev/uinput` on Linux; `CreateSyntheticPointerDevice` on Windows) and absolute pointer mode, hot rotation, 4-side positioning, persistent per-device profiles, bilingual UI (`EN`/`ES`), and system tray support.
- **Android client (`com.jaludex.jmultidisplay`, Android 8.0+ / API 26+):**
  - Hardware `MediaCodec` (`H.264` / `HEVC`) decoding with frame pacing, non-blocking 10-finger touch forwarding, dedicated USB/WiFi screens, and Jetpack Compose settings.
- **Packaging & CI/CD:**
  - Windows `.msi` installer (with MttVDD + uninstaller) and portable `.zip`, Linux `.rpm` and portable `.tar.gz`, signed release `.apk`, and GitHub Actions CI + tag-based Release workflows.
  - Bilingual documentation (`README.md`, `README.es.md`, `docs/en/`, `docs/es/`).

[Unreleased]: https://github.com/Jaludex/jmultidisplay/compare/v1.0.1...HEAD
[1.0.1]: https://github.com/Jaludex/jmultidisplay/compare/v1.0.0...v1.0.1
[1.0.0]: https://github.com/Jaludex/jmultidisplay/releases/tag/v1.0.0
