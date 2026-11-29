# Configuración del entorno de desarrollo

## Fedora 44 (KDE Wayland)

### Ya presentes en el sistema base
- `rustc` / `cargo`
- `pipewire`, `gstreamer1`, `gstreamer1-plugin-pipewire`, `krfb` (`krfb-virtualmonitor` para crear salidas virtuales en KDE Wayland), `python3-gobject`
- `nvh264enc` (NVENC en RTX 4050) y `openh264enc` (respaldo por software)
- Android SDK en `~/Android/Sdk` (`platform-tools/adb`, `build-tools/36.0.0`, `platforms/android-37.0`)

### Paquetes de desarrollo necesarios para F1 (host en Rust)

Ejecuta con permisos de administrador antes de compilar los crates de GStreamer/PipeWire en Rust:

```bash
sudo dnf install \
  gstreamer1-devel \
  gstreamer1-plugins-base-devel \
  pipewire-devel \
  clang-devel \
  dbus-devel \
  wayland-devel \
  pkgconf-pkg-config
```

Opcional: instalar `android-tools` para tener `adb` en el `PATH` (si no, usar `~/Android/Sdk/platform-tools/adb`):

```bash
sudo dnf install android-tools
```

Opcional: RPM Fusion para decodificadores/codificadores adicionales (por ejemplo VA-API H.264 en Intel):

```bash
sudo dnf install https://mirrors.rpmfusion.org/free/fedora/rpmfusion-free-release-$(rpm -E %fedora).noarch.rpm
sudo dnf install intel-media-driver gstreamer1-plugins-bad-freeworld gstreamer1-plugins-ugly
```

## Android

- Dispositivo con **Depuración USB** activada y autorizada para este equipo.
- Redirección de puerto por cable:

```bash
~/Android/Sdk/platform-tools/adb reverse tcp:27183 tcp:27183
```

- El proyecto `android/` incluye su propio Gradle Wrapper (`./gradlew`). `android/local.properties` (ignorado por Git) apunta a `sdk.dir=/home/Jaludex/Android/Sdk`.

## Windows 10/11 (para F3)

- Visual Studio Build Tools 2022 (carga de trabajo C++) y Rust con target `x86_64-pc-windows-msvc`.
- Instalador oficial de GStreamer MSVC (runtime + development).
- Driver de monitor virtual ya firmado: `Virtual-Display-Driver` (VDD) o `SudoVDA`.
