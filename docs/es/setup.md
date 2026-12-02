[English](../en/setup.md) | **Español**

# Configuración del entorno y compilación

Guía para preparar el entorno de desarrollo, compilar desde código fuente y empaquetar **JMultiDisplay** en Linux, Windows 10/11 y Android.

---

## Linux (host en Rust)

### Requisitos de compilación y ejecución

- **Rust** (`rustup` / `rustc` + `cargo` estables).
- **GStreamer 1.0** (`gstreamer1`, plugins `base`, `good`, `bad` y `pipewire-gstreamer` en ejecución).
- **Android Platform Tools** (`adb`) para conexión por USB (opcional si solo usas WiFi local).

#### Fedora / RHEL

```bash
sudo dnf install \
  gstreamer1-devel \
  gstreamer1-plugins-base-devel \
  pipewire-devel \
  clang-devel \
  dbus-devel \
  wayland-devel \
  pkgconf-pkg-config \
  android-tools
```

Opcional (codificación H.264/HEVC por VA-API en Intel/AMD si los repositorios base no la incluyen): instalar `intel-media-driver`, `gstreamer1-plugins-bad-freeworld` y `gstreamer1-plugins-ugly` desde RPM Fusion.

#### Debian / Ubuntu

```bash
sudo apt-get update && sudo apt-get install -y \
  pkg-config \
  libgstreamer1.0-dev \
  libgstreamer-plugins-base1.0-dev \
  libdbus-1-dev \
  libwayland-dev \
  libxkbcommon-dev \
  libfontconfig1-dev \
  gstreamer1.0-plugins-good \
  gstreamer1.0-plugins-bad \
  gstreamer1.0-pipewire \
  adb
```

### Permisos para entrada táctil (`/dev/uinput`)

Al instalar el paquete RPM se copia automáticamente la regla `udev` de [packaging/linux/99-jmultidisplay-uinput.rules](../../packaging/linux/99-jmultidisplay-uinput.rules) (`TAG+="uaccess"`). Si ejecutas el binario compilado manualmente o desde la versión portable:

```bash
sudo cp packaging/linux/99-jmultidisplay-uinput.rules /etc/udev/rules.d/
sudo udevadm control --reload-rules
sudo udevadm trigger --subsystem-match=misc --sysname-match=uinput
```

### Compilar y empaquetar en Linux

```bash
cargo test --manifest-path host/Cargo.toml
cargo clippy --manifest-path host/Cargo.toml --all-targets -- -D warnings
cargo build --release --manifest-path host/Cargo.toml

# Paquete RPM (dist/linux/*.rpm)
./packaging/linux/build-rpm.sh

# Paquete portable (dist/linux/*.tar.gz)
./packaging/linux/build-portable.sh
```

---

## Windows 10/11 (host en Rust)

### Requisitos de compilación

1. **Visual Studio Build Tools** con la carga de trabajo **Desarrollo para el escritorio con C++**.
2. **Rust** con toolchain `x86_64-pc-windows-msvc`.
3. **GStreamer MSVC (`x86_64`):** instalador oficial unificado (1.28+, incluye runtime y desarrollo). Configura las variables si no están en `PATH`:
   - `GSTREAMER_1_0_ROOT_MSVC_X86_64` apuntando a la raíz `msvc_x86_64` (ej. `C:\gstreamer\1.0\msvc_x86_64`)
   - `%GSTREAMER_1_0_ROOT_MSVC_X86_64%\bin` en `PATH`
   - `PKG_CONFIG=%GSTREAMER_1_0_ROOT_MSVC_X86_64%\bin\pkg-config.exe`
   - `PKG_CONFIG_PATH=%GSTREAMER_1_0_ROOT_MSVC_X86_64%\lib\pkgconfig`
4. **Driver de monitor virtual firmado:** [Virtual-Display-Driver (`MttVDD`)](https://github.com/VirtualDrivers/Virtual-Display-Driver) en `C:\VirtualDisplayDriver` (o pasa `-MttVddDir` al empaquetar).
5. **Android Platform Tools (`adb.exe`):** en `PATH`, en `%LOCALAPPDATA%\Android\Sdk\platform-tools`, o indicado con `-AdbDir`.
6. **WiX Toolset v5+** *(solo para generar el `.msi`)* con la extensión `WixToolset.Util.wixext`:
   ```powershell
   dotnet tool install --global wix --version 5.0.2
   wix extension add -g WixToolset.Util.wixext/5.0.2
   ```

### Compilar y empaquetar en Windows

```powershell
cargo test --manifest-path host/Cargo.toml
cargo clippy --manifest-path host/Cargo.toml --all-targets -- -D warnings
cargo build --release --manifest-path host/Cargo.toml

# Instalador MSI único (dist\windows\JMultiDisplay-*-x64.msi)
.\packaging\windows\build-msi.ps1 -GStreamerRoot "$env:GSTREAMER_1_0_ROOT_MSVC_X86_64" -AdbDir "<ruta-platform-tools>" -MttVddDir "C:\VirtualDisplayDriver"

# Versión portable ZIP (dist\windows\JMultiDisplay-*-win-x64-portable.zip)
.\packaging\windows\build-portable.ps1 -GStreamerRoot "$env:GSTREAMER_1_0_ROOT_MSVC_X86_64" -AdbDir "<ruta-platform-tools>" -MttVddDir "C:\VirtualDisplayDriver"
```

---

## Android (cliente Kotlin / Jetpack Compose)

### Requisitos

- **JDK 17**
- **Android SDK** (`compileSdk 37`, `build-tools 36.0.0`, mínimo **Android 8.0 / API 26**). El proyecto usa Gradle Wrapper (`android/gradlew`).
- Si usas conexión por cable, activa **Depuración USB** en el dispositivo y autoriza el equipo. El host ejecuta `adb reverse tcp:27183 tcp:27183` automáticamente al conectar desde la interfaz gráfica (o manualmente si lanzas `--cli`).

### Compilar, probar y firmar APK

```bash
cd android
./gradlew test assembleDebug
```

Para generar el APK de distribución (`dist/android/`):

```bash
./packaging/android/build-release.sh
```

Si existe `android/keystore.properties` (ignorado en Git) o las variables `JMD_KEYSTORE_PATH`, `JMD_KEYSTORE_PASSWORD`, `JMD_KEY_ALIAS` y `JMD_KEY_PASSWORD`, el APK se firma automáticamente (`JMultiDisplay-<version>-android.apk`); en caso contrario se genera `JMultiDisplay-<version>-android-unsigned.apk`:

```properties
storeFile=release.jks
storePassword=...
keyAlias=jmultidisplay
keyPassword=...
```
