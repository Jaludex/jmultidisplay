#!/usr/bin/env python3
"""Spike F0: monitor virtual vía xdg-desktop-portal ScreenCast + GStreamer + TCP."""

import argparse
import json
import os
import secrets
import socket
import struct
import subprocess
import sys
import threading
import time

FRAME_HELLO = 1
FRAME_CONFIG = 2
FRAME_VIDEO = 3
FRAME_INPUT = 4
FRAME_PING = 5
FRAME_PONG = 6

HEADER_FMT = ">BIQ"
HEADER_SIZE = struct.calcsize(HEADER_FMT)
HELLO_FMT = ">IIII"
HELLO_SIZE = struct.calcsize(HELLO_FMT)

# Vector compartido con host/protocol (Rust) y android (Kotlin)
TEST_VECTOR_HELLO = bytes.fromhex(
    "0100000010010203040506070800000780000004b0000000e00000ea60"
)


def pack_frame(frame_type: int, pts_us: int, payload: bytes) -> bytes:
    if not (0 <= frame_type <= 0xFF):
        raise ValueError(f"invalid frame_type: {frame_type}")
    return struct.pack(HEADER_FMT, frame_type, len(payload), pts_us) + payload


def unpack_header(data: bytes) -> tuple[int, int, int]:
    if len(data) != HEADER_SIZE:
        raise ValueError(f"expected {HEADER_SIZE} bytes, got {len(data)}")
    return struct.unpack(HEADER_FMT, data)


def pack_hello(width: int, height: int, dpi: int, refresh_mhz: int) -> bytes:
    return struct.pack(HELLO_FMT, width, height, dpi, refresh_mhz)


def unpack_hello(payload: bytes) -> tuple[int, int, int, int]:
    if len(payload) != HELLO_SIZE:
        raise ValueError(f"expected {HELLO_SIZE} bytes for HELLO, got {len(payload)}")
    return struct.unpack(HELLO_FMT, payload)


def recv_exact(sock: socket.socket, n: int) -> bytes:
    buf = bytearray()
    while len(buf) < n:
        chunk = sock.recv(n - len(buf))
        if not chunk:
            raise ConnectionError("peer closed connection")
        buf.extend(chunk)
    return bytes(buf)


def selftest() -> None:
    payload = pack_hello(1920, 1200, 224, 60000)
    frame = pack_frame(FRAME_HELLO, 0x0102030405060708, payload)
    assert frame == TEST_VECTOR_HELLO, f"mismatch: {frame.hex()} != {TEST_VECTOR_HELLO.hex()}"
    ftype, length, pts = unpack_header(frame[:HEADER_SIZE])
    assert (ftype, length, pts) == (FRAME_HELLO, HELLO_SIZE, 0x0102030405060708)
    assert unpack_hello(frame[HEADER_SIZE:]) == (1920, 1200, 224, 60000)
    print("OK: selftest passed")


def open_virtual_screencast() -> tuple[int, int, dict]:
    """Abre un monitor virtual mediante org.freedesktop.portal.ScreenCast (types=4)."""
    import gi

    gi.require_version("Gio", "2.0")
    gi.require_version("GLib", "2.0")
    from gi.repository import Gio, GLib

    bus = Gio.bus_get_sync(Gio.BusType.SESSION, None)
    sender = bus.get_unique_name()[1:].replace(".", "_")
    portal_name = "org.freedesktop.portal.Desktop"
    portal_path = "/org/freedesktop/portal/desktop"
    iface = "org.freedesktop.portal.ScreenCast"
    loop = GLib.MainLoop()

    def portal_request(method: str, args_sig: str, args_tuple: tuple, options: dict) -> tuple[int, dict]:
        token = f"jmd_{secrets.token_hex(6)}"
        options["handle_token"] = GLib.Variant("s", token)
        req_path = f"/org/freedesktop/portal/desktop/request/{sender}/{token}"
        result: dict[str, object] = {}

        def on_response(_conn, _sender, _path, _iface, _signal, params):
            code, res = params.unpack()
            result["code"] = code
            result["res"] = res
            loop.quit()

        sub_id = bus.signal_subscribe(
            portal_name,
            "org.freedesktop.portal.Request",
            "Response",
            req_path,
            None,
            Gio.DBusSignalFlags.NO_MATCH_RULE,
            on_response,
        )
        try:
            full_args = GLib.Variant(f"({args_sig}a{{sv}})", (*args_tuple, options))
            bus.call_sync(
                portal_name,
                portal_path,
                iface,
                method,
                full_args,
                None,
                Gio.DBusCallFlags.NONE,
                -1,
                None,
            )
            loop.run()
        finally:
            bus.signal_unsubscribe(sub_id)
        return int(result["code"]), dict(result["res"])

    session_token = f"jmd_sess_{secrets.token_hex(6)}"
    code, res = portal_request(
        "CreateSession",
        "",
        (),
        {"session_handle_token": GLib.Variant("s", session_token)},
    )
    if code != 0:
        raise RuntimeError(f"CreateSession failed with response={code}")
    session_handle = res["session_handle"]

    # types=4 (VIRTUAL), cursor_mode=2 (Embedded)
    code, _ = portal_request(
        "SelectSources",
        "o",
        (session_handle,),
        {
            "types": GLib.Variant("u", 4),
            "cursor_mode": GLib.Variant("u", 2),
            "multiple": GLib.Variant("b", False),
        },
    )
    if code != 0:
        raise RuntimeError(f"SelectSources(VIRTUAL) failed with response={code}")

    print("Esperando confirmación en el diálogo del portal de KDE...", flush=True)
    code, res = portal_request("Start", "os", (session_handle, ""), {})
    if code != 0:
        raise RuntimeError(f"Start failed or cancelled (response={code})")

    streams = res.get("streams", [])
    if not streams:
        raise RuntimeError("Portal returned no streams")
    node_id, props = streams[0]
    print(f"Portal VIRTUAL activo: node_id={node_id}, props={props}", flush=True)

    ret, fd_list = bus.call_with_unix_fd_list_sync(
        portal_name,
        portal_path,
        iface,
        "OpenPipeWireRemote",
        GLib.Variant("(oa{sv})", (session_handle, {})),
        GLib.VariantType("(h)"),
        Gio.DBusCallFlags.NONE,
        -1,
        None,
        None,
    )
    fd_idx = ret.unpack()[0]
    pw_fd = os.dup(fd_list.get(fd_idx))
    return pw_fd, int(node_id), dict(props)


TEST_SOURCE = "videotestsrc is-live=true pattern=ball ! video/x-raw,width=1920,height=1080,framerate=60/1"


def build_pipewire_source(pw_fd: int, target: str) -> str:
    # Evita que WirePlumber enlace a la webcam si el nodo del portal no existe.
    return (
        f'pipewiresrc fd={pw_fd} target-object={target} do-timestamp=true '
        f'stream-properties="props,node.dont-fallback=(boolean)true,node.dont-reconnect=(boolean)true"'
    )


def build_pipeline_desc(source_desc: str, encoder: str, bitrate_kbps: int) -> str:
    if encoder == "nvenc":
        enc = (
            f"nvh264enc tune=ultra-low-latency preset=p1 zerolatency=true "
            f"rc-mode=cbr bitrate={bitrate_kbps} gop-size=-1 bframes=0 repeat-sequence-header=true"
        )
    elif encoder == "openh264":
        enc = (
            f"openh264enc usage-type=screen complexity=low rate-control=bitrate "
            f"bitrate={bitrate_kbps * 1000} gop-size=60 enable-frame-skip=false "
            f"! video/x-h264,profile=constrained-baseline"
        )
    else:
        raise ValueError(f"unknown encoder: {encoder}")

    return (
        f"{source_desc} ! "
        f"videoconvert ! video/x-raw,format=NV12 ! "
        f"{enc} ! "
        f"h264parse config-interval=-1 ! "
        f"video/x-h264,stream-format=byte-stream,alignment=au ! "
        f"appsink name=sink emit-signals=true sync=false max-buffers=1 drop=true"
    )


def pw_node_exists(target_serial: str) -> bool:
    proc = subprocess.run(["pw-dump"], capture_output=True, text=True, check=False)
    if proc.returncode != 0:
        return False
    try:
        objs = json.loads(proc.stdout)
    except json.JSONDecodeError:
        return False
    for obj in objs:
        if "Node" not in obj.get("type", ""):
            continue
        props = (obj.get("info") or {}).get("props") or {}
        if str(props.get("object.serial", "")) == target_serial:
            return True
    return False


def run_server(host: str, port: int, source: str, encoder: str, bitrate_kbps: int) -> None:
    import gi

    gi.require_version("Gst", "1.0")
    gi.require_version("GLib", "2.0")
    from gi.repository import GLib, Gst

    Gst.init(None)
    pw_fd: int | None = None
    if source == "portal":
        pw_fd, node_id, props = open_virtual_screencast()
        target = str(props.get("pipewire-serial", node_id))
        present_now = pw_node_exists(target)
        print(f"Nodo KWin presente (t=0s): {'sí' if present_now else 'no'} (serial={target})", flush=True)
        time.sleep(1.0)
        present_1s = pw_node_exists(target)
        print(f"Nodo KWin presente (t=1s): {'sí' if present_1s else 'no'} (serial={target})", flush=True)
        if not present_1s:
            print(
                f"ERROR: el nodo PipeWire {target} del monitor virtual no existe; abortando sin abrir pipeline.",
                file=sys.stderr,
                flush=True,
            )
            os.close(pw_fd)
            sys.exit(2)
        source_desc = build_pipewire_source(pw_fd, target)
    else:
        source_desc = TEST_SOURCE

    pipeline_desc = build_pipeline_desc(source_desc, encoder, bitrate_kbps)
    print(f"Pipeline: {pipeline_desc}", flush=True)
    pipeline = Gst.parse_launch(pipeline_desc)
    sink = pipeline.get_by_name("sink")

    client_lock = threading.Lock()
    client_sock: list[socket.socket | None] = [None]
    stats = {"frames": 0, "bytes": 0, "last_log": time.monotonic()}

    def force_keyframe() -> None:
        # Pide un IDR inmediato para que un cliente recién conectado decodifique al instante.
        ev = Gst.Event.new_custom(
            Gst.EventType.CUSTOM_UPSTREAM,
            Gst.Structure.new_empty("GstForceKeyUnit"),
        )
        sink.send_event(ev)

    def on_new_sample(appsink):
        sample = appsink.emit("pull-sample")
        if sample is None:
            return Gst.FlowReturn.OK
        buf = sample.get_buffer()
        ok, map_info = buf.map(Gst.MapFlags.READ)
        if not ok:
            return Gst.FlowReturn.OK
        try:
            pts_ns = buf.pts
            pts_us = (pts_ns // 1000) if pts_ns != Gst.CLOCK_TIME_NONE else int(time.monotonic() * 1_000_000)
            frame = pack_frame(FRAME_VIDEO, pts_us, bytes(map_info.data))
        finally:
            buf.unmap(map_info)

        with client_lock:
            sock = client_sock[0]
            if sock is not None:
                try:
                    sock.sendall(frame)
                    stats["frames"] += 1
                    stats["bytes"] += len(frame)
                except OSError as exc:
                    print(f"Cliente desconectado al enviar: {exc}", flush=True)
                    try:
                        sock.close()
                    except OSError:
                        pass
                    client_sock[0] = None

        now = time.monotonic()
        elapsed = now - stats["last_log"]
        if elapsed >= 2.0:
            fps = stats["frames"] / elapsed
            kbps = (stats["bytes"] * 8) / (elapsed * 1000)
            print(f"TX: {fps:.1f} fps | {kbps:.0f} kbps", flush=True)
            stats["frames"] = 0
            stats["bytes"] = 0
            stats["last_log"] = now
        return Gst.FlowReturn.OK

    sink.connect("new-sample", on_new_sample)

    def accept_loop() -> None:
        srv = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
        srv.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        srv.bind((host, port))
        srv.listen(1)
        print(f"Escuchando TCP en {host}:{port}", flush=True)
        while True:
            conn, addr = srv.accept()
            conn.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
            print(f"Cliente conectado desde {addr}", flush=True)
            try:
                hdr = recv_exact(conn, HEADER_SIZE)
                ftype, length, pts = unpack_header(hdr)
                payload = recv_exact(conn, length)
                if ftype == FRAME_HELLO:
                    w, h, dpi, refresh_mhz = unpack_hello(payload)
                    print(
                        f"HELLO: {w}x{h} @ {refresh_mhz / 1000:.2f} Hz, {dpi} dpi (pts={pts})",
                        flush=True,
                    )
                else:
                    print(f"Primer mensaje inesperado: tipo={ftype}, len={length}", flush=True)
            except Exception as exc:
                print(f"Error leyendo HELLO: {exc}", flush=True)
                conn.close()
                continue

            with client_lock:
                if client_sock[0] is not None:
                    try:
                        client_sock[0].close()
                    except OSError:
                        pass
                client_sock[0] = conn
            force_keyframe()

            # Bucle de lectura para PING o detectar cierre del cliente
            try:
                while True:
                    hdr = recv_exact(conn, HEADER_SIZE)
                    ftype, length, pts = unpack_header(hdr)
                    payload = recv_exact(conn, length) if length else b""
                    if ftype == FRAME_PING:
                        with client_lock:
                            if client_sock[0] is conn:
                                conn.sendall(pack_frame(FRAME_PONG, pts, payload))
            except OSError:
                print("Cliente cerró la conexión", flush=True)
                with client_lock:
                    if client_sock[0] is conn:
                        client_sock[0] = None
                try:
                    conn.close()
                except OSError:
                    pass

    threading.Thread(target=accept_loop, daemon=True).start()

    pipeline.set_state(Gst.State.PLAYING)
    bus = pipeline.get_bus()
    bus.add_signal_watch()
    main_loop = GLib.MainLoop()

    def on_bus_message(_bus, msg):
        if msg.type == Gst.MessageType.ERROR:
            err, dbg = msg.parse_error()
            print(f"GStreamer ERROR: {err} ({dbg})", file=sys.stderr, flush=True)
            main_loop.quit()
        elif msg.type == Gst.MessageType.EOS:
            print("GStreamer EOS", flush=True)
            main_loop.quit()

    bus.connect("message", on_bus_message)
    try:
        main_loop.run()
    except KeyboardInterrupt:
        pass
    finally:
        pipeline.set_state(Gst.State.NULL)
        if pw_fd is not None:
            os.close(pw_fd)


def main() -> None:
    parser = argparse.ArgumentParser(description="Spike F0 jmultidisplay (Linux Wayland)")
    parser.add_argument("--selftest", action="store_true", help="Ejecuta prueba de protocolo y sale")
    parser.add_argument("--host", default="127.0.0.1")
    parser.add_argument("--port", type=int, default=27183)
    parser.add_argument("--source", choices=["portal", "test"], default="portal")
    parser.add_argument("--encoder", choices=["nvenc", "openh264"], default="nvenc")
    parser.add_argument("--bitrate", type=int, default=20000, help="Bitrate en kbps (default: 20000)")
    args = parser.parse_args()

    if args.selftest:
        selftest()
        return

    run_server(args.host, args.port, args.source, args.encoder, args.bitrate)


if __name__ == "__main__":
    main()
