[English](../../en/benchmarks/linux-encoders.md) | **Español**

# Benchmark de codificadores en Linux (Fedora 44 KDE Wayland)

Registro de rendimiento de los codificadores disponibles en Fedora 44 Linux con transmisión USB en vivo hacia la tablet cliente y ajuste multihilo de `openh264enc`.

## Entorno de prueba

- **Fecha:** 2026-11-30
- **SO Host:** Fedora Linux 44 (`KDE Plasma Desktop Edition`, `SESSION=wayland`, `DESKTOP=KDE`)
- **CPU:** 13th Gen Intel Core i5-13420H (12 hilos lógicos)
- **GPUs:** Intel Raptor Lake-P UHD Graphics + NVIDIA GeForce RTX 4050 Laptop GPU
- **GStreamer:** 1.28.9
- **Binario probado:** `host/target/release/jmultidisplay-host`
- **Parámetros:** `--cli --source test --mode <quality|performance> --encoder <enc> --codec <h264|hevc>` (`bitrate=20000 kbps` en `quality` `1736x1088`; `8000 kbps` en `performance` `1152x720`)
- **Cliente Android:** Amazon Fire HD 10 (`OMX.MTK.VIDEO.DECODER.HEVC` / `OMX.MTK.VIDEO.DECODER.AVC`, `HELLO 1200x1920 @ 59.80 Hz`, `dec_max=1920x1088`)
- **Ventana de muestreo:** ~10.0 s por codificador (`videotestsrc is-live=true pattern=ball`). Además se validó flujo real de escritorio (`--source native --codec auto`) con `nvh265enc` vía `xdg-desktop-portal` (~`8.0 fps` en escritorio estático sin movimiento, `1905–3142 kbps`, `/dev/uinput`).

> **Nota metodológica:** El valor `%cpu` de `ps` corresponde a uso relativo a 1 núcleo (100% = 1 hilo completo; sobre 12 hilos lógicos equivale a `%cpu / 12`), e incluye la generación de `videotestsrc`.

## Resumen comparativo (`--source test`)

| `--encoder` / `--codec` | Elemento GStreamer | Modo (`resolución`) | FPS (`TX` / Android) | Bitrate (`TX`) | CPU Host (1 núcleo / 12 hilos) | RAM (RSS) | `PING RTT` Android | Estado |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| `nvenc` / `hevc` | `nvh265enc` | `quality` (`1736x1088`) | `57.7–60.0` (`60.000`) | `259–270 kbps` | `34.5%` / `2.9%` | `277.3 MB` | `4.09–44.12 ms` (`4.09–4.54 ms` estable) | Estable a 60 fps (HW HEVC) |
| `nvenc` / `h264` | `nvh264enc` | `quality` (`1736x1088`) | `57.2–60.0` (`60.004`) | `237–320 kbps` | `34.4%` / `2.9%` | `256.4 MB` | `3.16–4.13 ms` | Estable a 60 fps (HW AVC) |
| `openh264` / `h264` | `openh264enc` (`multi-thread=4 slice-mode=auto`) | `quality` (`1736x1088`) | `59.5–60.1` (`60.002`) | `247–266 kbps` | `71.1%` / `5.9%` | `97.3 MB` | `3.55–42.87 ms` | Estable a 60 fps tras ajuste multihilo |
| `openh264` / `h264` | `openh264enc` (`multi-thread=4 slice-mode=auto`) | `performance` (`1152x720`) | `59.9–60.0` (`60.000`) | `153–171 kbps` | `32.6%` / `2.7%` | `65.2 MB` | `3.18–41.40 ms` | Muy fluido y bajo consumo CPU |
| `vaapi` (`vah264enc` / `vaapih264enc`) | No instalado | — | — | — | — | — | — | No disponible en repositorios base de Fedora (ver nota abajo) |
| `qsv` (`qsvh264enc` / `qsvh265enc`) | No instalado | — | — | — | — | — | — | No disponible en `gstreamer1-plugins-bad-free` de Fedora |

## Observaciones por codificador

1. **`nvh265enc` y `nvh264enc` (`nvenc`):**
   - Ambos sostienen **60.0 fps** constantes en `quality` (`1736x1088`) con `~2.9%` de CPU total y RTT estable de `~3.2–4.5 ms`.
   - En `MediaCodecLogger` de la Fire HD 10, ambos muestran `StreamAvgFramerate = 60.000/60.004` y `FirstFrameReadyMs = 40–77 ms`.
2. **Mejora de `openh264enc` con `multi-thread` + `slice-mode=auto`:**
   - Sin `multi-thread` (medido previamente en Windows en `1736x1088`), `openh264enc` saturaba ~90% de un único hilo y caía a `38.7–52.0 fps`.
   - Al configurar `multi-thread=<nucleos.clamp(1, 4)> slice-mode=auto` en `host/app/src/main.rs`, en `quality` (`1736x1088`) pasa a sostener **`59.5–60.1 fps`** (`60.002` en Android) repartido en 4 hilos (`71.1%` sobre 1 hilo = `5.9%` de 12 hilos), y en `performance` (`1152x720`) baja a `32.6%` (`2.7%` total) manteniendo `60.0 fps`.
3. **Estado de VA-API (`vah264enc` / `vaapih265enc`) y QuickSync (`qsvh264enc`) en Fedora 44:**
   - `vainfo` detecta el driver `Intel iHD driver for Intel(R) Gen Graphics - 26.3.5` (`/usr/lib64/dri/iHD_drv_video.so`), pero la compilación estándar de Fedora solo expone perfiles libres (`VP8`, `VP9`, `MPEG2`, `JPEG`), sin perfiles de codificación/decodificación `H.264` ni `HEVC`.
   - Igualmente, `gst-inspect-1.0 va` (`libgstva.so` de `gstreamer1-plugins-bad-free` 1.28.8) solo lista `vajpegenc` y `vavp9lpenc`, y no están presentes `vah264enc`, `vaapih264enc` ni `qsvh264enc`. Para probarlos en Fedora se requiere `intel-media-driver` / `gstreamer1-plugins-bad-freeworld` desde RPM Fusion (o GPU AMD con `mesa-va-drivers-freeworld`).
