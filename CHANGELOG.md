# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [1.0.3] - 2026-12-09

### Fixed
- **Windows 11 26H2 + MttVDD stability (Code 43 / UMDF crash):** stopped sending `RELOAD_DRIVER` and `SETDISPLAYCOUNT 0` on session teardown/reconnect (which triggered `WUDFUnhandledException 0xC0000005` in `WUDFx02000.dll` on Windows 11 26H2 and tripped the 5-restart Code 43 limit); teardown now detaches the virtual display cleanly via GDI (`ChangeDisplaySettingsExW`).
- **Rotated Windows virtual monitor detection:** `find_matching_devmode` and `has_display_mode` now enumerate modes with `EnumDisplaySettingsExW(..., EDS_ROTATEDMODE)` filtered to `DMDO_DEFAULT`, and `apply_display_mode` explicitly resets `DM_DISPLAYORIENTATION` to `0°` so a previously rotated virtual display no longer causes mode-matching failures.

## [1.0.2] - 2026-12-02

### Changed
- **On-demand Windows virtual display:** `vdd_settings.default.xml` now starts with `<count>0</count>` and host shutdown resets the driver to `0` monitors (`SETDISPLAYCOUNT 0` + `RELOAD_DRIVER`) so the virtual display only exists while streaming.

### Fixed
- **Windows x64 MttVDD packaging & MSI installation:** switched to the `x64` (`NTamd64` / `PE 0x8664`) driver archive instead of ARM64, added architecture checks in `build-msi.ps1` and `build-portable.ps1`, sequenced `InstallMttVddDriver` before `InstallFinalize`, and fixed UTF-16 LE `MttVDD.inf` decoding and stderr capture in PowerShell 5.1.
- **Standalone `jmultidisplay-vdd.exe` helper:** moved Windows VDD setup into a statically linked (`+crt-static`) console binary with no GStreamer or `VCRUNTIME140.dll` dependency, creating `Root\MttVDD` idempotently and verifying device status via `CM_Get_DevNode_Status`.
- **Windows virtual display activation:** `platform_windows.rs` now applies the `DEVMODEW` enumerated by the driver with automatic fallback to `SetDisplayConfig(SDC_TOPOLOGY_EXTEND | SDC_APPLY)` when `ChangeDisplaySettingsExW` returns `-1`.
- **Cross-platform GUI unit test:** used native path separators in `bundled_adb_detection_matches_only_install_tree`.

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

[Unreleased]: https://github.com/Jaludex/jmultidisplay/compare/v1.0.3...HEAD
[1.0.3]: https://github.com/Jaludex/jmultidisplay/compare/v1.0.2...v1.0.3
[1.0.2]: https://github.com/Jaludex/jmultidisplay/compare/v1.0.1...v1.0.2
[1.0.1]: https://github.com/Jaludex/jmultidisplay/compare/v1.0.0...v1.0.1
[1.0.0]: https://github.com/Jaludex/jmultidisplay/releases/tag/v1.0.0
