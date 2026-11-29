# Changelog

Todos los cambios notables en este proyecto se documentarán en este archivo.

El formato está basado en [Keep a Changelog](https://keepachangelog.com/es-ES/1.1.0/),
y este proyecto adhiere a [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added
- Documentación inicial del entorno de desarrollo (`docs/setup.md`) y especificación del protocolo v0 (`docs/protocol.md`).
- Spike F0 en Python (`tools/spike/virtual_screen.py`) para validar captura Wayland/PipeWire, codificación H.264 por NVENC/OpenH264 y transporte TCP sobre `adb reverse`, con protección anti-fallback de cámara y modo `--source test`.
- Workspace Rust (`host/`) con crate `protocol` sin dependencias: serialización/deserialización big-endian de tramas `HELLO`, `CONFIG`, `VIDEO`, `INPUT`, `PING`/`PONG` y negociación automática de resolución/orientación (`plan_display`) con tests de vectores compartidos.
- Host nativo en Rust (`host/app`, binario `jmultidisplay-host`) para Linux Wayland KDE usando `gstreamer 0.25` / `gstreamer-app 0.25`:
  - Creación y limpieza automática de monitores virtuales (`Virtual-jmultidisplay`) vía `krfb-virtualmonitor` con DMABuf lineal (`modifier=0`) y pipeline GPU zero-copy (`glupload ! [glvideoflip] ! queue ! nvh264enc`) hasta ~60 fps.
  - Protección anti-fallback de cámara (`node.dont-fallback=true`, `node.dont-reconnect=true` y verificación previa del nodo PipeWire).
  - Posicionamiento automático del monitor virtual pegado al borde derecho de las salidas activas no espejadas (`kscreen-doctor -j`), eliminando huecos en la organización de pantallas.
  - Perfiles de resolución y rendimiento (`--mode quality|balanced|performance`) y sobreescritura opcional de bitrate (`--bitrate`).
  - Inyección de input táctil y clic/arrastre en Linux vía `/dev/uinput` (`EV_ABS` + `BTN_LEFT`) mapeada al rectángulo del monitor virtual.
- Cliente Android (`android/`, Gradle 9.9.3 / AGP 9.5.3, Kotlin):
  - Decodificación H.264 por hardware con `MediaCodec` + `SurfaceView`, baja latencia (`KEY_LOW_LATENCY`, claves de fabricante Qualcomm y MediaTek `vdec-lowlatency`), soporte de orientación horizontal y vertical (`MediaFormat.KEY_ROTATION`), reconexión automática al rotar y medición de RTT vía `PING`/`PONG`.
  - Captura y envío no bloqueante de eventos táctiles (`DOWN`/`MOVE`/`UP`) normalizados al host mediante tramas `INPUT`.

[Unreleased]: https://github.com/Jaludex/jmultidisplay/compare/main...HEAD
