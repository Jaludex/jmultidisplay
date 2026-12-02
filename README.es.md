<div align="center">
  <img src="assets/logo-adaptive.svg" alt="Logo de JMultiDisplay" width="112" height="112" />
  <h1>JMultiDisplay</h1>
  <p>Convierte un teléfono o tablet Android en una pantalla virtual secundaria con entrada multitáctil para Linux y Windows por USB o WiFi local cifrado.</p>
  <p>
    <a href="https://github.com/Jaludex/jmultidisplay/actions/workflows/ci.yml"><img src="https://github.com/Jaludex/jmultidisplay/actions/workflows/ci.yml/badge.svg" alt="CI" /></a>
    <a href="LICENSE"><img src="https://img.shields.io/badge/License-GPL--3.0--or--later-blue.svg" alt="Licencia: GPL-3.0-or-later" /></a>
    <a href="https://github.com/Jaludex/jmultidisplay/releases"><img src="https://img.shields.io/github/v/release/Jaludex/jmultidisplay?include_prereleases" alt="Releases" /></a>
  </p>
  <p><a href="README.md">English</a> | <strong>Español</strong> · <a href="https://jaludex.github.io/jmultidisplay/">Sitio web</a></p>
</div>

---

<p align="center">
  <img src="assets/screenshot-host.png" alt="Interfaz de escritorio de JMultiDisplay" height="320" />
  &nbsp;&nbsp;
  <img src="assets/screenshot-android.png" alt="Pantalla inicial de JMultiDisplay en Android" height="320" />
</p>

## Características

- **Monitores virtuales nativos:**
  - **Linux:** `xdg-desktop-portal` ScreenCast (KDE / GNOME Wayland con cursor integrado y respaldo `krfb-virtualmonitor`), X11 (`xrandr`/`xinput`) y salidas headless en wlroots/Hyprland/Sway.
  - **Windows 10/11:** `Virtual-Display-Driver` (`MttVDD`) + captura DXGI (`d3d11screencapturesrc`) con posicionamiento automático sin huecos.
- **Transporte dual (USB y WiFi):**
  - **USB (`adb reverse`):** conexión directa por Depuración USB.
  - **WiFi local:** descubrimiento mDNS (`_jmultidisplay._tcp`), emparejamiento por PIN/QR, canal de control `rustls` TLS con pinning SHA-256 y video UDP cifrado (`AES-128-GCM`) con recuperación `XOR-FEC` y bitrate adaptativo AIMD.
- **H.264 y HEVC (H.265) por hardware:** detección automática de `NVENC`, `QuickSync`, `AMF`, `Media Foundation` y `VA-API` (con respaldo por software `OpenH264` multihilo) y negociación de límites reales del decodificador Android (`MediaCodec`) en `HELLO`.
- **Multitáctil e integración de escritorio:** entrada táctil nativa hasta 10 dedos (`/dev/uinput` enlazado a la salida virtual en Wayland; `InjectSyntheticPointerInput` en Windows) o modo puntero absoluto, rotación en caliente sin recrear el monitor, posición relativa en los 4 lados, perfiles persistentes por dispositivo, interfaz bilingüe (`ES`/`EN`) e icono en bandeja del sistema.

## Descarga e instalación

Los paquetes compilados se publican en [GitHub Releases](https://github.com/Jaludex/jmultidisplay/releases):

### Windows 10/11 (x64)
- **Instalador (`JMultiDisplay-*-x64.msi`):** instalador único que incluye `jmultidisplay-host.exe`, runtime mínimo de GStreamer MSVC, `adb.exe` y el driver `MttVDD` firmado (`pnputil`), además de acceso directo en el Menú Inicio y desinstalador completo (elimina archivos, variables de entorno y el driver MttVDD).
- **Portable (`JMultiDisplay-*-win-x64-portable.zip`):** descomprime y ejecuta `JMultiDisplay.cmd` (configura `PATH` y `GST_PLUGIN_PATH` solo para esa ejecución). Consulta `README-PORTABLE.txt` dentro del zip si el PC aún no tiene instalado MttVDD.

### Linux (x86_64)
- **RPM (`jmultidisplay-*.fc*.x86_64.rpm`):** instala `jmultidisplay-host`, lanzador `.desktop`, iconos `hicolor` y la regla `udev` para `/dev/uinput` (`99-jmultidisplay-uinput.rules` con `TAG+="uaccess"`).
- **Portable (`jmultidisplay-*-linux-x86_64-portable.tar.gz`):** descomprime y ejecuta `./jmultidisplay.sh` (requiere GStreamer 1.0 en el sistema y `adb` si se usa por USB).

### Android
- **APK (`JMultiDisplay-*-android.apk`):** requiere **Android 8.0 (API 26)+**. Instala el APK firmado en tu teléfono o tablet.

## Guía rápida

### Por USB
1. Activa la **Depuración USB** en Android (tanto el panel del host como la app Android incluyen una guía interactiva paso a paso).
2. Conecta el cable USB y acepta el aviso de autorización de depuración.
3. Abre **JMultiDisplay** en el PC, elige posición/modo/códec y pulsa **Iniciar transmisión**; luego abre **JMultiDisplay** en Android (o toca **Conexión USB**).

### Por WiFi local (LAN)
1. Marca **WiFi local (mDNS + TLS + PIN)** en el host de escritorio y pulsa **Iniciar transmisión** para ver el PIN de emparejamiento (y QR / URI `jmd://` opcional en CLI).
2. Abre **JMultiDisplay** en Android → **Conexión inalámbrica**, selecciona el host detectado (o escribe su IP/puerto) e introduce el PIN.

## Compatibilidad y benchmarks

| Plataforma | Backend de pantalla virtual | Codificadores de video | Entrada táctil |
| :--- | :--- | :--- | :--- |
| **Linux (KDE/GNOME Wayland)** | `xdg-desktop-portal` / `krfb-virtualmonitor` | `nvh264enc`, `nvh265enc`, `vah264enc`, `vah265enc`, `openh264enc` | `/dev/uinput` Multi-Touch Tipo B (`outputName` enlazado) |
| **Linux (X11 / Sway / Hyprland)** | `xrandr` / `wlr-randr` / `hyprctl` / `swaymsg` | Igual que arriba | `/dev/uinput` / `xinput` |
| **Windows 10/11** | `MttVDD` (`Virtual-Display-Driver`) | `nvh264enc`, `nvh265enc`, `qsvh264enc`, `qsvh265enc`, `amfh264enc`, `amfh265enc`, `mfh264enc`, `mfh265enc`, `openh264enc` | `CreateSyntheticPointerDevice` (`PT_TOUCH`) / `SendInput` |
| **Android 8.0+ (API 26+)** | `MediaCodec` (`video/hevc` y `video/avc`) | — | Captura no bloqueante hasta 10 dedos |

Mediciones detalladas y especificación de protocolo:
- [docs/es/benchmarks/linux-encoders.md](docs/es/benchmarks/linux-encoders.md)
- [docs/es/benchmarks/windows-encoders.md](docs/es/benchmarks/windows-encoders.md)
- [docs/es/benchmarks/wifi-vs-usb.md](docs/es/benchmarks/wifi-vs-usb.md)
- [docs/es/protocol.md](docs/es/protocol.md)

## Compilación desde código fuente

Consulta [docs/es/setup.md](docs/es/setup.md) para ver los paquetes del sistema necesarios (cabeceras dev de GStreamer, Wayland/D-Bus en Linux, Rust MSVC + GStreamer MSVC en Windows y Android SDK).

```bash
# Host (Linux o Windows)
cargo test --manifest-path host/Cargo.toml
cargo clippy --manifest-path host/Cargo.toml --all-targets -- -D warnings
cargo build --release --manifest-path host/Cargo.toml

# Cliente Android
cd android && ./gradlew test assembleDebug
```

Los scripts de empaquetado están en [packaging/](packaging/):
- Linux: `packaging/linux/build-rpm.sh` y `packaging/linux/build-portable.sh`
- Windows: `packaging/windows/build-msi.ps1` (requiere WiX Toolset v5+) y `packaging/windows/build-portable.ps1`
- Android: `packaging/android/build-release.sh`

## Licencia y créditos

JMultiDisplay se distribuye bajo licencia **GPL-3.0-or-later** — consulta [LICENSE](LICENSE) y [THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md) para los textos completos y avisos de terceros.

Creado por **Jaludex**, construido con [Slint](https://slint.dev/) (GPL-3.0), [GStreamer](https://gstreamer.freedesktop.org/) (LGPL-2.1-or-later), [rustls](https://github.com/rustls/rustls), [Virtual-Display-Driver (MttVDD)](https://github.com/VirtualDrivers/Virtual-Display-Driver) y Android Platform Tools (`adb`).
