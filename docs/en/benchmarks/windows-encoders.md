**English** | [Español](../../es/benchmarks/windows-encoders.md)

# Windows 11 H.264 Encoder Benchmark

Performance log of encoders available on Windows 11 streaming live over USB to the Android client tablet.

## Test Environment

- **Date:** 2026-11-30
- **Host OS:** Windows 11 (`x86_64-pc-windows-msvc`)
- **CPU:** 13th Gen Intel Core i5-13420H (12 logical threads)
- **GPUs:** Intel UHD Graphics + NVIDIA GeForce RTX 4050 Laptop GPU
- **GStreamer:** 1.28.9 MSVC (`x86_64`)
- **Binary tested:** `host/target/debug/jmultidisplay-host.exe`
- **Arguments:** `--cli --source test --mode quality --encoder <enc>` (`1736x1088 @ 60 fps`, target bitrate `20000 kbps`)
- **Android client:** Amazon Fire HD 10 (`OMX.MTK.VIDEO.DECODER.AVC`, `HELLO 1920x1200 @ 59.80 Hz`, `dec_max=1920x1088`)
- **Sampling window:** ~10.0 s active streaming per encoder (`videotestsrc pattern=ball`).

> **Methodology note:** Host CPU measurement includes synthetic `videotestsrc` generation (`NV12` for HW encoders and `I420` for `openh264enc`) in addition to encoding.

## Summary Comparison

| `--encoder` | GStreamer Element | Backend / GPU | FPS (`TX`) | Bitrate (`TX`) | Host CPU (1 core / 12 threads) | RAM (Working Set) | `PING RTT` Android | Status |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| `nvenc` | `nvh264enc` | NVIDIA RTX 4050 | `58.1–60.5` (`59.7–60.5` steady) | `241–324 kbps` | `39.9%` / `3.3%` | `177.1 MB` | `2.86–43.52 ms` (initial spike `196.77 ms`) | Steady 60 fps |
| `qsv` | `qsvh264enc` | Intel UHD (QuickSync) | `58.5–60.4` (`59.7–60.4` steady) | `9505–20124 kbps` | `49.9%` / `4.2%` | `113.1 MB` | `1.91–38.12 ms` | Steady 60 fps (CBR padding ~20 Mbps) |
| `mf` | `mfh264enc` | Media Foundation (`Intel Quick Sync Video H.264 Encoder MFT`) | `56.0–60.3` (`59.8–60.3` steady) | `220–296 kbps` | `40.0%` / `3.3%` | `154.3 MB` | `4.12–9.16 ms` | Steady 60 fps and very consistent RTT |
| `openh264` | `openh264enc` | CPU (software, `complexity=low`) | `38.7–60.2` (drops to `38.7–52.0`) | `114–135 kbps` | `89.9%` / `7.5%` | `73.9 MB` | `2.27–41.12 ms` | Saturates 1 core at `1736x1088`; fallback only |
| `amf` | `amfh264enc` | AMD AMF | — | — | — | — | — | Not present (no AMD GPU) |

## Per-Encoder Notes

1. **`nvh264enc` (`nvenc`):**
   - Pipeline: `tune=ultra-low-latency preset=p1 zerolatency=true rc-mode=cbr bitrate=20000 gop-size=-1 bframes=0 repeat-sequence-header=true`
   - Holds ~60 fps without unnecessary CBR padding on static/simple scenes and zero `stderr` errors.
2. **`qsvh264enc` (`qsv`):**
   - Pipeline: `rate-control=cbr bitrate=20000 gop-size=60 b-frames=0 low-latency=true`
   - Sustains ~60 fps, though `rate-control=cbr` pads the stream up to `~20 Mbps` even on low-entropy frames, slightly increasing `PING RTT` jitter (`23.58–38.12 ms` in several intervals). `vbr` with `max-bitrate` is worth evaluating for QSV over WiFi.
3. **`mfh264enc` (`mf`):**
   - Pipeline: `bitrate=20000 low-latency=true gop-size=60 bframes=0`
   - On this Windows host it resolved to `Media Foundation Intel® Quick Sync Video H.264 Encoder MFT`, achieving the most uniform `PING RTT` of the four (`4.12–9.16 ms`), low CPU (`3.3%` total), and steady ~60 fps without excessive bitrate padding.
4. **`openh264enc` (`openh264`):**
   - Pipeline: `usage-type=screen complexity=low rate-control=bitrate bitrate=20000000 gop-size=60 enable-frame-skip=false ! video/x-h264,profile=constrained-baseline`
   - At `1736x1088` (`quality`) it reached ~90% of one logical thread (measured before multithreaded tuning was added to `main.rs`) and dropped to `38.7–52.0 fps`. Suitable as a fallback or in `balanced` (`900p`) / `performance` (`720p`) modes.
