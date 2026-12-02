**English** | [Español](../../es/benchmarks/linux-encoders.md)

# Linux Encoder Benchmark (Fedora 44 KDE Wayland)

Performance log of encoders available on Fedora 44 Linux streaming live over USB to the Android client tablet, including multithreaded tuning for `openh264enc`.

## Test Environment

- **Date:** 2026-11-30
- **Host OS:** Fedora Linux 44 (`KDE Plasma Desktop Edition`, `SESSION=wayland`, `DESKTOP=KDE`)
- **CPU:** 13th Gen Intel Core i5-13420H (12 logical threads)
- **GPUs:** Intel Raptor Lake-P UHD Graphics + NVIDIA GeForce RTX 4050 Laptop GPU
- **GStreamer:** 1.28.9
- **Binary tested:** `host/target/release/jmultidisplay-host`
- **Arguments:** `--cli --source test --mode <quality|performance> --encoder <enc> --codec <h264|hevc>` (`bitrate=20000 kbps` in `quality` `1736x1088`; `8000 kbps` in `performance` `1152x720`)
- **Android client:** Amazon Fire HD 10 (`OMX.MTK.VIDEO.DECODER.HEVC` / `OMX.MTK.VIDEO.DECODER.AVC`, `HELLO 1200x1920 @ 59.80 Hz`, `dec_max=1920x1088`)
- **Sampling window:** ~10.0 s per encoder (`videotestsrc is-live=true pattern=ball`). Live desktop capture (`--source native --codec auto`) was also verified with `nvh265enc` via `xdg-desktop-portal` (~`8.0 fps` on a static desktop, `1905–3142 kbps`, `/dev/uinput`).

> **Methodology note:** `ps` `%cpu` is relative to 1 core (100% = 1 full thread; out of 12 logical threads total usage is `%cpu / 12`), and includes `videotestsrc` generation.

## Summary Comparison (`--source test`)

| `--encoder` / `--codec` | GStreamer Element | Mode (`resolution`) | FPS (`TX` / Android) | Bitrate (`TX`) | Host CPU (1 core / 12 threads) | RAM (RSS) | `PING RTT` Android | Status |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| `nvenc` / `hevc` | `nvh265enc` | `quality` (`1736x1088`) | `57.7–60.0` (`60.000`) | `259–270 kbps` | `34.5%` / `2.9%` | `277.3 MB` | `4.09–44.12 ms` (`4.09–4.54 ms` steady) | Steady 60 fps (HW HEVC) |
| `nvenc` / `h264` | `nvh264enc` | `quality` (`1736x1088`) | `57.2–60.0` (`60.004`) | `237–320 kbps` | `34.4%` / `2.9%` | `256.4 MB` | `3.16–4.13 ms` | Steady 60 fps (HW AVC) |
| `openh264` / `h264` | `openh264enc` (`multi-thread=4 slice-mode=auto`) | `quality` (`1736x1088`) | `59.5–60.1` (`60.002`) | `247–266 kbps` | `71.1%` / `5.9%` | `97.3 MB` | `3.55–42.87 ms` | Steady 60 fps after multithread tuning |
| `openh264` / `h264` | `openh264enc` (`multi-thread=4 slice-mode=auto`) | `performance` (`1152x720`) | `59.9–60.0` (`60.000`) | `153–171 kbps` | `32.6%` / `2.7%` | `65.2 MB` | `3.18–41.40 ms` | Smooth and low CPU usage |
| `vaapi` (`vah264enc` / `vaapih264enc`) | Not installed | — | — | — | — | — | — | Not in Fedora base repos (see note below) |
| `qsv` (`qsvh264enc` / `qsvh265enc`) | Not installed | — | — | — | — | — | — | Not in Fedora `gstreamer1-plugins-bad-free` |

## Per-Encoder Notes

1. **`nvh265enc` and `nvh264enc` (`nvenc`):**
   - Both hold a steady **60.0 fps** in `quality` (`1736x1088`) at `~2.9%` total CPU and steady `~3.2–4.5 ms` RTT.
   - In `MediaCodecLogger` on the Fire HD 10, both report `StreamAvgFramerate = 60.000/60.004` and `FirstFrameReadyMs = 40–77 ms`.
2. **`openh264enc` improvement with `multi-thread` + `slice-mode=auto`:**
   - Single-threaded (measured earlier on Windows at `1736x1088`), `openh264enc` saturated ~90% of one thread and dropped to `38.7–52.0 fps`.
   - With `multi-thread=<cores.clamp(1, 4)> slice-mode=auto` in `host/app/src/main.rs`, `quality` (`1736x1088`) holds **`59.5–60.1 fps`** (`60.002` on Android) across 4 threads (`71.1%` of 1 core = `5.9%` of 12 threads), and `performance` (`1152x720`) drops to `32.6%` (`2.7%` total) at `60.0 fps`.
3. **VA-API (`vah264enc` / `vaapih265enc`) and QuickSync (`qsvh264enc`) status on Fedora 44:**
   - `vainfo` detects `Intel iHD driver for Intel(R) Gen Graphics - 26.3.5` (`/usr/lib64/dri/iHD_drv_video.so`), but stock Fedora builds only expose patent-free profiles (`VP8`, `VP9`, `MPEG2`, `JPEG`) without `H.264` or `HEVC`.
   - Likewise, `gst-inspect-1.0 va` (`libgstva.so` in `gstreamer1-plugins-bad-free` 1.28.8) only lists `vajpegenc` and `vavp9lpenc`. Testing them on Fedora requires `intel-media-driver` / `gstreamer1-plugins-bad-freeworld` from RPM Fusion (or AMD GPU with `mesa-va-drivers-freeworld`).
