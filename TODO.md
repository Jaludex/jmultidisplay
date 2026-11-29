# TODO — jmultidisplay

Lista viva de tareas agrupadas por fase. Si una tarea queda a medias, registrar aquí el progreso, qué se probó, qué sirvió, qué no y por qué.

## F0. Spike sin código de producción (USB + Linux Wayland KDE)

- [ ] Documentar instalación de dependencias (`docs/setup.md`) y protocolo v0 (`docs/protocol.md`).
- [ ] Crear spike host en Python (`tools/spike/virtual_screen.py`): portal ScreenCast `VIRTUAL`, PipeWire + GStreamer (`nvh264enc`, respaldo `openh264enc`), servidor TCP puerto 27183 y auto-prueba de tramas.
- [ ] Crear app Android mínima (`android/`) con Gradle 9, `SurfaceView` + `MediaCodec` baja latencia y tests de protocolo.
- [ ] Crear esqueleto del workspace Rust (`host/`) con el crate `protocol` y tests con el mismo vector de bytes.
- [ ] Autorizar depuración USB en Fire HD 10 y registrar modelo, API SDK y resolución real.
- [ ] Probar flujo completo en la Fire HD 10 (`adb reverse` + portal VIRTUAL + decodificación H.264), verificar resolución del portal y medir latencia visual.

## F1. MVP Linux Wayland (Host en Rust)

- [ ] Instalar paquetes de desarrollo en Fedora (requiere `sudo`):
  `sudo dnf install gstreamer1-devel gstreamer1-plugins-base-devel pipewire-devel clang-devel dbus-devel`
- [ ] Añadir crate host (`core` + módulo Linux) con `ashpd` (portal ScreenCast VIRTUAL) y `gstreamer-rs`.
- [ ] Gestionar resolución del monitor virtual (evaluar `zkde_screencast_unstable_v1` si el portal VIRTUAL no permite fijar resolución exacta).
- [ ] Negociar resolución y refresco a partir del mensaje `HELLO` de Android.
- [ ] Objetivo: escritorio extendido funcional con < 60 ms de latencia.

## F2. Input táctil y stylus

- [ ] Enviar eventos táctiles/gestos/stylus desde Android mediante tramas `INPUT` normalizadas.
- [ ] Inyectar eventos en Linux Wayland usando portal `RemoteDesktop` / `libei` (respaldo `uinput`) mapeados al monitor virtual.

## F3. Host Windows 10/11

- [ ] Evaluar e integrar `Virtual-Display-Driver` (VDD) o `SudoVDA` (Apollo) para crear/destruir monitores virtuales por sesión.
- [ ] Captura DXGI vía GStreamer (`d3d11screencapturesrc`) + codificación HW (NVENC / QSV / Media Foundation).
- [ ] Inyección de input con `InjectSyntheticPointerInput` (táctil/lápiz) o `SendInput`.
- [ ] Probar en Windows 11 (dual boot) con Fire HD 10 y POCO F4 GT.

## F4. Interfaz gráfica del host (Slint)

- [ ] Diseñar interfaz Slint: lista de dispositivos `adb`, selección de resolución/escala/orientación, bitrate, iniciar/detener.
- [ ] Añadir icono en la bandeja del sistema (`tray-icon`).

## F5. Pulido y compatibilidad

- [ ] Rotación en caliente, reconexión automática, soporte multi-dispositivo.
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
