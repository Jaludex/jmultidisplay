**English** | [Español](../es/protocol.md)

# Communication Protocol (JMultiDisplay)

Binary protocol specification between the desktop host (`jmultidisplay-host`) and the Android client application.

## 1. Supported Transports

- **USB (`adb reverse`):** the host configures `adb reverse tcp:27183 tcp:27183` and listens on `127.0.0.1:27183`. All frames (`HELLO`, `CONFIG`, `VIDEO`, `INPUT`, `PING`/`PONG`) flow unencrypted over the local ADB tunnel.
- **Local WiFi (LAN):**
  1. Optional mDNS discovery (`_jmultidisplay._tcp.local.`) advertising TXT records (`ver=2`, `tls=1`, `fp=<sha256>`).
  2. Control and signaling channel over **TCP + TLS** (`rustls` ECDSA P-256 with SHA-256 certificate pinning on Android), PIN-authenticated (`AUTH` / `AUTH_RESULT`).
  3. Optional video channel over **encrypted UDP (`AES-128-GCM`)** with QoS DSCP `0x88` (WMM `AC_VI`), MTU fragmentation, interleaved `XOR-FEC` parity, and `REQUEST_IDR` on unrecoverable packet loss.

---

## 2. Frame Format (TCP / TLS Channel)

All multi-byte integers use **big-endian** (network byte order). Maximum allowed `payload` size: **16 MiB** (`16 * 1024 * 1024` bytes).

```text
+---------+------------+--------------+-----------------------+
| type u8 | len u32 BE | pts_us u64 BE| payload (len bytes)   |
+---------+------------+--------------+-----------------------+
  1 byte     4 bytes       8 bytes          len bytes
```

Fixed header size: **13 bytes**.

---

## 3. Frame Types

| Value | Name | Direction | Payload |
| :--- | :--- | :--- | :--- |
| `1` | `HELLO` | Android → Host | **16 B (base):** `width: u32`, `height: u32`, `dpi: u32`, `refresh_mhz: u32`.<br>**24 B (ext):** adds `max_codec_w: u32`, `max_codec_h: u32` (`MediaCodec` HW limit; `0` = no explicit limit).<br>**28 B (v2):** adds `codec_flags: u32` (`bit 0 = H264`, `bit 1 = HEVC`). |
| `2` | `CONFIG` | Host → Android | **12 B (base):** `width: u32`, `height: u32`, `rotation_deg: u32` (`0` or `90` clockwise).<br>**16 B (v2):** adds `codec: u32` (`0 = H.264`, `1 = HEVC`). |
| `3` | `VIDEO` | Host → Android | One H.264 or HEVC Access Unit in Annex-B format (`byte-stream`, `alignment=au`). Used on USB or on WiFi when UDP is not enabled. |
| `4` | `INPUT` | Android → Host | **10 B:** `action: u8` (`0 = Down`, `1 = Move`, `2 = Up`), `pointer_id: u8`, `x_norm: u32` (`0..=65535`), `y_norm: u32` (`0..=65535`). |
| `5` | `PING` | Bidirectional | Optional payload; `pts_us` carries the sender monotonic timestamp in µs for RTT measurement. |
| `6` | `PONG` | Bidirectional | Exact echo of `pts_us` and payload received in `PING`. |
| `7` | `AUTH` | Android → Host | UTF-8 pairing PIN bytes (sent only after TLS handshake). Verified in constant time with temporary lockout after 5 failures. |
| `8` | `AUTH_RESULT` | Host → Android | **1 B:** `1` = authenticated, `0` = rejected (closes connection). |
| `9` | `FEEDBACK` | Android → Host | **8 B:** `rtt_us: u32`, `loss_permille: u16`, `rx_fps_x10: u16`. Drives the host's AIMD adaptive bitrate controller. |
| `10` | `UDP_SETUP` | Bidirectional | **Android → Host (2 B):** listening UDP port (`u16` BE, `!= 0`).<br>**Host → Android (16 B):** ephemeral 128-bit `AES-128-GCM` session key. |
| `11` | `REQUEST_IDR` | Android → Host | **0 B:** requests an immediate keyframe (IDR) when UDP packet loss cannot be recovered by FEC. |

### Session Handshake Flow

1. *(WiFi only)* TLS handshake with SHA-256 pinning → client sends `AUTH` → host replies `AUTH_RESULT = 1`.
2. *(WiFi UDP only)* Client sends `UDP_SETUP` with its UDP port → host replies `UDP_SETUP` with the 16-byte `AES-128-GCM` session key.
3. Client sends `HELLO` → host plans the virtual resolution respecting mode and decoder limits, negotiates the codec (`HEVC` or `H.264`), creates/reconfigures the virtual display, and sends `CONFIG`.
4. Continuous `VIDEO` streaming (TCP/USB or UDP/WiFi) begins alongside `INPUT`, `PING`/`PONG`, `FEEDBACK`, and `REQUEST_IDR`.

---

## 4. Encrypted UDP Video + XOR-FEC (WiFi)

Each Access Unit (`pts_us` + Annex-B payload) is packed as `[pts_us: u64 BE | au_bytes]`, split into `k` data shards (`~1200` bytes each, `1 <= k <= 256`), and paired with `p` interleaved XOR parity shards (`p = 1` for `k < 4`, `p = 2` for `4 <= k < 12`, `p = 4` for `k >= 12`), recovering up to `p` consecutive shard losses per block.

### Shard Layout Before Encryption

```text
+-------------+--------------+---------------+-----------------+-------------------+
| block_id u32| shard_idx u16| data_shards u16| parity_shards u16| shard_data (bytes)|
+-------------+--------------+---------------+-----------------+-------------------+
    4 bytes       2 bytes        2 bytes           2 bytes             variable
```

Reconstructing the `k` data shards yields `[pkt_len: u32 BE | pts_us: u64 BE | Annex-B AU]` (zero-padded at the end of the final shard).

### Encrypted UDP Datagram (`AES-128-GCM`)

```text
+---------------------+------------------------------------+----------------+
| nonce (12 bytes)    | ciphertext (serialized shard)      | tag (16 bytes) |
+---------------------+------------------------------------+----------------+
```

The 12-byte nonce is constructed deterministically and uniquely per session as:
`[0, 0, 0, 0, block_id[0..4], shard_idx[0..2], 0, 0]` (big-endian).

---

## 5. Shared Test Vectors (Rust / Kotlin)

1. Base `HELLO` frame (`pts_us = 0x0102030405060708`, `width = 1920`, `height = 1200`, `dpi = 224`, `refresh_mhz = 60000`):
   - Header (13 bytes): `01 00 00 00 10 01 02 03 04 05 06 07 08`
   - Payload (16 bytes): `00 00 07 80 00 00 04 b0 00 00 00 e0 00 00 ea 60`
2. Base `CONFIG` frame (`pts_us = 0`, `width = 1728`, `height = 1080`, `rotation_deg = 90`):
   - Header (13 bytes): `02 00 00 00 0c 00 00 00 00 00 00 00 00`
   - Payload (12 bytes): `00 00 06 c0 00 00 04 38 00 00 00 5a`
3. `INPUT` frame (`pts_us = 0`, `action = Down (0)`, `pointer_id = 0`, `x_norm = 32768`, `y_norm = 16384`):
   - Header (13 bytes): `04 00 00 00 0a 00 00 00 00 00 00 00 00`
   - Payload (10 bytes): `00 00 00 00 80 00 00 00 40 00`
