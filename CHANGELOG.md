# Changelog

Todos los cambios notables en este proyecto se documentarán en este archivo.

El formato está basado en [Keep a Changelog](https://keepachangelog.com/es-ES/1.1.0/),
y este proyecto adhiere a [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added
- Documentación inicial del entorno de desarrollo (`docs/setup.md`) y especificación del protocolo v0 (`docs/protocol.md`).
- Spike F0 en Python (`tools/spike/virtual_screen.py`) para validar captura Wayland/PipeWire, codificación H.264 por NVENC/OpenH264 y transporte TCP sobre `adb reverse`, con protección anti-fallback de cámara y modo `--source test`.
- Workspace Rust (`host/`) con crate `protocol` sin dependencias: serialización/deserialización big-endian de tramas `HELLO`, `CONFIG`, `VIDEO`, `INPUT`, `PING`/`PONG` y negociación automática de resolución/orientación (`plan_display`) con tests de vectores compartidos.
- Host nativo en Rust (`host/app`, binario `jmultidisplay-host`) modularizado por plataforma (`platform_linux`, stub `platform_windows`):
  - Interfaz gráfica en **Slint** (`host/app/src/gui.rs`) con cabecera e insignia de estado, selector de idioma dinámico (`ES`/`EN` con detección automática de locale), detección y preparación automática de dispositivos `adb` (`reverse` + arranque de app), selectores de modo, orientación (`auto`/`horizontal`/`vertical`), entrada táctil/puntero, codificador (incluyendo AMD AMF y Media Foundation para F3), bitrate, telemetría en vivo e icono en la bandeja del sistema (`ksni` en Linux; `tray-icon` para Windows). Modo consola preservado con `--cli`.
  - Extensión retrocompatible de `HELLO` (24 bytes) para negociar límites reales del decodificador HW (`max_codec_w`, `max_codec_h`), permitiendo >1080p en dispositivos compatibles (hasta `2560x1440` en modo calidad) sin romper chips con tope `2048x1088`.
  - Persistencia del monitor virtual durante desconexiones breves (periodo de gracia de 5 s) para conservar las ventanas abiertas al reconectar.
  - Creación y limpieza automática de monitores virtuales en Linux Wayland vía `xdg-desktop-portal` ScreenCast (`zbus`, `types=4` VIRTUAL, `cursor_mode=2` Embedded para cursor visible y fluido sin buffers vacíos de cursor, `persist_mode=2` con `restore_token` en `~/.config/jmultidisplay/portal_token`, y escalado GPU `glcolorscale`), con respaldo automático a `krfb-virtualmonitor` (`LIBGL_ALWAYS_SOFTWARE=1`) si el portal no está disponible.
  - Auto-detección de codificadores H.264 por hardware y software (`--encoder auto`: NVENC, VA-API, QSV, AMF, Media Foundation, OpenH264).
  - Protección anti-fallback de cámara (`node.dont-fallback=true`, `node.dont-reconnect=true` y verificación previa del nodo PipeWire).
  - Posicionamiento automático del monitor virtual pegado al borde derecho de las salidas activas no espejadas (`kscreen-doctor -j`), eliminando huecos en la organización de pantallas.
  - Perfiles de resolución y rendimiento (`--mode quality|balanced|performance`) y sobreescritura opcional de bitrate (`--bitrate`).
  - Pantalla táctil nativa multitáctil (hasta 10 dedos) vía `/dev/uinput` (`EV_ABS` Tipo B + `INPUT_PROP_DIRECT`), vinculada automáticamente a `Virtual-jmultidisplay` en KWin por D-Bus para habilitar gestos nativos de Wayland (con `--input pointer` opcional).
- Cliente Android (`android/`, Gradle 9.9.3 / AGP 9.5.3, Kotlin):
  - Decodificación H.264 por hardware con `MediaCodec` + `SurfaceView`, baja latencia (`KEY_LOW_LATENCY`, claves de fabricante Qualcomm y MediaTek `vdec-lowlatency`), soporte de orientación horizontal y vertical (`MediaFormat.KEY_ROTATION`), reconexión automática al rotar y medición de RTT vía `PING`/`PONG`.
  - Captura y envío no bloqueante de eventos multitáctiles (hasta 10 dedos, `DOWN`/`POINTER_DOWN`/`MOVE`/`POINTER_UP`/`UP`) normalizados al host mediante tramas `INPUT`.

### Security
- Límite estricto de tamaño de payload (`64 KiB`) en `read_frame()` del host para prevenir DoS por agotamiento de memoria (OOM).
- Generación de contraseña efímera de `krfb-virtualmonitor` desde `/dev/urandom` (128 bits) en lugar de timestamp.
- Eliminación de `static mut` en el manejador de señales Linux (`platform_linux.rs`) usando `AtomicPtr`.
- Validación de seriales ADB antes de invocar `adb -s`, validación de rangos de `CONFIG` en Android (`64..=4096`, rotación `0|90`) y `--bitrate` (`500..=100000` kbps), `android:allowBackup="false"` y advertencia al enlazar en interfaces no-loopback sin TLS.

### Fixed
- Deadlock en la interfaz Slint al pulsar **Detener transmisión** o **Salir** (el hilo UI mantenía el `Mutex` bloqueado mientras esperaba `join()` del hilo del servidor).
- Desbloqueo inmediato del socket TCP (`shutdown`) antes de detener el pipeline GStreamer al cerrar una sesión.

[Unreleased]: https://github.com/Jaludex/jmultidisplay/compare/main...HEAD
