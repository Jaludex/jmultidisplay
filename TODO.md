# TODO — jmultidisplay

Lista viva de tareas agrupadas por fase. Si una tarea queda a medias, registrar aquí el progreso, qué se probó, qué sirvió, qué no y por qué.

## F0. Spike sin código de producción (USB + Linux Wayland KDE)

- [x] Documentar instalación de dependencias (`docs/setup.md`) y protocolo v0 (`docs/protocol.md`).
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
- [x] **Rotación en caliente sin recrear monitor y soporte multi-dispositivo:** `VirtualDisplay::reconfigure` reconfigura resolución y posición (Derecha/Izquierda/Arriba/Abajo) sin recrear el monitor virtual (Windows `ChangeDisplaySettingsExW` probado vía unit tests; Linux `reconfigure` en `platform_linux.rs` pendiente de compilar/probar en Linux), y `ServerPool` + `acquire_virtual_display` soportan múltiples clientes concurrentes.
- [x] **Soporte HEVC (H.265) y selección automática de códec:** protocolo v2 retrocompatible (`HELLO` 28 bytes con `codec_flags`, `CONFIG` 16 bytes con `codec`), negociación automática en host (`nvh265enc`/`qsvh265enc`/`mfh265enc`/`vah265enc`/`amfh265enc`) y cliente Android (`video/hevc` / `video/avc`); verificado en vivo (`nvh265enc` -> `OMX.MTK.VIDEO.DECODER.HEVC` a ~60 fps en Fire HD 10 con `--source test`).
- [ ] Soporte Linux X11 (`evdi` / `xrandr`), portal `xdg-desktop-portal` para GNOME Wayland y otros compositores Wayland (wlroots / Sway / Hyprland).
- [ ] Evaluar transporte USB sin depuración (AOA — Android Open Accessory).

## Pruebas pendientes en otras GPUs y codificadores

- [ ] Intel / AMD en Linux con VA-API (`vah264enc` / `vaapih264enc`, verificar parámetros de baja latencia y `glcolorconvert ! gldownload ! NV12`).
- [ ] Intel QuickSync en Linux y Windows (`qsvh264enc` — verificado en Windows 11 con `--source test` a `58.5–60.4 fps` en `docs/benchmarks/windows-encoders.md`; falta Linux y captura real de escritorio).
- [ ] AMD AMF en Windows (`amfh264enc`).
- [x] Windows Media Foundation (`mfh264enc`): verificado en Windows 11 con Fire HD 10 (`56.0–60.3 fps`, `PING RTT 4.12–9.16 ms` vía Intel QSV MFT; detalles en `docs/benchmarks/windows-encoders.md`).
- [ ] Ajuste de rendimiento y consumo de CPU del respaldo por software (`openh264enc`) con captura real de escritorio (en `1736x1088` con `videotestsrc` en Windows cayó a `38.7–52.0 fps` saturando ~90% de 1 núcleo; ver `docs/benchmarks/windows-encoders.md`).

## F6. Red local (WiFi)

- [ ] Descubrimiento por mDNS (`mdns-sd` / `NsdManager`).
- [ ] Emparejamiento con PIN/QR y cifrado TLS (`rustls`).
- [ ] Bitrate adaptativo y recuperación de pérdidas (FEC/RTP, inspirado en técnicas de Sunshine sin copiar código GPL).

## F7. Empaquetado y distribución

- [ ] Linux: paquete RPM / Flatpak + incluir regla `udev` (`99-jmultidisplay-uinput.rules` con `TAG+="uaccess"`) para garantizar acceso a `/dev/uinput` sin `sudo` en cualquier distribución.
- [ ] Windows: instalador MSI único sin pasos manuales para el usuario final, empaquetando el driver virtual MttVDD firmado (`devcon`/`pnputil`), las claves de registro (`HKLM\SOFTWARE\MikeTheTech\VirtualDisplayDriver` → `VDDPATH` / `SettingsPath`), el runtime mínimo de GStreamer MSVC y `adb.exe` (Android Platform Tools).
- [ ] Android: APK firmado para distribución.

## Handoff para sesión en Linux

- **Estado inicial en `develop` (post-`bc0dd94`):** incluye perfiles por dispositivo (`profiles.json`), protocolo v2 HEVC (`HELLO` 28 bytes / `CONFIG` 16 bytes), rotación en caliente + posición en 4 lados + `ServerPool` multi-dispositivo, banner de onboarding + selector visual de posición/códec en Slint y `SettingsActivity` Jetpack Compose en Android.
- **Dispositivo de prueba listo:** Fire HD 10 (`G0011J061032072C`) ya tiene instalado el último `app-debug.apk` (con soporte `video/hevc` y `SettingsActivity`), verificado en Windows con `--cli --source test --codec auto` (`nvh265enc` -> `OMX.MTK.VIDEO.DECODER.HEVC` a ~60 fps).
- **Código modificado desde Windows SIN compilar ni probar aún en Linux:**
  - `host/app/src/platform_linux.rs`: `VirtualDisplay::spawn(w, h, pos, exclude_devices)`, `reconfigure` (realineado in-place en Portal / fallback `Err` para Krfb), `position()` y `compute_target_layout` en 4 lados (`Right`/`Left`/`Top`/`Bottom`).
  - `host/app/src/main.rs`: encoders HEVC Linux (`nvh265enc`, `vah265enc`, `vaapih265enc`, `qsvh265enc`), `ServerPool` multi-dispositivo y flujo de rotación en caliente.
  - `host/app/src/gui.rs`: backend `slint` Qt en Linux, onboarding guiado, vista previa de 4 posiciones, selector de códec y perfiles en `~/.config/jmultidisplay/profiles.json`.
- **Primeros pasos al abrir en Linux:**
  1. `git checkout develop && git pull`
  2. `cd host && cargo test && cargo build --release` (verificar que `platform_linux.rs` compila y pasa tests sin errores ni warnings).
  3. Probar flujo real en escritorio Linux (Portal ScreenCast / PipeWire, `/dev/uinput`, `--position`, rotación en caliente, `--codec auto` HEVC/H.264, `profiles.json` y ventana Slint + `SettingsActivity` en Android).
  4. Continuar con el punto pendiente de F5 (**Linux X11 `evdi`/`xrandr`, GNOME Wayland y wlroots/Sway/Hyprland**) y las pruebas de codificadores **VA-API / QuickSync en Linux**.
