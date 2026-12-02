**English** | [Español](../es/setup.md)

# Environment Setup & Building

Guide for setting up the development environment, building from source, and packaging **JMultiDisplay** on Linux, Windows 10/11, and Android.

---

## Linux (Rust Host)

### Build and Runtime Requirements

- **Rust** (`rustup` / stable `rustc` + `cargo`).
- **GStreamer 1.0** (`gstreamer1`, `base`, `good`, `bad` plugins, and `pipewire-gstreamer` at runtime).
- **Android Platform Tools** (`adb`) for USB connections (optional if using local WiFi only).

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

Optional (VA-API H.264/HEVC hardware encoding on Intel/AMD if not included in base repos): install `intel-media-driver`, `gstreamer1-plugins-bad-freeworld`, and `gstreamer1-plugins-ugly` from RPM Fusion.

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

### Touch Input Permissions (`/dev/uinput`)

Installing the RPM package automatically installs the udev rule from [packaging/linux/99-jmultidisplay-uinput.rules](../../packaging/linux/99-jmultidisplay-uinput.rules) (`TAG+="uaccess"`). If running a manually built binary or the portable archive:

```bash
sudo cp packaging/linux/99-jmultidisplay-uinput.rules /etc/udev/rules.d/
sudo udevadm control --reload-rules
sudo udevadm trigger --subsystem-match=misc --sysname-match=uinput
```

### Building and Packaging on Linux

```bash
cargo test --manifest-path host/Cargo.toml
cargo clippy --manifest-path host/Cargo.toml --all-targets -- -D warnings
cargo build --release --manifest-path host/Cargo.toml

# RPM package (dist/linux/*.rpm)
./packaging/linux/build-rpm.sh

# Portable archive (dist/linux/*.tar.gz)
./packaging/linux/build-portable.sh
```

---

## Windows 10/11 (Rust Host)

### Build Requirements

1. **Visual Studio Build Tools** with the **Desktop development with C++** workload.
2. **Rust** using the `x86_64-pc-windows-msvc` toolchain.
3. **GStreamer MSVC (`x86_64`):** official unified installer (1.28+, includes runtime and development files). Set these variables if not already on `PATH`:
   - `GSTREAMER_1_0_ROOT_MSVC_X86_64` pointing to the `msvc_x86_64` root (e.g. `C:\gstreamer\1.0\msvc_x86_64`)
   - `%GSTREAMER_1_0_ROOT_MSVC_X86_64%\bin` on `PATH`
   - `PKG_CONFIG=%GSTREAMER_1_0_ROOT_MSVC_X86_64%\bin\pkg-config.exe`
   - `PKG_CONFIG_PATH=%GSTREAMER_1_0_ROOT_MSVC_X86_64%\lib\pkgconfig`
4. **Signed virtual display driver:** [Virtual-Display-Driver (`MttVDD`)](https://github.com/VirtualDrivers/Virtual-Display-Driver) at `C:\VirtualDisplayDriver` (or pass `-MttVddDir` when packaging).
5. **Android Platform Tools (`adb.exe`):** on `PATH`, in `%LOCALAPPDATA%\Android\Sdk\platform-tools`, or passed via `-AdbDir`.
6. **WiX Toolset v5+** *(only for building the `.msi`)* with `WixToolset.Util.wixext`:
   ```powershell
   dotnet tool install --global wix --version 5.0.2
   wix extension add -g WixToolset.Util.wixext/5.0.2
   ```

### Building and Packaging on Windows

```powershell
cargo test --manifest-path host/Cargo.toml
cargo clippy --manifest-path host/Cargo.toml --all-targets -- -D warnings
cargo build --release --manifest-path host/Cargo.toml

# Single-file MSI installer (dist\windows\JMultiDisplay-*-x64.msi)
.\packaging\windows\build-msi.ps1 -GStreamerRoot "$env:GSTREAMER_1_0_ROOT_MSVC_X86_64" -AdbDir "<platform-tools-path>" -MttVddDir "C:\VirtualDisplayDriver"

# Portable ZIP archive (dist\windows\JMultiDisplay-*-win-x64-portable.zip)
.\packaging\windows\build-portable.ps1 -GStreamerRoot "$env:GSTREAMER_1_0_ROOT_MSVC_X86_64" -AdbDir "<platform-tools-path>" -MttVddDir "C:\VirtualDisplayDriver"
```

---

## Android (Kotlin / Jetpack Compose Client)

### Requirements

- **JDK 17**
- **Android SDK** (`compileSdk 37`, `build-tools 36.0.0`, minimum **Android 8.0 / API 26**). The project includes the Gradle Wrapper (`android/gradlew`).
- For wired connections, enable **USB Debugging** on the device and authorize the PC. The host runs `adb reverse tcp:27183 tcp:27183` automatically from the GUI (or run it manually when using `--cli`).

### Building, Testing, and Signing the APK

```bash
cd android
./gradlew test assembleDebug
```

To build the release APK (`dist/android/`):

```bash
./packaging/android/build-release.sh
```

If `android/keystore.properties` (git-ignored) or the environment variables `JMD_KEYSTORE_PATH`, `JMD_KEYSTORE_PASSWORD`, `JMD_KEY_ALIAS`, and `JMD_KEY_PASSWORD` are set, the APK is signed automatically (`JMultiDisplay-<version>-android.apk`); otherwise `JMultiDisplay-<version>-android-unsigned.apk` is generated:

```properties
storeFile=release.jks
storePassword=...
keyAlias=jmultidisplay
keyPassword=...
```
