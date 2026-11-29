# TODO — jmultidisplay

Lista viva de tareas agrupadas por fase. Si una tarea queda a medias, registrar aquí el progreso, qué se probó, qué sirvió, qué no y por qué.

## F0. Spike sin código de producción (USB + Linux Wayland KDE)

- [x] Documentar instalación de dependencias (`docs/setup.md`) y protocolo v0 (`docs/protocol.md`).
- [x] Crear spike host en Python (`tools/spike/virtual_screen.py`): portal ScreenCast `VIRTUAL`, PipeWire + GStreamer (`nvh264enc`, respaldo `openh264enc`), servidor TCP puerto 27183, modo `--source test` y auto-prueba de tramas (`--selftest` en verde).
- [x] Crear app Android mínima (`android/`) con Gradle 9.9.3 / AGP 9.5.3, `SurfaceView` + `MediaCodec` y tests de protocolo (`./gradlew test assembleDebug` en verde).
- [x] Crear esqueleto del workspace Rust (`host/`) con el crate `protocol` y tests con el mismo vector de bytes (`cargo test` en verde).
- [x] Autorizar depuración USB en Fire HD 10 y registrar datos del dispositivo:
  - Modelo: `KFMAWI` (Amazon Fire HD 10, SoC MediaTek `mt8183`), Android 9 / API 28, `1200x1920` (físico) @ `59.80 Hz`, `240 dpi`.
- [ ] **En progreso — Prueba de extremo a extremo (escritorio virtual KDE → Fire HD 10):**
  - **Qué funcionó:**
    - Transporte USB con `adb reverse tcp:27183 tcp:27183`, handshake `HELLO` y codificación NVENC (`nvh264enc`, ~20 Mbps CBR).
    - Con `--source test` (`videotestsrc` 1920x1080 @ 60 fps) la tablet decodifica y renderiza la pelota blanca animada a 60.0 fps (verificado por el usuario y con `adb exec-out screencap`).
    - Comparativa con `krfb-virtualmonitor --resolution 1920x1080`: crea `Virtual-jmdtest` en `1920x1080` y mantiene vivo el nodo `kwin_wayland Stream/Output/Video` en PipeWire sin activar la webcam.
  - **Bugs encontrados y resueltos durante F0:**
    1. `pipewiresrc path=...` está obsoleto en GStreamer 1.28 y se ignora → se conectaba a la webcam. Cambiado a `target-object=<pipewire-serial>`.
    2. Cuando el nodo del portal desaparece, WirePlumber hacía *fallback* automático a la webcam (`v4l2_input`). Bloqueado con `stream-properties="props,node.dont-fallback=(boolean)true,node.dont-reconnect=(boolean)true"` + comprobación previa del nodo en `pw-dump` (verificado sin enlaces a `v4l2_input`).
    3. `releaseOutputBuffer(outIdx, true)` usaba el PTS del host contra el reloj de SurfaceFlinger, descartando frames. Cambiado a `releaseOutputBuffer(outIdx, System.nanoTime())`.
    4. `SurfaceView.setBackgroundColor(Color.BLACK)` pintaba encima de la superficie del video. Eliminado.
  - **Qué no funcionó y por qué (bloqueos pendientes para F1):**
    1. **Portal `xdg-desktop-portal` ScreenCast `VIRTUAL` en KDE:** crea tamaño fijo (`1920x1080` reportado, `Virtual-1` `1024x768` en `kscreen-doctor`), no permite elegir resolución ni orientación vertical, y el nodo PipeWire de KWin desaparece tras `Start` (en journal aparece `kwin_wayland: Invalid framebuffer status: GL_FRAMEBUFFER_INCOMPLETE_ATTACHMENT`).
    2. **Decodificador HW MediaTek (`OMX.MTK.VIDEO.DECODER.AVC`):** en arranque limpio falla `configure()` con `err -22` (`Unsupported Video Resolution (1920, 1200), MAX(2048, 1088)`) porque Android configura el `MediaFormat` con la resolución de pantalla (`1920x1200`) en lugar de la resolución real del stream (`1920x1080`) o el límite de `VideoCapabilities`. Esto provocó 14 reconexiones en 8 s hasta agotar instancias OMX (`err -12`) y caer al decodificador por software `OMX.google.h264.decoder`.

## F1. MVP Linux Wayland (Host en Rust)

- [ ] Instalar paquetes de desarrollo en Fedora (requiere `sudo`):
  `sudo dnf install gstreamer1-devel gstreamer1-plugins-base-devel pipewire-devel clang-devel dbus-devel wayland-devel`
- [ ] Añadir crate host (`core` + módulo Linux) con `gstreamer-rs` y `wayland-client`.
- [ ] **Monitor virtual en KDE con `zkde_screencast_unstable_v1.stream_virtual_output`** (requiere `.desktop` con `X-KDE-Wayland-Interfaces=zkde_screencast_unstable_v1`, como `krfb-virtualmonitor`), para controlar resolución exacta y **orientación vertical** (requisito explícito del usuario). Mantener el portal `xdg-desktop-portal` como alternativa para GNOME.
- [ ] **Protección anti-fallback de cámara obligatoria** en el host Rust: `node.dont-fallback=true`, `node.dont-reconnect=true` y verificar que el nodo existe antes de iniciar el pipeline.
- [ ] Negociar resolución, orientación y refresco a partir de `HELLO` y enviar trama `CONFIG` antes de `VIDEO`.
- [ ] **Corregir decodificación HW en MediaTek (`OMX.MTK.VIDEO.DECODER.AVC`):** configurar `MediaCodec` con la resolución del stream (`CONFIG`) respetando `VideoCapabilities` (p. ej. `<= 2048x1088` en `mt8183`; para vertical evaluar rotación en cliente o límites del códec) y evitar fugas de instancias OMX al fallar `configure()`.
- [ ] Objetivo: escritorio extendido funcional en horizontal y vertical con < 60 ms de latencia.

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
- [ ] Soporte Linux X11 (`evdi` / `xrandr`).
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
