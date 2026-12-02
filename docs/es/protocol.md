[English](../en/protocol.md) | **Español**

# Protocolo de comunicación (JMultiDisplay)

Especificación del protocolo binario entre el host de escritorio (`jmultidisplay-host`) y la aplicación cliente Android.

## 1. Transportes soportados

- **USB (`adb reverse`):** el host configura `adb reverse tcp:27183 tcp:27183` y escucha en `127.0.0.1:27183`. Toda la comunicación (`HELLO`, `CONFIG`, `VIDEO`, `INPUT`, `PING`/`PONG`) circula en claro por el túnel local ADB.
- **WiFi local (LAN):**
  1. Descubrimiento opcional por mDNS (`_jmultidisplay._tcp.local.`) con registros TXT (`ver=2`, `tls=1`, `fp=<sha256>`).
  2. Canal de control y señalización sobre **TCP + TLS** (`rustls` ECDSA P-256 con pinning de huella SHA-256 en Android) autenticado con PIN (`AUTH` / `AUTH_RESULT`).
  3. Canal de video opcional por **UDP cifrado (`AES-128-GCM`)** con marcado QoS DSCP `0x88` (WMM `AC_VI`), fragmentación por MTU, paridad `XOR-FEC` intercalada y `REQUEST_IDR` ante pérdida irrecuperable.

---

## 2. Formato de trama (canal TCP / TLS)

Todos los enteros multi-byte se codifican en **big-endian** (network byte order). Tamaño máximo permitido de `payload`: **16 MiB** (`16 * 1024 * 1024` bytes).

```text
+---------+------------+--------------+-----------------------+
| tipo u8 | len u32 BE | pts_us u64 BE| payload (len bytes)   |
+---------+------------+--------------+-----------------------+
  1 byte     4 bytes       8 bytes          len bytes
```

Cabecera fija: **13 bytes**.

---

## 3. Tipos de trama

| Valor | Nombre | Dirección | Payload |
| :--- | :--- | :--- | :--- |
| `1` | `HELLO` | Android → Host | **16 B (base):** `width: u32`, `height: u32`, `dpi: u32`, `refresh_mhz: u32`.<br>**24 B (ext):** añade `max_codec_w: u32`, `max_codec_h: u32` (tope HW de `MediaCodec`; `0` = sin límite explícito).<br>**28 B (v2):** añade `codec_flags: u32` (`bit 0 = H264`, `bit 1 = HEVC`). |
| `2` | `CONFIG` | Host → Android | **12 B (base):** `width: u32`, `height: u32`, `rotation_deg: u32` (`0` o `90` horario).<br>**16 B (v2):** añade `codec: u32` (`0 = H.264`, `1 = HEVC`). |
| `3` | `VIDEO` | Host → Android | Una Access Unit H.264 o HEVC en formato Annex-B (`byte-stream`, `alignment=au`). Usado en USB o en WiFi si no se activa UDP. |
| `4` | `INPUT` | Android → Host | **10 B:** `action: u8` (`0 = Down`, `1 = Move`, `2 = Up`), `pointer_id: u8`, `x_norm: u32` (`0..=65535`), `y_norm: u32` (`0..=65535`). |
| `5` | `PING` | Bidireccional | Payload opcional; `pts_us` transporta la marca temporal monotónica en µs para medir RTT. |
| `6` | `PONG` | Bidireccional | Eco exacto de `pts_us` y del payload recibido en `PING`. |
| `7` | `AUTH` | Android → Host | Bytes UTF-8 del PIN de emparejamiento (solo tras completar handshake TLS). Comparación en tiempo constante con bloqueo temporal tras 5 fallos. |
| `8` | `AUTH_RESULT` | Host → Android | **1 B:** `1` = autenticado, `0` = rechazado (cierra conexión). |
| `9` | `FEEDBACK` | Android → Host | **8 B:** `rtt_us: u32`, `loss_permille: u16`, `rx_fps_x10: u16`. Alimenta el controlador AIMD de bitrate adaptativo en el host. |
| `10` | `UDP_SETUP` | Bidireccional | **Android → Host (2 B):** puerto UDP de escucha (`u16` BE, `!= 0`).<br>**Host → Android (16 B):** clave de sesión efímera de 128 bits para `AES-128-GCM`. |
| `11` | `REQUEST_IDR` | Android → Host | **0 B:** solicita un keyframe (IDR) inmediato cuando una pérdida UDP no se puede reconstruir por FEC. |

### Flujo de inicio de sesión

1. *(Solo WiFi)* Handshake TLS con pinning SHA-256 → cliente envía `AUTH` → host responde `AUTH_RESULT = 1`.
2. *(Solo WiFi UDP)* Cliente envía `UDP_SETUP` con su puerto UDP → host responde `UDP_SETUP` con la clave `AES-128-GCM` de 16 bytes.
3. Cliente envía `HELLO` → host planifica la resolución respetando el modo y los topes del decodificador, negocia el códec (`HEVC` o `H.264`), crea/reconfigura el monitor virtual y envía `CONFIG`.
4. Comienza el envío continuo de `VIDEO` (TCP/USB o UDP/WiFi) y el intercambio de `INPUT`, `PING`/`PONG`, `FEEDBACK` y `REQUEST_IDR`.

---

## 4. Transporte de video UDP cifrado + XOR-FEC (WiFi)

Cada Access Unit (`pts_us` + payload Annex-B) se empaqueta como `[pts_us: u64 BE | au_bytes]`, se divide en `k` fragmentos de datos (`~1200` bytes por fragmento, `1 <= k <= 256`) y se añaden `p` fragmentos de paridad XOR intercalados (`p = 1` si `k < 4`, `p = 2` si `4 <= k < 12`, `p = 4` si `k >= 12`), permitiendo recuperar hasta `p` pérdidas consecutivas dentro de un bloque.

### Formato del fragmento antes de cifrar

```text
+-------------+--------------+---------------+-----------------+-------------------+
| block_id u32| shard_idx u16| data_shards u16| parity_shards u16| shard_data (bytes)|
+-------------+--------------+---------------+-----------------+-------------------+
    4 bytes       2 bytes        2 bytes           2 bytes             variable
```

Los `k` fragmentos de datos reconstruidos forman `[pkt_len: u32 BE | pts_us: u64 BE | Annex-B AU]` (con relleno cero al final del último fragmento).

### Datagrama UDP cifrado (`AES-128-GCM`)

```text
+---------------------+------------------------------------+----------------+
| nonce (12 bytes)    | ciphertext (fragmento serializado) | tag (16 bytes) |
+---------------------+------------------------------------+----------------+
```

El nonce de 12 bytes se construye de forma determinista y única por sesión como:
`[0, 0, 0, 0, block_id[0..4], shard_idx[0..2], 0, 0]` (big-endian).

---

## 5. Vectores de prueba compartidos (Rust / Kotlin)

1. Trama `HELLO` base (`pts_us = 0x0102030405060708`, `width = 1920`, `height = 1200`, `dpi = 224`, `refresh_mhz = 60000`):
   - Cabecera (13 bytes): `01 00 00 00 10 01 02 03 04 05 06 07 08`
   - Payload (16 bytes): `00 00 07 80 00 00 04 b0 00 00 00 e0 00 00 ea 60`
2. Trama `CONFIG` base (`pts_us = 0`, `width = 1728`, `height = 1080`, `rotation_deg = 90`):
   - Cabecera (13 bytes): `02 00 00 00 0c 00 00 00 00 00 00 00 00`
   - Payload (12 bytes): `00 00 06 c0 00 00 04 38 00 00 00 5a`
3. Trama `INPUT` (`pts_us = 0`, `action = Down (0)`, `pointer_id = 0`, `x_norm = 32768`, `y_norm = 16384`):
   - Cabecera (13 bytes): `04 00 00 00 0a 00 00 00 00 00 00 00 00`
   - Payload (10 bytes): `00 00 00 00 80 00 00 00 40 00`
