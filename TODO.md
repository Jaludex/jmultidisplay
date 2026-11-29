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
- [x] Implementar host binario en Rust (`host/app` → `jmultidisplay-host`) con `gstreamer 0.25` / `gstreamer-app 0.25`.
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
- [x] Captura táctil no bloqueante en Android (`SurfaceView.setOnTouchListener` + cola `ArrayBlockingQueue` + hilo escritor `jmd-tx`).
- [x] Inyección de eventos en Linux vía `/dev/uinput` (`UinputPointer` con `EV_ABS` + `BTN_LEFT`, sin `sudo` ni diálogos del portal) mapeada al rectángulo del monitor virtual. Verificado en vivo en la Fire HD 10 (`adb shell input tap` movió `org.kde.KWin.activeOutputName` de `eDP-1` a `Virtual-jmultidisplay`).
- [ ] *(Mejora opcional F2.5)* Gestos multitáctiles (scroll con dos dedos, clic derecho con pulsación larga) y presión de stylus (`ABS_PRESSURE`).

## F3. Host Windows 10/11

- [ ] Evaluar e integrar `Virtual-Display-Driver` (VDD) o `SudoVDA` (Apollo) para crear/destruir monitores virtuales por sesión.
- [ ] Captura DXGI vía GStreamer (`d3d11screencapturesrc`) + codificación HW (NVENC / QSV / Media Foundation).
- [ ] Inyección de input con `InjectSyntheticPointerInput` (táctil/lápiz) o `SendInput`.
- [ ] Probar en Windows 11 (dual boot) con Fire HD 10 y POCO F4 GT.

## F4. Interfaz gráfica del host (Slint)

- [ ] Diseñar interfaz Slint: lista de dispositivos `adb`, selector de modo (`quality`/`balanced`/`performance`), resolución/escala/orientación (horizontal y vertical), bitrate, iniciar/detener.
- [ ] Añadir icono en la bandeja del sistema (`tray-icon`).

## F5. Pulido y compatibilidad

- [ ] Rotación en caliente (horizontal ↔ vertical), reconexión automática, soporte multi-dispositivo.
- [ ] Soporte HEVC (H.265) y selección automática de códec.
- [ ] Soporte Linux X11 (`evdi` / `xrandr`) y portal `xdg-desktop-portal` para GNOME Wayland.
- [ ] Pantallas de configuración y conexión con Jetpack Compose en Android.
- [ ] Evaluar transporte USB sin depuración (AOA — Android Open Accessory).

## F6. Red local (WiFi)

- [ ] Descubrimiento por mDNS (`mdns-sd` / `NsdManager`).
- [ ] Emparejamiento con PIN/QR y cifrado TLS (`rustls`).
- [ ] Bitrate adaptativo y recuperación de pérdidas (FEC/RTP, inspirado en técnicas de Sunshine sin copiar código GPL).

## F7. Empaquetado y distribución

- [ ] Linux: paquete RPM / Flatpak.
- [ ] Windows: instalador MSI incluyendo el driver virtual firmado.
- [ ] Android: APK firmado para distribución.
