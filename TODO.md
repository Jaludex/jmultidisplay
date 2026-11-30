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

## F3. Host Windows 10/11

- [ ] Evaluar e integrar `Virtual-Display-Driver` (VDD) o `SudoVDA` (Apollo) para crear/destruir monitores virtuales por sesión.
- [ ] Captura DXGI vía GStreamer (`d3d11screencapturesrc`) + codificación HW (NVENC / QSV / Media Foundation).
- [ ] Inyección de input con `InjectSyntheticPointerInput` (táctil/lápiz) o `SendInput`.
- [ ] Probar en Windows 11 (dual boot) con Fire HD 10 y POCO F4 GT.

## F4. Interfaz gráfica del host (Slint)

- [x] Diseñar interfaz Slint (`host/app/src/gui.rs`): lista y preparación automática de dispositivos `adb`, selector de modo (`quality`/`balanced`/`performance`), orientación (`auto`/`horizontal`/`vertical`), tipo de entrada (`táctil`/`puntero`), codificador, bitrate opcional, estado y telemetría (`fps | kbps`), iniciar/detener y ocultar en bandeja.
- [x] Añadir icono en la bandeja del sistema (`ksni` StatusNotifierItem en Linux; `tray-icon` preparado para Windows) con mostrar/ocultar, iniciar/detener y salir.

## F5. Pulido y compatibilidad

- [ ] **Cursor visible y fluido en la pantalla virtual (Linux KDE):** `krfb-virtualmonitor` solicita `Screencasting::CursorMode::Metadata` (no dibuja el cursor en los frames y envía buffers vacíos solo de cursor). Soluciones a elegir: usar `xdg-desktop-portal` ScreenCast (`cursor_mode=2` Embedded + `persist_mode=2` con `restore_token`) o implementar `zkde_screencast_unstable_v1` directo con `CursorMode::Embedded` (requiere `.desktop` en `/usr/share/applications/`).
- [ ] **Rediseño visual de interfaz para usuario final:** pulir el diseño y UX tanto del host (Slint: onboarding guiado, vista previa/organización de pantallas, tema moderno) como de la app Android (Jetpack Compose).
- [ ] **Soporte multilenguaje (i18n):** internacionalizar textos del host (Slint / gettext o diccionarios) y de Android (`strings.xml`, Español / Inglés y más idiomas).
- [ ] Negociar límites reales del decodificador HW en `HELLO` (`max_codec_w`, `max_codec_h` vía `MediaCodecInfo.VideoCapabilities`) para aprovechar pantallas >1080p como el **POCO F4 GT** (`2400x1080` @ 120 Hz) sin afectar chips con tope `2048x1088` como la Fire HD 10 (`mt8183`).
- [ ] Mantener vivo el monitor virtual durante desconexiones breves o rotaciones en caliente para que las ventanas abiertas en él no regresen al monitor principal al girar la tablet.
- [ ] Rotación en caliente (horizontal ↔ vertical), reconexión automática, soporte multi-dispositivo.
- [ ] Soporte HEVC (H.265) y selección automática de códec.
- [ ] Soporte Linux X11 (`evdi` / `xrandr`), portal `xdg-desktop-portal` para GNOME Wayland y otros compositores Wayland (wlroots / Sway / Hyprland).
- [ ] Pantallas de configuración y conexión con Jetpack Compose en Android.
- [ ] Evaluar transporte USB sin depuración (AOA — Android Open Accessory).

## Pruebas pendientes en otras GPUs y codificadores

- [ ] Intel / AMD en Linux con VA-API (`vah264enc` / `vaapih264enc`, verificar parámetros de baja latencia y `glcolorconvert ! gldownload ! NV12`).
- [ ] Intel QuickSync en Linux y Windows (`qsvh264enc`).
- [ ] AMD AMF en Windows (`amfh264enc`).
- [ ] Windows Media Foundation genérico (`mfh264enc`).
- [ ] Ajuste de rendimiento y consumo de CPU del respaldo por software (`openh264enc`) con captura real de escritorio (actualmente verificado solo con `videotestsrc`).

## F6. Red local (WiFi)

- [ ] Descubrimiento por mDNS (`mdns-sd` / `NsdManager`).
- [ ] Emparejamiento con PIN/QR y cifrado TLS (`rustls`).
- [ ] Bitrate adaptativo y recuperación de pérdidas (FEC/RTP, inspirado en técnicas de Sunshine sin copiar código GPL).

## F7. Empaquetado y distribución

- [ ] Linux: paquete RPM / Flatpak + incluir regla `udev` (`99-jmultidisplay-uinput.rules` con `TAG+="uaccess"`) para garantizar acceso a `/dev/uinput` sin `sudo` en cualquier distribución.
- [ ] Windows: instalador MSI incluyendo el driver virtual firmado.
- [ ] Android: APK firmado para distribución.
