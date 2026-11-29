# TODO — jmultidisplay

Lista viva de tareas agrupadas por fase. Si una tarea queda a medias, registrar aquí el progreso, qué se probó, qué sirvió, qué no y por qué.

## F0. Spike sin código de producción (USB + Linux Wayland KDE)

- [x] Documentar instalación de dependencias (`docs/setup.md`) y protocolo v0 (`docs/protocol.md`).
- [x] Crear spike host en Python (`tools/spike/virtual_screen.py`): portal ScreenCast `VIRTUAL`, PipeWire + GStreamer (`nvh264enc`, respaldo `openh264enc`), servidor TCP puerto 27183, modo `--source test` y auto-prueba de tramas (`--selftest` en verde).
- [x] Crear app Android mínima (`android/`) con Gradle 9.9.3 / AGP 9.5.3, `SurfaceView` + `MediaCodec` y tests de protocolo (`./gradlew test assembleDebug` en verde).
- [x] Crear esqueleto del workspace Rust (`host/`) con el crate `protocol` y tests con el mismo vector de bytes (`cargo test` en verde).
- [x] Autorizar depuración USB en Fire HD 10 y registrar datos del dispositivo:
  - Modelo: `KFMAWI` (Amazon Fire HD 10, SoC MediaTek `mt8183`), Android 9 / API 28, `1200x1920` (físico) @ `59.80 Hz`, `240 dpi`, límite HW AVC `MAX(2048, 1088)`.
- [x] Prueba de extremo a extremo y diagnóstico completo de plataforma (hallazgos resueltos en F1: liberación prematura del bus D-Bus del portal, DMABuf Intel 4-tiled → `modifier=0` lineal, fondo de `SurfaceView`, PTS del host y límite `MAX(2048, 1088)` de `OMX.MTK.VIDEO.DECODER.AVC`).

## F1. MVP Linux Wayland (Host en Rust)

- [x] Instalar paquetes de desarrollo en Fedora (`gstreamer1-devel`, `gstreamer1-plugins-base-devel`, `pipewire-devel`, `clang-devel`, `dbus-devel`, `wayland-devel`).
- [x] Añadir crate host binario (`host/app` → `jmultidisplay-host`) con `gstreamer 0.25` / `gstreamer-app 0.25` y `protocol`.
- [x] Monitor virtual en KDE Wayland gestionado vía `krfb-virtualmonitor` (interfaz autorizada `zkde_screencast_unstable_v1`) con `LIBGL_ALWAYS_SOFTWARE=1` para negociar DMABuf lineal (`modifier=0`) + `glupload ! [glvideoflip method=counterclockwise] ! glcolorconvert ! gldownload ! video/x-raw,format=NV12` y destrucción automática al desconectar o recibir `SIGINT`/`SIGTERM`. *(Portal `xdg-desktop-portal` queda como alternativa futura para GNOME).*
- [x] Protección anti-fallback de cámara obligatoria en el host Rust (`node.dont-fallback=true`, `node.dont-reconnect=true` + verificación previa del `object.serial` en `pw-dump`; verificado con `webcam_links: 0`).
- [x] Negociación `HELLO` → `CONFIG` (`width`, `height`, `rotation_deg`) y soporte de orientación **horizontal y vertical** con tests compartidos en Rust y Kotlin.
- [x] Decodificación HW en MediaTek (`OMX.MTK.VIDEO.DECODER.AVC`, `vdec-lowlatency` activo `ret:0`, sin fugas de instancias OMX):
  - Horizontal (`1920x1200`): monitor virtual KDE `1728x1080`, stream `1728x1080 (rot=0°)`, verificado visualmente con `adb exec-out screencap`.
  - Vertical (`1200x1920`): monitor virtual KDE `1080x1728`, stream rotado en GPU `1728x1080 (rot=90°)` + Android `MediaFormat.KEY_ROTATION=90`, verificado visualmente con `adb exec-out screencap`.
- [x] Latencia medida (`PING/PONG` RTT sobre USB): **1.46–2.59 ms** (objetivo `< 60 ms`).

## F2. Input táctil y stylus

- [ ] Enviar eventos táctiles/gestos/stylus desde Android mediante tramas `INPUT` normalizadas.
- [ ] Inyectar eventos en Linux Wayland usando portal `RemoteDesktop` / `libei` (respaldo `uinput`) mapeados al monitor virtual.

## F3. Host Windows 10/11

- [ ] Evaluar e integrar `Virtual-Display-Driver` (VDD) o `SudoVDA` (Apollo) para crear/destruir monitores virtuales por sesión.
- [ ] Captura DXGI vía GStreamer (`d3d11screencapturesrc`) + codificación HW (NVENC / QSV / Media Foundation).
- [ ] Inyección de input con `InjectSyntheticPointerInput` (táctil/lápiz) o `SendInput`.
- [ ] Probar en Windows 11 (dual boot) con Fire HD 10 y POCO F4 GT.

## F4. Interfaz gráfica del host (Slint)

- [ ] Diseñar interfaz Slint: lista de dispositivos `adb`, selección de resolución/escala/orientación (horizontal y vertical), bitrate, iniciar/detener.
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
