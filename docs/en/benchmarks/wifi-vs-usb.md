**English** | [Español](../../es/benchmarks/wifi-vs-usb.md)

# Local WiFi (TLS + PIN + mDNS) vs USB Cable Comparison

Security, stability, and performance measurements for **JMultiDisplay** comparing **encrypted local WiFi (`--wifi`)** against the **USB (`adb reverse`)** tunnel.

## Test Environment

- **Date:** 2026-11-30
- **Host:** Fedora Linux 44 (Intel Core i5-13420H + NVIDIA RTX 4050, `nvh265enc` HEVC)
- **Android client:** Amazon Fire HD 10 (`OMX.MTK.VIDEO.DECODER.HEVC`)
- **Video source:** `--source test` (`videotestsrc pattern=ball`, `1736x1088` in `quality` and `1152x720` in `performance`, `rot=90°`)

## 1. Verified Security Checks

| Test | Observed Result |
| :--- | :--- |
| **Plaintext rejection on `--wifi`** | Plain TCP client received a fatal TLS alert (`\x15\x03\x03\x00\x02\x022`) and the host closed with `handshake TLS fallido: received corrupt message of type InvalidContentType`. |
| **SHA-256 pinning on Android (`X509TrustManager`)** | With an invalid fingerprint (`0000...`), the Fire HD 10 rejected the handshake immediately (`Stream session ended: TLS fingerprint mismatch`). |
| **Invalid PIN rejection + rate limiting** | Wrong PIN (`000000`) received `FrameType::AuthResult = 0` (`08000000010000000000000000`) and the host logged `PIN inválido (intento 1/5)`. Unit test `tls_rejects_plaintext_and_rate_limits_wrong_pin` verifies lockout after 5 failures. |
| **Constant-time check & key permissions** | `verify_pin_ct` performs no early return on content and `tls_key.pem` is persisted with `0o600` permissions (verified by `tls_identity_persists_with_0600_perms_and_pin_verifier_is_strict`). |

## 2. Stability and Adaptability Checks

- **Hot TLS WiFi reconnection (`performance`, 20 s):** after `am force-stop` and relaunching `MainActivity`, the client re-authenticated via TLS + PIN and resumed streaming (`TX: 57.8 -> 60.1 fps`) without restarting the server or leaking `OMX` instances.
- **Adaptive bitrate controller (AIMD):** during the `quality` WiFi run, it reacted live to initial RTT spikes (`20000 -> 15000 -> 11250 kbps`) and recovered (`+1000 -> 12250 kbps`) once RTT stabilized around `8.6 ms`.
- **Block XOR-FEC (`host/protocol/src/fec.rs` and `android/.../Fec.kt`):** covered by shared Rust and Kotlin unit tests (`recovers_any_single_lost_shard_and_handles_out_of_order` and `multi_loss_does_not_corrupt_or_panic`).
- **mDNS discovery (`_jmultidisplay._tcp.local.`):** `avahi-browse -rt _jmultidisplay._tcp` resolved `JMultiDisplay (<host>)` at `<host-lan-ip>:27183` with TXT `ver=2`, `tls=1`, and `fp=<sha256>`; Android `NsdManager` scanned `_jmultidisplay._tcp.`.

## 3. Performance Comparison: WiFi TLS vs USB Cable

| Mode / Transport | Host FPS (`TX`) | Android FPS (`StreamAvgFramerate`) | Steady `PING RTT` (startup spike) | Host CPU (1 core / 12 threads) | Host RAM (RSS) |
| :--- | :--- | :--- | :--- | :--- | :--- |
| **USB `quality` (`1736x1088` HEVC)** | `56.7–60.2` (`60.0` steady) | `60.004` (`60.000` instant) | `3.07–5.11 ms` (spike `43.13 ms`, startup `340.6 ms`) | `24.8%` / `2.1%` | `277.6 MB` |
| **WiFi TLS `quality` (`1736x1088` HEVC)** | `52.8–60.1` (`60.0` steady) | `60.000` (`60.000` instant) | `3.82–11.67 ms` (startup `2231.95 ms`) | `17.3%` / `1.4%` | `279.3 MB` |
| **USB `performance` (`1152x720` HEVC)** | `57.9–60.1` (`60.0` steady) | `60.000` (`60.000` instant) | `2.75–4.89 ms` (startup `216.83 ms`) | `16.6%` / `1.4%` | `243.7 MB` |
| **WiFi TLS `performance` (`1152x720` HEVC)** | `57.7–60.1` (`60.0` steady) | — *(reconnected mid-window)* | `3.03–14.33 ms` (startup `2006.93 ms` / `76.21 ms` reconn.) | `22.5%` / `1.9%` | `246.2 MB` |

## Conclusions

- **Identical smoothness on a clean network:** WiFi over TLS 1.3 (`rustls` + SHA-256 pinning) sustains an exact **60.0 fps** in both `quality` and `performance` with negligible RAM overhead (~`2 MB` vs USB) and comparable CPU.
- **Latency:** USB keeps RTT tighter (`~2.8–5.1 ms`), while WiFi adds `~1–9 ms` in steady state (`3.0–14.3 ms`) with a `~2.0–2.2 s` spike only during initial decoder/pipeline startup.

## 4. Anti-Artifact & Anti-Bufferbloat Tuning

After observing motion artifacts and startup/TCP-queue RTT spikes (`2.2–2.7 s` at startup and `~668 ms` on 2.4 GHz WiFi), five fixes were applied:
1. Disable P-frame dropping in `appsink` (`drop=false max-buffers=4`, `gop-size=120`, `preset=p3` on NVENC) and wait for a free `MediaCodec` input buffer in `MainActivity.kt` without dropping AUs.
2. Targeted non-blocking reads in `TransportReader::poll_once` (`wifi.rs`) so `write_frame` is not blocked behind a 4 ms TLS mutex hold.
3. Send `FrameType::Config` right before `pipeline.set_state(Playing)` in `main.rs` (avoids blocking the first `PING` behind KDE Portal monitor creation).
4. Cap `SO_SNDBUF` to `64 KiB` on WiFi, start WiFi bitrate at `8000`/`6000`/`4000` kbps, set `vbv-buffer-size = bitrate/4` on NVENC, and use a `32 KiB` `BufferedInputStream` on Android.

| WiFi TLS Scenario (host 2.4 GHz `25.8 MBit/s` PHY · tablet 5 GHz `433 Mbps`) | Host FPS (`TX`) | Startup `PING RTT` | Steady `PING RTT` (spikes) |
| :--- | :--- | :--- | :--- |
| **`--source test` (`quality` HEVC `1736x1088`)** | `56.9–60.0` (`60.0` steady) | `190.88 ms` *(was `2231.95 ms`)* | `4.72–14.24 ms` *(spikes `29.1–51.1 ms`)* |
| **`--source native` (`quality` KDE Wayland HEVC)** | `44.1–50.5` *(static desktop)* | `36.06 ms` *(was `2777.42 ms`)* | `4.20–7.69 ms` *(isolated spikes `94.8–125.9 ms`)* |

## 5. Encrypted UDP Transport (`AES-128-GCM` + `XOR-FEC`) & Frame Pacing

To eliminate TCP head-of-line blocking and smooth residual micro-stutters:
- **Dual channel:** TCP+TLS handles signaling (`AUTH`, `UDP_SETUP`, `HELLO`, `CONFIG`, `INPUT`, `Feedback`, `REQUEST_IDR`) while `VIDEO` travels over per-shard encrypted UDP (`AES-128-GCM` with an ephemeral 16-byte session key), MTU-fragmented with `XOR-FEC` parity and burst pacing on the host (`UdpVideoSender`).
- **Decoupled Android client:** dedicated thread for UDP receive + decrypt + FEC reconstruction, `ArrayBlockingQueue(8)` feeding `decodeThread` (`MediaCodec`), *Frame Pacing* aligned to `refreshMhz` in `drainThread`, plus Annex-B keyframe detection and `REQUEST_IDR` on unrecoverable loss.

| WiFi UDP+FEC Scenario (host 2.4 GHz · tablet 5 GHz) | Host FPS (`TX`) | Startup `PING RTT` (TLS channel) | Steady `PING RTT` (TLS channel) |
| :--- | :--- | :--- | :--- |
| **`--source test` (`quality` HEVC `1736x1088`)** | `57.5–60.0` (`60.0` steady) | `16.98 ms` *(was `190.88 ms` TCP)* | `5.21–7.62 ms` *(no spikes across window)* |
| **`--source test` (`quality` HEVC + interleaved FEC `p<=4` + ~25 ms Frame Pacing)** | `56.9–60.0` (`60.0` steady · `UDP RX ~60 fps`) | `5.37 ms` | `5.11–8.61 ms` (`fec_rec=0 \| lost=0 \| idr_req=0`) |

*(Note on micro-pauses over 2.4 GHz `25.8 MBit/s` PHY: active WiFi `power_save` caused two radio spikes every `6 s` of `107.6 ms` and `133.0 ms`, absorbed with zero block loss; WMM Video QoS marking `0x88` was also added to both host and Android UDP sockets.)*
