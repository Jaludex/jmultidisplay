# TODO — jmultidisplay

Lista viva de tareas agrupadas por fase. Si una tarea queda a medias, registrar aquí el progreso, qué se probó, qué sirvió, qué no y por qué.

## F0. Spike sin código de producción (USB + Linux Wayland KDE)

- [x] Documentar instalación de dependencias (`docs/es/setup.md` / `docs/en/setup.md`) y protocolo (`docs/es/protocol.md` / `docs/en/protocol.md`).
- [x] Crear spike host en Python (`tools/spike/virtual_screen.py`) con auto-prueba de tramas (`--selftest`), protección anti-fallback de cámara y modo `--source test`.
- [x] Crear app Android mínima (`android/`) con Gradle 9.9.3 / AGP 9.5.3 y tests de protocolo (`./gradlew test assembleDebug`).
- [x] Crear esqueleto del workspace Rust (`host/`) con el crate `protocol` (`cargo test`).
- [x] Autorizar depuración USB en Fire HD 10 (`KFMAWI`, `mt8183`, Android 9 / API 28, `1200x1920` @ `59.80 Hz`, `240 dpi`, límite HW AVC `MAX(2048, 1088)`) y completar diagnóstico de plataforma.

## F1. MVP Linux Wayland (Host en Rust)

- [x] Instalar paquetes de desarrollo en Fedora (`gstreamer1-devel`, `gstreamer1-plugins-base-devel`, `pipewire-devel`, `clang-devel`, `dbus-devel`, `wayland-devel`).
- [x] Implementar host binario en Rust (`host/app` → `jmultidisplay-host`) modularizado por plataforma (`platform_linux.rs` + stub `platform_windows.rs`) con auto-detección de codificador H.264 (`--encoder auto`: NVENC, VA-API, QSV, AMF, MF, OpenH264).
- [x] Monitor virtual KDE vía `krfb-virtualmonitor` (`LIBGL_ALWAYS_SOFTWARE=1` → DMABuf lineal `modifier=0`) + pipeline GPU zero-copy (`glupload ! [glvideoflip] ! queue ! nvh264enc`) alcanzando **~60 fps** (`TX: 61.9–64.2 fps`).
- [x] Posicionamiento automático sin huecos vía `kscreen-doctor -j` (ignora salidas espejadas con `replicationSource != 0` como `Virtual-1` y coloca `Virtual-jmultidisplay` en `1920,0` pegado al borde derecho de `eDP-1`).
- [x] Modos de resolución/rendimiento (`--mode quality|balanced|performance`):
  - `quality`: máx `1920x1080` (`1728x1080` en 16:10), `20000 kbps`, `keepalive-time=16`.
  - `balanced`: máx `1600x900` (`1440x900` en 16:10), `12000 kbps`, `keepalive-time=16`.
  - `performance`: máx `1280x720` (`1152x720` en 16:10), `8000 kbps`, `keepalive-time=12`.
- [x] Protección anti-fallback de cámara verificada (`webcam_links: 0`).
- [x] Decodificación HW en MediaTek (`OMX.MTK.VIDEO.DECODER.AVC`, `vdec-lowlatency` activo) en horizontal (`1728x1080`) y vertical (`1080x1728` → stream `1728x1080`, `KEY_ROTATION=90`).
- [x] Latencia USB medida (`PING/PONG` RTT): **1.46–4.35 ms** (< 60 ms).

## F2. Input táctil y stylus

- [x] Trama `INPUT` en protocolo v0 (`action`, `pointer_id`, `x_norm`, `y_norm` `0..=65535`) con tests compartidos en Rust y Kotlin.
- [x] Captura multitáctil no bloqueante en Android (hasta 10 dedos, `ACTION_DOWN`/`POINTER_DOWN`/`MOVE`/`POINTER_UP`/`UP` + cola `ArrayBlockingQueue` + hilo escritor `jmd-tx`).
- [x] Pantalla táctil nativa multitáctil en Linux vía `/dev/uinput` (protocolo Multi-Touch Tipo B `EV_ABS` + `INPUT_PROP_DIRECT` + `BTN_TOUCH`) vinculada automáticamente a `Virtual-jmultidisplay` por D-Bus (`org.kde.KWin.InputDevice.outputName`) para gestos nativos de Wayland (`--input pointer` mantenido como opción). Verificado en vivo (`ListTouch` + `outputName='Virtual-jmultidisplay'`).
- [ ] *(Mejora opcional F2.5)* Presión de stylus (`ABS_PRESSURE` / `TOOL_PEN`).

## F3. Host Windows 10/11 *(Siguiente paso activo)*

> **Estado listo para arrancar en Windows 11:** la arquitectura multiplataforma (`host/app/src/platform_windows.rs`), bandeja (`tray-icon`), GUI Slint bilingüe (`ES`/`EN`) con selectores de codificador Windows (`AMF`/`MF`/`NVENC`/`QSV`), negociación de límites HW (`HELLO` 24 bytes) y persistencia del monitor virtual ya están integrados en `develop`.
> **Prerrequisitos en Windows:** Rust (`x86_64-pc-windows-msvc`), GStreamer MSVC (runtime + devel + `GSTREAMER_1_0_ROOT_MSVC_X86_64` / `PATH`), `adb` (Android Platform Tools) y driver virtual.

- [x] Integrar `Virtual-Display-Driver` (MttVDD) en `host/app/src/platform_windows.rs` (actualización idempotente de `vdd_settings.xml`, recarga por `\\.\pipe\MTTVirtualDisplayPipe` con `RELOAD_DRIVER`, configuración de modo/posición sin huecos vía `ChangeDisplaySettingsExW` y cálculo de `DesktopLayout`).
- [x] Captura DXGI vía GStreamer (`d3d11screencapturesrc ! d3d11convert ! d3d11download`) + codificación HW (`nvh264enc` / `qsvh264enc` / `amfh264enc` / `mfh264enc`). Verificado `nvh264enc` a ~60 fps (`TX: 58.2–60.3 fps`) con `--source test` hacia Fire HD 10.
- [x] Inyección de input en `platform_windows.rs` con `CreateSyntheticPointerDevice` / `InjectSyntheticPointerInput` (`PT_TOUCH` multitáctil hasta 10 contactos) y `SendInput` (`MOUSEEVENTF_VIRTUALDESK` puntero absoluto).
- [x] Probar flujo nativo completo en Windows 11 desde sesión interactiva (`WinSta0\Default`, GUI Slint + bandeja + MttVDD + DXGI + NVENC + multitáctil) con **Fire HD 10**.
- [x] Probar en Windows 11 con **POCO F4 GT** (`c2a55d71`): APK debug compilado/instalado, negociación `HELLO` 24 bytes (`1080x2316 @ 120 Hz`, `dec_max=2316x8192` → monitor `1080x2312`, stream `2312x1080 rot=90°`), decodificación HW (`c2.qti.avc.decoder`), `PING RTT: 2.56–6.79 ms` y `TX: 58.1–60.4 fps` con `nvh264enc`, incluyendo flujo nativo MttVDD/DXGI vertical (`videoflip method=counterclockwise`).

## F4. Interfaz gráfica del host (Slint)

- [x] Diseñar interfaz Slint (`host/app/src/gui.rs`): lista y preparación automática de dispositivos `adb`, selector de modo (`quality`/`balanced`/`performance`), orientación (`auto`/`horizontal`/`vertical`), tipo de entrada (`táctil`/`puntero`), codificador, bitrate opcional, estado y telemetría (`fps | kbps`), iniciar/detener y ocultar en bandeja.
- [x] Añadir icono en la bandeja del sistema (`ksni` StatusNotifierItem en Linux; `tray-icon` preparado para Windows) con mostrar/ocultar, iniciar/detener y salir.

## F5. Pulido y compatibilidad

- [x] **Negociar límites reales del decodificador HW en `HELLO`:** extensión retrocompatible de 24 bytes (`max_codec_w`, `max_codec_h` vía `MediaCodecList` / `VideoCapabilities`) para aprovechar pantallas >1080p (hasta `2560x1440` en modo calidad, ej. POCO F4 GT `2400x1080`) respetando chips con tope `2048x1088` (Fire HD 10).
- [x] **Mantener vivo el monitor virtual durante desconexiones breves:** caché de `VirtualDisplay` en `run_server` con periodo de gracia de 5 s para evitar que las ventanas regresen al monitor principal ante reconexiones rápidas.
- [x] **Soporte multilenguaje (i18n) base (ES/EN):** selector dinámico `ES`/`EN` con detección de locale en la GUI Slint del host (incluyendo bandeja) y recursos `strings.xml` / `values-es/strings.xml` en Android.
- [x] **Pulido visual inicial (Host Slint + Android):** cabecera con insignia de estado en Slint, selectores preparados para encoders Windows (AMF/MF) y overlay de estado transitorio en Android mientras espera conexión (sin pintar sobre `SurfaceView`).
- [x] **Auditoría de seguridad y endurecimiento (pre-F3):** límite de payload en `read_frame` (anti-OOM DoS), contraseña de `krfb-virtualmonitor` desde `/dev/urandom`, eliminación de `static mut` en manejador de señales (`AtomicPtr`), validación de seriales ADB, validación de rangos en `CONFIG` (Android) y `--bitrate`, `allowBackup=false`, advertencia de bind no-loopback sin TLS.
- [x] **Cursor visible y fluido en la pantalla virtual (Linux KDE / GNOME Wayland):** migrado el backend por defecto de `VirtualDisplay` a `xdg-desktop-portal` ScreenCast vía `zbus` (`types=4` VIRTUAL, `cursor_mode=2` Embedded, `persist_mode=2` con `restore_token` en `~/.config/jmultidisplay/portal_token`), con detección automática del nombre de salida KScreen para vincular `/dev/uinput` y respaldo automático a `krfb-virtualmonitor` si el portal no está disponible. Elimina también la exposición RFB/argv de `krfb-virtualmonitor` (SEC-02).
- [x] **Perfiles de configuración persistentes por dispositivo (`profiles.json`):** el panel Slint recuerda automáticamente modo, orientación, entrada, codificador y bitrate por serial de dispositivo (`%APPDATA%\jmultidisplay\profiles.json` en Windows, `~/.config/jmultidisplay/profiles.json` en Linux), auto-selecciona el dispositivo conectado y permite cambiar entre perfiles guardados.
- [x] **Rediseño visual avanzado (post-F3):** onboarding guiado y vista previa/selector interactivo de posición de pantallas (4 lados) + selector de códec en Slint ([gui.rs](host/app/src/gui.rs)), más pantalla de configuración con Jetpack Compose / Material 3 (`SettingsActivity`, `AppPrefs`) en Android.
- [x] **Rotación en caliente sin recrear monitor y soporte multi-dispositivo:** `VirtualDisplay::reconfigure` reconfigura resolución y posición (Derecha/Izquierda/Arriba/Abajo) sin recrear el monitor virtual (Windows `ChangeDisplaySettingsExW` y Linux `platform_linux.rs` compilando con 0 warnings y 15/15 tests unitarios), y `ServerPool` + `acquire_virtual_display` soportan múltiples clientes concurrentes.
- [x] **Soporte HEVC (H.265) y selección automática de códec:** protocolo v2 retrocompatible (`HELLO` 28 bytes con `codec_flags`, `CONFIG` 16 bytes con `codec`), negociación automática en host (`nvh265enc`/`qsvh265enc`/`mfh265enc`/`vah265enc`/`amfh265enc`) y cliente Android (`video/hevc` / `video/avc`); verificado en vivo (`nvh265enc` -> `OMX.MTK.VIDEO.DECODER.HEVC` a ~60 fps en Fire HD 10 con `--source test` y en escritorio KDE Wayland con `--source native`).
- [x] **Soporte multi-compositor Linux (X11 `evdi`/`xrandr`, GNOME Wayland y wlroots/Sway/Hyprland):** implementado en `host/app/src/platform_linux.rs` (`detect_session_from_env`, backend `X11` con `xrandr`/`cvt`/`ximagesrc`/`xinput`, metadatos de `Start` en GNOME Wayland, y fallback headless `hyprctl`/`swaymsg` + `wlr-randr`) cubierto por tests unitarios; verificado en vivo en KDE Wayland (pendiente prueba en vivo bajo sesiones X11, GNOME, Sway y Hyprland).
- [x] **Evaluar transporte USB sin depuración (AOA — Android Open Accessory):** análisis documentado en `docs/aoa-evaluation.md`; recomendación de descartar/diferir AOA por fricción de drivers WinUSB/Zadig y quirks OEM, priorizando F6 (WiFi local) para uso sin depuración USB.
- [x] **Guía interactiva para activar Depuración USB (Host Slint y app Android):** tarjeta desplegable bilingüe en el panel USB de Slint (`gui.rs`) y tarjeta paso a paso en `SettingsActivity` con acceso directo a Opciones de desarrollador / Acerca del dispositivo (el modo sin depuración queda cubierto por F6 WiFi).

## Pruebas pendientes en otras GPUs y codificadores

- [ ] Intel / AMD en Linux con VA-API (`vah264enc` / `vaapih264enc`, verificar parámetros de baja latencia y `glcolorconvert ! gldownload ! NV12`). *(En Fedora 44 base, `vainfo` y `libgstva.so` solo incluyen VP8/VP9/MPEG2/JPEG; requiere paquetes RPM Fusion para H.264/HEVC.)*
- [ ] Intel QuickSync en Linux y Windows (`qsvh264enc` — verificado en Windows 11 con `--source test` a `58.5–60.4 fps` en `docs/es/benchmarks/windows-encoders.md`; falta Linux —no incluido en `gstreamer1-plugins-bad-free` de Fedora— y captura real de escritorio).
- [ ] AMD AMF en Windows (`amfh264enc`).
- [x] Windows Media Foundation (`mfh264enc`): verificado en Windows 11 con Fire HD 10 (`56.0–60.3 fps`, `PING RTT 4.12–9.16 ms` vía Intel QSV MFT; detalles en `docs/es/benchmarks/windows-encoders.md`).
- [ ] Ajuste de rendimiento y consumo de CPU del respaldo por software (`openh264enc`) con captura real de escritorio *(ajuste `multi-thread` + `slice-mode=auto` aplicado en `main.rs`; en Fedora 44 con `--source test` subió a `59.5–60.1 fps` en `quality` `1736x1088` con `5.9%` de CPU total y `60.0 fps` en `performance` con `2.7%` total — ver `docs/es/benchmarks/linux-encoders.md`; falta medir con captura real de escritorio).*

## F6. Red local (WiFi)

- [x] Descubrimiento por mDNS (`mdns-sd` en `host/app/src/wifi.rs` / `NsdManager` en `WifiDiscovery.kt`; verificado en LAN con `avahi-browse -rt _jmultidisplay._tcp`).
- [x] Emparejamiento con PIN/QR y cifrado TLS (`rustls` con ECDSA P-256 `0o600`, pinning SHA-256 en Android, URI `jmd://` + QR ASCII, verificación de PIN en tiempo constante y rate limiting; pruebas en `docs/es/benchmarks/wifi-vs-usb.md`).
- [x] Bitrate adaptativo y recuperación de pérdidas (`AdaptiveBitrateController` AIMD activo en vivo sobre `FrameType::Feedback` y módulo XOR-FEC en `host/protocol/src/fec.rs` + `android/.../Fec.kt` con tests unitarios compartidos; detalles en `docs/es/benchmarks/wifi-vs-usb.md`).
- [x] **Mejorar UI de Android para conexión dual (USB + inalámbrica):** texto de espera neutro en `MainActivity`, botón y pantalla dedicada de **Conexión USB** (guía paso a paso de Depuración USB y modo `127.0.0.1`), botón y pantalla dedicada de **Conexión inalámbrica** (descubrimiento mDNS, host/puerto, TLS, PIN y URI `jmd://`) junto a **Configuración**.
- [x] **Mejorar UI de escritorio (Slint) con sección WiFi dedicada:** sección independiente **Conexión WiFi (LAN)** debajo de USB en `gui.rs`, con tarjeta destacada que muestra el PIN de emparejamiento en fuente grande (`24px`) al iniciar servidor WiFi.
- [x] **Mitigar tirones residuales en WiFi:**
  - **Fase 1 (pipeline y presentación):** lectura de red desacoplada de `MediaCodec` (`decodeThread` + `ArrayBlockingQueue(8)`), Frame Pacing respecto a `refreshMhz` en `drainThread` (`MainActivity.kt`) y pacing de ráfagas en host.
  - **Fase 2 (transporte UDP cifrado + FEC):** TCP+TLS dedicado a control (`HELLO`, `CONFIG`, `INPUT`, `Feedback`, `UdpSetup`, `RequestIdr`) y `VIDEO` por UDP cifrado (`AES-128-GCM` con `ring` / `Cipher`) fragmentado por MTU con `XOR-FEC`, recuperación ante pérdida y `RequestIdr` automático (verificado en vivo con `--source test` a `60.0 fps` y `PING RTT` `5.21–7.62 ms` en `docs/es/benchmarks/wifi-vs-usb.md`; falta validación visual con `--source native` y pantalla desbloqueada).
- [ ] *(Opcional)* Revisar micro-tirones residuales en WiFi si persisten tras pasar NVENC a IDR bajo demanda (`gop-size=-1`).

## F7. Empaquetado y distribución

- [x] **Mejorar layout de la GUI de escritorio (Slint) y cliente Android (`JMultiDisplay`):** ventana Slint compactada a 2 columnas (`780x480` dentro de `ScrollView`), tarjeta de espera redondeada en `MainActivity`, `SettingsActivity` responsiva (2 columnas en tablet horizontal) y marca actualizada a `JMultiDisplay`.
- [x] Linux: paquete RPM + regla `udev` (`99-jmultidisplay-uinput.rules` con `TAG+="uaccess"`) en `packaging/linux/` (`jmultidisplay.spec`, `build-rpm.sh` → `dist/linux/*.rpm`, verificado con `rpm -qlp`; pendiente Flatpak opcional y prueba de instalación real en otro equipo).
- [x] Windows: instalador MSI único sin pasos manuales para el usuario final (`packaging/windows/jmultidisplay.wxs` + `build-msi.ps1` + `vdd_settings.default.xml` con WiX 7.0.1, MttVDD + `pnputil`, desinstalador `UninstallMttVddDriver`, claves `HKLM\SOFTWARE\MikeTheTech\VirtualDisplayDriver`, runtime mínimo GStreamer MSVC, `adb.exe` y soporte `--gui` en `main.rs`; generado y validado `dist/windows/JMultiDisplay-0.1.0-x64.msi` en Windows 11).
- [x] Android: APK firmado para distribución (`signingConfigs.release` en `android/app/build.gradle.kts`, `packaging/android/build-release.sh` → `dist/android/app-release.apk` verificado con `apksigner`).
- [x] **Versiones portables de escritorio:** empaquetado portable sin instalador para Windows (`packaging/windows/build-portable.ps1` → `dist/windows/JMultiDisplay-0.1.0-win-x64-portable.zip` verificado con `JMultiDisplay.cmd`, `adb.exe`, GStreamer mínimo, `mttvdd` opcional y licencias) y Linux (`packaging/linux/build-portable.sh` → `.tar.gz` con `jmultidisplay.sh`, `.desktop`, regla `udev`, iconos y licencias; pendiente ejecución en Linux/CI).
- [x] **CI/CD (GitHub Actions):** automatizar builds y releases multiplataforma (`.github/workflows/ci.yml` en `push` a `main`/`develop` para host Linux/Windows + Android, y `.github/workflows/release.yml` en tags `v*` para Linux `.rpm`/`.tar.gz`, Windows `.msi`/`.zip`, Android `.apk` y `SHA256SUMS.txt`).
- [x] **Logos, créditos y metadatos de las aplicaciones:** logo fuente en `assets/logo-source.png`, iconos adaptativos con fondo blanco (`#FFFFFF`) y tarjeta Acerca de/créditos en Android (`MainActivity`, `SettingsActivity`), iconos `.ico`/bandeja/Slint + sección Acerca de en host (`host/app/assets/`, `build.rs`, `gui.rs`), e iconos `hicolor` + `.desktop` en `packaging/linux/`.

## F8. Cierre de producto y lanzamiento 1.0.0

Orden sugerido (la versión, el changelog y la web van al final).

- [x] **Logo adaptativo en escritorio** *(vectorizado a SVG escalable `assets/logo-adaptive.svg` → `hicolor/scalable`, con contorno claro fino; PNG/ICO/bandeja renderizados desde el SVG, sin fondo)*: que el icono se integre con el tema del sistema (p. ej. KDE usa iconos circulares). Entregar variante adaptativa si es posible (SVG/forma neutra que el sistema recorte, o iconos hicolor redondos/cuadrados); si no es viable, dejar la versión de escritorio **sin fondo** (transparente). Aplica a `.desktop`/hicolor, bandeja (`ksni`/`tray-icon`) y ventana Slint.
- [x] **Licencia y archivo `LICENSE`:** elegida **GPL-3.0-or-later** (Slint por su opción GPL-3.0; GStreamer LGPL). Añadidos `LICENSE` y `THIRD_PARTY_LICENSES.md` (crates de `Cargo.lock`, textos deduplicados + componentes no-Cargo). *Pendiente al empaquetar (F7):* incluir textos/oferta de código fuente de GStreamer, licencia de MttVDD y de `adb` en los instaladores; mencionar la licencia en README y About; añadir licencias de AndroidX/Compose al APK si se desea (Apache-2.0).
- [x] **Rebranding:** eliminado el énfasis en «baja latencia» de textos, subtítulos y descripciones en host Slint (`gui.rs`) y Android (`strings.xml` / `values-es`).
- [x] **Corregir labels que mencionan solo USB:** actualizados `window_title`, `subtitle` y `onboarding_steps` en `gui.rs` (ES/EN) para reflejar «Pantalla secundaria» y uso tanto por USB como por WiFi.
- [x] **README y documentación bilingüe:** descripción, capturas limpias del host y Android (`assets/screenshot-host.png`, `assets/screenshot-android.png`), características, requisitos, instalación (Linux/Windows/Android), uso USB y WiFi, compatibilidad, compilación, **sección de licencia (GPL-3.0-or-later, enlace a `LICENSE` y `THIRD_PARTY_LICENSES.md`)** y créditos en `README.md` (inglés) y `README.es.md` (español), más documentación separada en `docs/en/` y `docs/es/` (`setup.md`, `protocol.md`, `benchmarks/*`) sin residuos de fases.
- [x] **Licencia en las pantallas Acerca de:** añadido «GPL-3.0-or-later (LICENSE · THIRD_PARTY_LICENSES.md)» en el panel Acerca de del host Slint (`gui.rs`, ES/EN) y en `SettingsActivity` (`strings.xml`, ES/EN) de Android. *(Pendiente opcional: incluir textos Apache-2.0 de AndroidX/Compose dentro del APK si se distribuye por separado).*
- [x] **Al final de todo:** bump de versión a `1.0.0` (`host/app/Cargo.toml`, `host/protocol/Cargo.toml`, `host/Cargo.lock`, `android/app/build.gradle.kts` con `versionCode = 2`, `packaging/linux/jmultidisplay.spec`).
- [x] **Al final de todo:** actualizar `CHANGELOG.md` con la versión `1.0.0` (entrada única `Initial release`).
- [x] **Al final de todo:** crear la web del proyecto (`site/index.html`, `site/styles.css` + `.github/workflows/pages.yml` para GitHub Pages, bilingüe `EN`/`ES` y accesible).

## Estado actual tras validación en Linux y Windows (`develop`)

- **Compilación, lint y auditoría (Linux):**
  - `cargo test --manifest-path host/Cargo.toml`: `24/24` (`13` en `jmultidisplay-host` + `11` en `protocol`) en verde.
  - `cargo clippy --manifest-path host/Cargo.toml --all-targets -- -D warnings`: `0` warnings.
  - `cargo audit --file host/Cargo.lock`: `0` CVEs (10 avisos transitivos `unmaintained`).
  - `cargo build --release --manifest-path host/Cargo.toml`: verde (`host/target/release/jmultidisplay-host`).
  - `./gradlew test assembleDebug` y `./packaging/android/build-release.sh`: verdes; APK firmado generado en `dist/android/app-release.apk` (`CN=JMultiDisplay, O=Jaludex`, SHA-256 `cf5698ed20e8dcbb3bcc2276b9f428b3ba09656297c8da9acc0bd79ea6360e89`). Keystore local (`android/release.jks`, `android/keystore.properties`) excluido en `.gitignore`.
  - `./packaging/linux/build-rpm.sh`: verde (`dist/linux/jmultidisplay-0.1.0-1.fc44.x86_64.rpm`, con `.desktop`, regla `udev`, iconos `hicolor` PNG+SVG y licencias).
- **Compilación y empaquetado (Windows 11, `x86_64-pc-windows-msvc`):**
  - `cargo clippy --manifest-path host/Cargo.toml --all-targets -- -D warnings`: `0` warnings (corregidos 5 `clippy::collapsible-if` en `platform_windows.rs`).
  - `cargo test --manifest-path host/Cargo.toml`: `25/25` (`14` en `jmultidisplay-host` + `11` en `protocol`) en verde.
  - `cargo build --release --manifest-path host/Cargo.toml`: verde (`host/target/release/jmultidisplay-host.exe` con `winresource` + `jmultidisplay.ico` y soporte `--gui` en `main.rs`).
  - `.\packaging\windows\build-msi.ps1`: verde (`dist/windows/JMultiDisplay-0.1.0-x64.msi` con WiX 7.0.1, validada instalación y apertura desde Menú Inicio).
  - `.\packaging\windows\build-portable.ps1`: verde (`dist/windows/JMultiDisplay-0.1.0-win-x64-portable.zip`, `70.19 MB` verificado).
- **Fixes clave recientes:**
  - **Táctil KDE Plasma 6:** `platform_linux.rs` detecta salidas virtuales del portal aunque omitan `"enabled"` en `kscreen-doctor -j`, enlazando `/dev/uinput` al `outputName` real (`Virtual-virtual-xdp-kde-...`) verificado en vivo con Fire HD 10.
  - **Seguridad y robustez:** PIN WiFi con `SystemRandom` multiplataforma, límite `MAX_CONCURRENT_CLIENTS = 8`, poda en `PinRateLimiter`, cifrado UDP in-place (`seal_in_place_separate_tag`), recuperación de `Mutex` envenenados, escritura atómica en `profiles.rs`; en Android: filtro de IP origen UDP, `offer` con timeout en TCP `VIDEO`, cota de shards en `Fec.kt`, dispatch al hilo principal en `WifiDiscovery` y prefijo `fp:` al seleccionar host mDNS.
  - **Windows MSI / lanzador:** añadido `--gui` en `main.rs`, `UninstallMttVddDriver` (`pnputil /delete-driver`) y `SetDirectory` para `[WindowsVolume]VirtualDisplayDriver` en `jmultidisplay.wxs`, y `${PluginSrc}:` en `build-msi.ps1`.

### Siguientes pasos

1. **F8 (cierre 1.0.0):** merge a `main`, activar GitHub Pages (Source: GitHub Actions) y publicar el tag `v1.0.0`.
2. **Pruebas opcionales pendientes en vivo:** X11 (`xrandr`/`evdi`), GNOME Wayland, Hyprland/Sway, VA-API/QuickSync Linux y AMD AMF / QuickSync Windows con captura real.
