# Protocolo v0 (jmultidisplay)

Transporte inicial: TCP sobre USB mediante `adb reverse tcp:27183 tcp:27183`.
El host escucha en `127.0.0.1:27183`; Android se conecta como cliente.

## Formato de trama

Todos los enteros multi-byte se codifican en **big-endian** (network byte order).

```text
+---------+------------+--------------+-----------------------+
| tipo u8 | len u32 BE | pts_us u64 BE| payload (len bytes)   |
+---------+------------+--------------+-----------------------+
  1 byte     4 bytes       8 bytes          len bytes
```

Tamaño fijo de cabecera: **13 bytes**.

## Tipos de trama

| Valor | Nombre | Dirección | Payload |
|---|---|---|---|
| `1` | `HELLO` | Android → Host | `width: u32`, `height: u32`, `dpi: u32`, `refresh_mhz: u32` (16 bytes, BE) + opcionalmente `max_codec_w: u32`, `max_codec_h: u32` (24 bytes, BE) con los límites HW del decodificador AVC |
| `2` | `CONFIG` | Host → Android | `width: u32`, `height: u32`, `rotation_deg: u32` (12 bytes, BE). `width x height` es la resolución codificada del stream H.264; `rotation_deg` (`0` o `90`) indica la rotación horaria a aplicar en el cliente |
| `3` | `VIDEO` | Host → Android | Una Access Unit H.264 en formato Annex-B (`byte-stream`, `alignment=au`) |
| `4` | `INPUT` | Android → Host | `action: u8` (`0=Down`, `1=Move`, `2=Up`), `pointer_id: u8`, `x_norm: u32` (`0..=65535`), `y_norm: u32` (`0..=65535`) (10 bytes, BE) |
| `5` | `PING` | Bidireccional | Payload opcional; `pts_us` lleva el timestamp monotónico del emisor en µs para medir RTT |
| `6` | `PONG` | Bidireccional | Eco exacto de `pts_us` y del payload de `PING` |

## Vectores de prueba compartidos (Python / Rust / Kotlin)

1. Trama `HELLO` con `pts_us = 0x0102030405060708`, `width = 1920`, `height = 1200`, `dpi = 224`, `refresh_mhz = 60000`:
   - Cabecera (13 bytes): `01 00 00 00 10 01 02 03 04 05 06 07 08`
   - Payload (16 bytes): `00 00 07 80 00 00 04 b0 00 00 00 e0 00 00 ea 60`

2. Trama `CONFIG` con `pts_us = 0`, `width = 1728`, `height = 1080`, `rotation_deg = 90`:
   - Cabecera (13 bytes): `02 00 00 00 0c 00 00 00 00 00 00 00 00`
   - Payload (12 bytes): `00 00 06 c0 00 00 04 38 00 00 00 5a`

3. Trama `INPUT` con `pts_us = 0`, `action = Down (0)`, `pointer_id = 0`, `x_norm = 32768`, `y_norm = 16384`:
   - Cabecera (13 bytes): `04 00 00 00 0a 00 00 00 00 00 00 00 00`
   - Payload (10 bytes): `00 00 00 00 80 00 00 00 40 00`
