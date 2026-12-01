# Comparativa WiFi local (TLS + PIN + mDNS) vs Cable USB

Registro de pruebas de seguridad, estabilidad y rendimiento de **JMultiDisplay** comparando el transporte **WiFi local cifrado (`--wifi`)** frente al túnel **USB (`adb reverse`)**.

## Entorno de prueba

- **Fecha:** 2026-11-30
- **Host:** Fedora Linux 44 (`192.168.0.239`, Intel Core i5-13420H + NVIDIA RTX 4050, `nvh265enc` HEVC)
- **Cliente Android:** Amazon Fire HD 10 (`KFMAWI`, `G0011J061032072C`, WiFi `192.168.0.111`, `OMX.MTK.VIDEO.DECODER.HEVC`)
- **Fuente de video:** `--source test` (`videotestsrc pattern=ball`, `1736x1088` en `quality` y `1152x720` en `performance`, `rot=90°`)

## 1. Pruebas de seguridad verificadas

| Prueba | Resultado observado |
| :--- | :--- |
| **Rechazo de texto plano sobre `--wifi`** | Cliente TCP sin TLS recibió alerta fatal TLS (`\x15\x03\x03\x00\x02\x022`) y el host cerró con `handshake TLS fallido: received corrupt message of type InvalidContentType`. |
| **Pinning SHA-256 en Android (`X509TrustManager`)** | Configurando huella incorrecta (`0000...`), la Fire HD 10 rechazó el handshake inmediatamente (`Stream session ended: TLS fingerprint mismatch`). |
| **Rechazo de PIN inválido + Rate Limiting** | PIN erróneo (`000000`) recibió `FrameType::AuthResult = 0` (`08000000010000000000000000`) y el host registró `PIN inválido (intento 1/5)`. Unit test `tls_rejects_plaintext_and_rate_limits_wrong_pin` verifica bloqueo tras 5 fallos. |
| **Comparación en tiempo constante y permisos de clave** | `verify_pin_ct` sin retorno temprano por contenido y `tls_key.pem` persistido con permisos `0o600` (verificado por unit test `tls_identity_persists_with_0600_perms_and_pin_verifier_is_strict`). |

## 2. Pruebas de estabilidad y adaptabilidad

- **Reconexión WiFi TLS en caliente (`performance`, 20 s):** tras `am force-stop` y relanzamiento de `MainActivity`, el cliente re-autenticó por TLS + PIN y retomó la transmisión (`TX: 57.8 -> 60.1 fps`) sin reiniciar el servidor ni fugar instancias `OMX`.
- **Controlador de bitrate adaptativo (AIMD):** en la sesión `quality` WiFi reaccionó en vivo a los picos iniciales de RTT (`20000 -> 15000 -> 11250 kbps`) y empezó a recuperar (`+1000 -> 12250 kbps`) al estabilizarse el RTT en `8.6 ms`.
- **XOR-FEC por bloques (`host/protocol/src/fec.rs` y `android/.../Fec.kt`):** cubierto por tests unitarios compartidos (`recovers_any_single_lost_shard_and_handles_out_of_order` y `multi_loss_does_not_corrupt_or_panic` en Rust y Kotlin). *(Nota: sobre TCP/TLS la fiabilidad de transporte la aporta TCP; las primitivas XOR-FEC quedan implementadas y probadas para transporte por datagramas/UDP).*
- **Descubrimiento mDNS (`_jmultidisplay._tcp.local.`):** `avahi-browse -rt _jmultidisplay._tcp` resolvió en red local `JMultiDisplay (MSIFedora)` en `192.168.0.239:27183` con TXT `ver=2`, `tls=1` y `fp=<sha256>`; en Android `NsdManager` inició el escaneo (`mDNS discovery started: _jmultidisplay._tcp.`).

## 3. Rendimiento comparado: WiFi TLS vs Cable USB

| Modo / Transporte | FPS Host (`TX`) | FPS Android (`StreamAvgFramerate`) | `PING RTT` estable (pico arranque) | CPU Host (1 núcleo / 12 hilos) | RAM Host (RSS) |
| :--- | :--- | :--- | :--- | :--- | :--- |
| **USB `quality` (`1736x1088` HEVC)** | `56.7–60.2` (`60.0` estable) | `60.004` (`60.000` instant.) | `3.07–5.11 ms` (pico `43.13 ms`, arranque `340.6 ms`) | `24.8%` / `2.1%` | `277.6 MB` |
| **WiFi TLS `quality` (`1736x1088` HEVC)** | `52.8–60.1` (`60.0` estable) | `60.000` (`60.000` instant.) | `3.82–11.67 ms` (arranque `2231.95 ms`) | `17.3%` / `1.4%` | `279.3 MB` |
| **USB `performance` (`1152x720` HEVC)** | `57.9–60.1` (`60.0` estable) | `60.000` (`60.000` instant.) | `2.75–4.89 ms` (arranque `216.83 ms`) | `16.6%` / `1.4%` | `243.7 MB` |
| **WiFi TLS `performance` (`1152x720` HEVC)** | `57.7–60.1` (`60.0` estable) | — *(reconectado a mitad de ventana)* | `3.03–14.33 ms` (arranque `2006.93 ms` / `76.21 ms` reconex.) | `22.5%` / `1.9%` | `246.2 MB` |

## Conclusiones

- **Fluidez idéntica en red limpia:** WiFi con TLS 1.3 (`rustls` + pinning SHA-256) sostiene los **60.0 fps** exactos tanto en `quality` como en `performance` sin sobrecarga apreciable de RAM (~`2 MB` frente a USB) ni CPU.
- **Latencia:** USB mantiene RTT más constante (`~2.8–5.1 ms`), mientras WiFi añade apenas `~1–9 ms` adicionales en estado estable (`3.0–14.3 ms`), con un pico de `~2.0–2.2 s` solo durante el arranque inicial del decodificador/pipeline.

## 4. Optimización anti-artefactos y anti-bufferbloat (post-F6)

Tras detectar artefactos visuales en movimiento y picos de latencia (`2.2–2.7 s` al arranque y `~668 ms` por cola TCP en WiFi 2.4 GHz), se aplicaron cinco correcciones:
1. `appsink` sin descarte de P-frames (`drop=false max-buffers=4`, `gop-size=120`, `preset=p3` en NVENC) y espera de buffer libre en `MainActivity.kt` sin descartar AUs codificados.
2. Lectura no-bloqueante puntual en `TransportReader::poll_once` (`wifi.rs`) para no retener el `Mutex` TLS durante 4 ms frente a `write_frame`.
3. `FrameType::Config` enviado justo antes de `pipeline.set_state(Playing)` en `main.rs` (evita esperar la creación del monitor KDE Portal con el primer `PING` en vuelo).
4. `SO_SNDBUF` acotado a `64 KiB` en WiFi, bitrate inicial WiFi `8000`/`6000`/`4000` kbps, `vbv-buffer-size = bitrate/4` en NVENC y `BufferedInputStream` de `32 KiB` en Android.

| Escenario WiFi TLS (`192.168.0.239`, host 2.4 GHz `25.8 MBit/s` PHY · tablet 5 GHz `433 Mbps`) | FPS Host (`TX`) | `PING RTT` arranque | `PING RTT` estable (picos) |
| :--- | :--- | :--- | :--- |
| **`--source test` (`quality` HEVC `1736x1088`)** | `56.9–60.0` (`60.0` estable) | `190.88 ms` *(antes `2231.95 ms`)* | `4.72–14.24 ms` *(picos `29.1–51.1 ms`)* |
| **`--source native` (`quality` KDE Wayland HEVC)** | `44.1–50.5` *(escritorio estático)* | `36.06 ms` *(antes `2777.42 ms`)* | `4.20–7.69 ms` *(picos aislados `94.8–125.9 ms`)* |

## 5. Transporte UDP cifrado (`AES-128-GCM` + `XOR-FEC`) y Frame Pacing (cierre F6)

Para eliminar el *Head-of-Line blocking* de TCP y suavizar micro-tirones:
- **Canal dual:** TCP+TLS queda reservado para señalización (`AUTH`, `UDP_SETUP`, `HELLO`, `CONFIG`, `INPUT`, `Feedback`, `REQUEST_IDR`) y `VIDEO` viaja por UDP cifrado por fragmento (`AES-128-GCM` con clave de sesión efímera de 16 B), fragmentado por MTU con paridad `XOR-FEC` y pacing de ráfagas en el host (`UdpVideoSender`).
- **Cliente Android desacoplado:** recepción UDP + descifrado + reconstrucción FEC en hilo dedicado, cola `ArrayBlockingQueue(8)` hacia `decodeThread` (`MediaCodec`) y *Frame Pacing* respecto a `refreshMhz` en `drainThread`, más detección Annex-B de keyframes + `REQUEST_IDR` ante pérdida no recuperable.

| Escenario WiFi UDP+FEC (`192.168.0.239`, host 2.4 GHz · tablet 5 GHz) | FPS Host (`TX`) | `PING RTT` arranque (canal TLS) | `PING RTT` estable (canal TLS) |
| :--- | :--- | :--- | :--- |
| **`--source test` (`quality` HEVC `1736x1088`)** | `57.5–60.0` (`60.0` estable) | `16.98 ms` *(antes `190.88 ms` TCP)* | `5.21–7.62 ms` *(sin picos en toda la ventana)* |
| **`--source test` (`quality` HEVC + FEC intercalado `p≤4` + Frame Pacing ~25 ms)** | `56.9–60.0` (`60.0` estable · `UDP RX ~60 fps`) | `5.37 ms` | `5.11–8.61 ms` (`fec_rec=0 \| lost=0 \| idr_req=0`) |

*(Nota sobre micro-pausas en la prueba con `wlo1`: el portátil estaba en WiFi `2.4 GHz` a `25.8 MBit/s` PHY con `iw dev wlo1 get power_save -> on`, produciendo dos picos de radio cada `6 s` de `107.6 ms` y `133.0 ms` absorbidos sin pérdida de bloques; se añadió además marcado QoS WMM Video `0x88` en los sockets UDP de host y Android. La captura `--source native` por CLI quedó retenida en `xdg-desktop-portal` `Start`, pendiente de validación visual directa desde la sesión interactiva).*
