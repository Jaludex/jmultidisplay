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
| `1` | `HELLO` | Android → Host | `width: u32`, `height: u32`, `dpi: u32`, `refresh_mhz: u32` (16 bytes, BE) |
| `2` | `CONFIG` | Host → Android | Reservado (códec elegido, SPS/PPS) |
| `3` | `VIDEO` | Host → Android | Una Access Unit H.264 en formato Annex-B (`byte-stream`, `alignment=au`) |
| `4` | `INPUT` | Android → Host | Reservado (F2: pointerId, acción, x/y normalizados, presión) |
| `5` | `PING` | Bidireccional | Payload opcional (p. ej. timestamp) |
| `6` | `PONG` | Bidireccional | Eco del payload de `PING` |

## Vector de prueba compartido (Python / Rust / Kotlin)

Trama `HELLO` con `pts_us = 0x0102030405060708`, `width = 1920`, `height = 1200`, `dpi = 224`, `refresh_mhz = 60000`:

- Cabecera (13 bytes): `01 00 00 00 10 01 02 03 04 05 06 07 08`
- Payload (16 bytes): `00 00 07 80 00 00 04 b0 00 00 00 e0 00 00 ea 60`
