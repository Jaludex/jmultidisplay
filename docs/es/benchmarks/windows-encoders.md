[English](../../en/benchmarks/windows-encoders.md) | **Español**

# Benchmark de codificadores H.264 en Windows 11

Registro de rendimiento de los codificadores disponibles en el entorno Windows 11 con transmisión USB en vivo hacia la tablet cliente.

## Entorno de prueba

- **Fecha:** 2026-11-30
- **SO Host:** Windows 11 (`x86_64-pc-windows-msvc`)
- **CPU:** 13th Gen Intel Core i5-13420H (12 hilos lógicos)
- **GPUs:** Intel UHD Graphics + NVIDIA GeForce RTX 4050 Laptop GPU
- **GStreamer:** 1.28.9 MSVC (`x86_64`)
- **Binario probado:** `host/target/debug/jmultidisplay-host.exe`
- **Parámetros:** `--cli --source test --mode quality --encoder <enc>` (`1736x1088 @ 60 fps`, bitrate objetivo `20000 kbps`)
- **Cliente Android:** Amazon Fire HD 10 (`OMX.MTK.VIDEO.DECODER.AVC`, `HELLO 1920x1200 @ 59.80 Hz`, `dec_max=1920x1088`)
- **Ventana de muestreo:** ~10.0 s de transmisión activa por codificador (`videotestsrc pattern=ball`).

> **Nota metodológica:** La medición de CPU incluye la generación sintética de `videotestsrc` (en formato `NV12` para HW y `I420` para `openh264enc`) además de la codificación.

## Resumen comparativo

| `--encoder` | Elemento GStreamer | Backend / GPU | FPS (`TX`) | Bitrate (`TX`) | CPU Host (1 núcleo / 12 hilos) | RAM (Working Set) | `PING RTT` Android | Estado |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| `nvenc` | `nvh264enc` | NVIDIA RTX 4050 | `58.1–60.5` (`59.7–60.5` estable) | `241–324 kbps` | `39.9%` / `3.3%` | `177.1 MB` | `2.86–43.52 ms` (pico inicial `196.77 ms`) | Estable a 60 fps |
| `qsv` | `qsvh264enc` | Intel UHD (QuickSync) | `58.5–60.4` (`59.7–60.4` estable) | `9505–20124 kbps` | `49.9%` / `4.2%` | `113.1 MB` | `1.91–38.12 ms` | Estable a 60 fps (CBR con relleno ~20 Mbps) |
| `mf` | `mfh264enc` | Media Foundation (`Intel Quick Sync Video H.264 Encoder MFT`) | `56.0–60.3` (`59.8–60.3` estable) | `220–296 kbps` | `40.0%` / `3.3%` | `154.3 MB` | `4.12–9.16 ms` | Estable a 60 fps y RTT muy constante |
| `openh264` | `openh264enc` | CPU (software, `complexity=low`) | `38.7–60.2` (cae a `38.7–52.0`) | `114–135 kbps` | `89.9%` / `7.5%` | `73.9 MB` | `2.27–41.12 ms` | Satura 1 núcleo en `1736x1088`; solo respaldo |
| `amf` | `amfh264enc` | AMD AMF | — | — | — | — | — | No presente (sin GPU AMD) |

## Observaciones por codificador

1. **`nvh264enc` (`nvenc`):**
   - Pipeline: `tune=ultra-low-latency preset=p1 zerolatency=true rc-mode=cbr bitrate=20000 gop-size=-1 bframes=0 repeat-sequence-header=true`
   - Mantiene ~60 fps sin relleno innecesario en escenas estáticas/simples y sin errores en `stderr`.
2. **`qsvh264enc` (`qsv`):**
   - Pipeline: `rate-control=cbr bitrate=20000 gop-size=60 b-frames=0 low-latency=true`
   - Sostiene ~60 fps reales, pero `rate-control=cbr` rellena el flujo hasta `~20 Mbps` efectivos incluso con poca entropía, elevando ligeramente el jitter de `PING RTT` (`23.58–38.12 ms` en varios intervalos). A futuro conviene evaluar `vbr` con `max-bitrate` si se usa QSV sobre WiFi.
3. **`mfh264enc` (`mf`):**
   - Pipeline: `bitrate=20000 low-latency=true gop-size=60 bframes=0`
   - En este equipo Windows se resolvió como `Media Foundation Intel® Quick Sync Video H.264 Encoder MFT`. Obtuvo el `PING RTT` más uniforme de los cuatro (`4.12–9.16 ms`), bajo uso de CPU (`3.3%` total) y ~60 fps constantes sin padding excesivo de bitrate.
4. **`openh264enc` (`openh264`):**
   - Pipeline: `usage-type=screen complexity=low rate-control=bitrate bitrate=20000000 gop-size=60 enable-frame-skip=false ! video/x-h264,profile=constrained-baseline`
   - En `1736x1088` (`quality`) alcanza ~90% de un hilo lógico (antes del ajuste multihilo aplicado posteriormente en `main.rs`) y los FPS caen a `38.7–52.0 fps` hacia el final de la ventana. Adecuado como respaldo o en modos `balanced` (`900p`) / `performance` (`720p`).
