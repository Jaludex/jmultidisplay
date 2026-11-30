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
  - Interfaz gráfica en **Slint** (`host/app/src/gui.rs`) con detección y preparación automática de dispositivos `adb` (`reverse` + arranque de app), selectores de modo, orientación (`auto`/`horizontal`/`vertical`), entrada táctil/puntero, codificador, bitrate, telemetría en vivo e icono en la bandeja del sistema (`ksni` en Linux; `tray-icon` para Windows). Modo consola preservado con `--cli`.
  - Creación y limpieza automática de monitores virtuales (`Virtual-jmultidisplay`) vía `krfb-virtualmonitor` con DMABuf lineal (`modifier=0`) y pipeline GPU zero-copy (`glupload ! [glvideoflip] ! queue ! nvh264enc`) hasta ~60–70 fps.
  - Auto-detección de codificadores H.264 por hardware y software (`--encoder auto`: NVENC, VA-API, QSV, AMF, Media Foundation, OpenH264).
  - Protección anti-fallback de cámara (`node.dont-fallback=true`, `node.dont-reconnect=true` y verificación previa del nodo PipeWire).
  - Posicionamiento automático del monitor virtual pegado al borde derecho de las salidas activas no espejadas (`kscreen-doctor -j`), eliminando huecos en la organización de pantallas.
  - Perfiles de resolución y rendimiento (`--mode quality|balanced|performance`) y sobreescritura opcional de bitrate (`--bitrate`).
  - Pantalla táctil nativa multitáctil (hasta 10 dedos) vía `/dev/uinput` (`EV_ABS` Tipo B + `INPUT_PROP_DIRECT`), vinculada automáticamente a `Virtual-jmultidisplay` en KWin por D-Bus para habilitar gestos nativos de Wayland (con `--input pointer` opcional).
- Cliente Android (`android/`, Gradle 9.9.3 / AGP 9.5.3, Kotlin):
  - Decodificación H.264 por hardware con `MediaCodec` + `SurfaceView`, baja latencia (`KEY_LOW_LATENCY`, claves de fabricante Qualcomm y MediaTek `vdec-lowlatency`), soporte de orientación horizontal y vertical (`MediaFormat.KEY_ROTATION`), reconexión automática al rotar y medición de RTT vía `PING`/`PONG`.
  - Captura y envío no bloqueante de eventos multitáctiles (hasta 10 dedos, `DOWN`/`POINTER_DOWN`/`MOVE`/`POINTER_UP`/`UP`) normalizados al host mediante tramas `INPUT`.

### Fixed
- Deadlock en la interfaz Slint al pulsar **Detener transmisión** o **Salir** (el hilo UI mantenía el `Mutex` bloqueado mientras esperaba `join()` del hilo del servidor).
- Desbloqueo inmediato del socket TCP (`shutdown`) antes de detener el pipeline GStreamer al cerrar una sesión.

[Unreleased]: https://github.com/Jaludex/jmultidisplay/compare/main...HEAD
