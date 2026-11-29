use std::env;
use std::fs::{File, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::fd::AsRawFd;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app as gst_app;
use protocol::{
    CONFIG_SIZE, DisplayPlan, FrameHeader, FrameType, HEADER_SIZE, HelloPayload, InputAction,
    InputPayload, plan_display,
};

const VIRTUAL_MONITOR_NAME: &str = "jmultidisplay";

static STOP: AtomicBool = AtomicBool::new(false);

unsafe extern "C" {
    fn signal(sig: i32, handler: extern "C" fn(i32)) -> usize;
    fn ioctl(fd: i32, req: u64, ...) -> i32;
}

extern "C" fn on_signal(_sig: i32) {
    STOP.store(true, Ordering::SeqCst);
}

fn install_signal_handlers() {
    // Asegura que Drop destruya el monitor virtual y uinput al recibir SIGINT (2) o SIGTERM (15).
    unsafe {
        signal(2, on_signal);
        signal(15, on_signal);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SourceMode {
    Kde,
    Test,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum EncoderMode {
    Nvenc,
    Openh264,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PerfMode {
    Quality,
    Balanced,
    Performance,
}

impl PerfMode {
    fn params(self) -> (u32, u32, u32, u32) {
        // (max_enc_w, max_enc_h, default_bitrate_kbps, keepalive_ms)
        match self {
            Self::Quality => (1920, 1080, 20000, 16),
            Self::Balanced => (1600, 900, 12000, 16),
            Self::Performance => (1280, 720, 8000, 12),
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Quality => "quality",
            Self::Balanced => "balanced",
            Self::Performance => "performance",
        }
    }
}

struct CliArgs {
    host: String,
    port: u16,
    source: SourceMode,
    encoder: EncoderMode,
    mode: PerfMode,
    bitrate_override: Option<u32>,
}

fn parse_args() -> Result<CliArgs, String> {
    let mut cfg = CliArgs {
        host: "127.0.0.1".to_string(),
        port: 27183,
        source: SourceMode::Kde,
        encoder: EncoderMode::Nvenc,
        mode: PerfMode::Quality,
        bitrate_override: None,
    };
    let mut args = env::args().skip(1);
    while let Some(flag) = args.next() {
        let next = |args: &mut dyn Iterator<Item = String>, name: &str| -> Result<String, String> {
            args.next().ok_or_else(|| format!("falta valor para {name}"))
        };
        match flag.as_str() {
            "--host" => cfg.host = next(&mut args, "--host")?,
            "--port" => {
                cfg.port = next(&mut args, "--port")?
                    .parse()
                    .map_err(|_| "puerto inválido".to_string())?;
            }
            "--bitrate" => {
                let kbps = next(&mut args, "--bitrate")?
                    .parse()
                    .map_err(|_| "bitrate inválido".to_string())?;
                cfg.bitrate_override = Some(kbps);
            }
            "--mode" => match next(&mut args, "--mode")?.as_str() {
                "quality" => cfg.mode = PerfMode::Quality,
                "balanced" => cfg.mode = PerfMode::Balanced,
                "performance" => cfg.mode = PerfMode::Performance,
                other => return Err(format!("modo desconocido: {other} (usa quality|balanced|performance)")),
            },
            "--source" => match next(&mut args, "--source")?.as_str() {
                "kde" => cfg.source = SourceMode::Kde,
                "test" => cfg.source = SourceMode::Test,
                other => return Err(format!("source desconocido: {other}")),
            },
            "--encoder" => match next(&mut args, "--encoder")?.as_str() {
                "nvenc" => cfg.encoder = EncoderMode::Nvenc,
                "openh264" => cfg.encoder = EncoderMode::Openh264,
                other => return Err(format!("encoder desconocido: {other}")),
            },
            "-h" | "--help" => {
                println!(
                    "Uso: jmultidisplay-host [--mode quality|balanced|performance] [--bitrate <kbps>] [--encoder nvenc|openh264] [--source kde|test] [--host 127.0.0.1] [--port 27183]"
                );
                std::process::exit(0);
            }
            other => return Err(format!("argumento desconocido: {other}")),
        }
    }
    Ok(cfg)
}

#[derive(Clone, Copy, Debug)]
struct DesktopLayout {
    virt_x: i32,
    virt_y: i32,
    virt_w: i32,
    virt_h: i32,
    total_w: i32,
    total_h: i32,
}

fn compute_target_layout(virt_w: u32, virt_h: u32) -> DesktopLayout {
    let mut max_right = 0i32;
    let mut max_bottom = 0i32;
    let virt_name = format!("Virtual-{VIRTUAL_MONITOR_NAME}");

    if let Ok(out) = Command::new("kscreen-doctor").arg("-j").output() {
        if let Ok(json) = serde_json::from_slice::<serde_json::Value>(&out.stdout) {
            if let Some(outputs) = json.get("outputs").and_then(|v| v.as_array()) {
                for o in outputs {
                    let enabled = o.get("enabled").and_then(|v| v.as_bool()).unwrap_or(false);
                    let rep = o.get("replicationSource").and_then(|v| v.as_i64()).unwrap_or(0);
                    let name = o.get("name").and_then(|v| v.as_str()).unwrap_or("");
                    if !enabled || rep != 0 || name == virt_name {
                        continue;
                    }
                    let x = o.pointer("/pos/x").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
                    let y = o.pointer("/pos/y").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
                    let w = o.pointer("/size/width").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
                    let h = o.pointer("/size/height").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
                    max_right = max_right.max(x + w);
                    max_bottom = max_bottom.max(y + h);
                }
            }
        }
    }

    let virt_x = if max_right > 0 { max_right } else { 1920 };
    let virt_y = 0;
    let vw = virt_w as i32;
    let vh = virt_h as i32;
    DesktopLayout {
        virt_x,
        virt_y,
        virt_w: vw,
        virt_h: vh,
        total_w: (virt_x + vw).max(max_right).max(1),
        total_h: (virt_y + vh).max(max_bottom).max(1),
    }
}

fn align_virtual_output_flush(layout: DesktopLayout) {
    // Coloca el monitor virtual pegado al borde derecho del principal (sin huecos) y fuerza el primer repintado.
    let out_pos = format!("output.Virtual-{VIRTUAL_MONITOR_NAME}.position");
    let _ = Command::new("kscreen-doctor")
        .arg(format!("{out_pos}.{},{}", layout.virt_x, layout.virt_y + 1))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    thread::sleep(Duration::from_millis(100));
    let _ = Command::new("kscreen-doctor")
        .arg(format!("{out_pos}.{},{}", layout.virt_x, layout.virt_y))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

struct VirtualMonitor {
    child: Child,
    pw_serial: u64,
}

impl VirtualMonitor {
    fn spawn_kde(width: u32, height: u32) -> Result<Self, String> {
        let rfb_port = TcpListener::bind("127.0.0.1:0")
            .and_then(|l| l.local_addr())
            .map(|a| a.port())
            .map_err(|e| format!("no se pudo reservar puerto efímero: {e}"))?;
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let password = format!("jmd{nonce}");
        let res = format!("{width}x{height}");

        // Fuerza modificador lineal (modifier=0) en krfb-virtualmonitor para evitar EGL_BAD_MATCH
        // con modificadores Intel 4-tiled al importar DMABuf en sistemas híbridos Intel+NVIDIA.
        let mut child = Command::new("krfb-virtualmonitor")
            .env("LIBGL_ALWAYS_SOFTWARE", "1")
            .args([
                "--resolution",
                &res,
                "--name",
                VIRTUAL_MONITOR_NAME,
                "--password",
                &password,
                "--port",
                &rfb_port.to_string(),
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("no se pudo lanzar krfb-virtualmonitor: {e}"))?;

        let target_media_name = format!("kwin-screencast-Virtual-{VIRTUAL_MONITOR_NAME}");
        let deadline = Instant::now() + Duration::from_secs(4);
        while Instant::now() < deadline {
            if let Ok(Some(status)) = child.try_wait() {
                return Err(format!("krfb-virtualmonitor terminó prematuramente: {status}"));
            }
            if let Some(serial) = find_kwin_pipewire_serial(&target_media_name) {
                return Ok(Self { child, pw_serial: serial });
            }
            thread::sleep(Duration::from_millis(100));
        }

        let _ = child.kill();
        let _ = child.wait();
        Err(format!(
            "no apareció el nodo PipeWire '{target_media_name}' tras 4 s; abortando sin abrir pipeline"
        ))
    }
}

impl Drop for VirtualMonitor {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn find_kwin_pipewire_serial(target_media_name: &str) -> Option<u64> {
    let output = Command::new("pw-dump").output().ok()?;
    if !output.status.success() {
        return None;
    }
    let objs: serde_json::Value = serde_json::from_slice(&output.stdout).ok()?;
    for obj in objs.as_array()? {
        if !obj.get("type")?.as_str()?.contains("Node") {
            continue;
        }
        let props = obj.get("info")?.get("props")?;
        let media_class = props.get("media.class").and_then(|v| v.as_str());
        let media_name = props.get("media.name").and_then(|v| v.as_str());
        if media_class == Some("Stream/Output/Video") && media_name == Some(target_media_name) {
            if let Some(s) = props.get("object.serial").and_then(|v| v.as_u64()) {
                return Some(s);
            }
            if let Some(s) = props
                .get("object.serial")
                .and_then(|v| v.as_str())
                .and_then(|s| s.parse::<u64>().ok())
            {
                return Some(s);
            }
        }
    }
    None
}

// --- Inyección de input táctil/puntero vía /dev/uinput ---

const UI_SET_EVBIT: u64 = 0x4004_5564;
const UI_SET_KEYBIT: u64 = 0x4004_5565;
const UI_SET_ABSBIT: u64 = 0x4004_5567;
const UI_SET_PROPBIT: u64 = 0x4004_556e;
const UI_DEV_SETUP: u64 = 0x405c_5503;
const UI_ABS_SETUP: u64 = 0x401c_5504;
const UI_DEV_CREATE: u64 = 0x5501;
const UI_DEV_DESTROY: u64 = 0x5502;

const EV_SYN: u16 = 0x00;
const EV_KEY: u16 = 0x01;
const EV_ABS: u16 = 0x03;
const SYN_REPORT: u16 = 0x00;
const BTN_LEFT: u16 = 0x110;
const ABS_X: u16 = 0x00;
const ABS_Y: u16 = 0x01;
const INPUT_PROP_POINTER: u64 = 0x00;

#[repr(C)]
struct UinputAbsSetup {
    code: u16,
    _pad: u16,
    value: i32,
    minimum: i32,
    maximum: i32,
    fuzz: i32,
    flat: i32,
    resolution: i32,
}

#[repr(C)]
struct UinputSetup {
    bustype: u16,
    vendor: u16,
    product: u16,
    version: u16,
    name: [u8; 80],
    ff_effects_max: u32,
}

#[repr(C)]
struct InputEvent {
    tv_sec: i64,
    tv_usec: i64,
    type_: u16,
    code: u16,
    value: i32,
}

struct UinputPointer {
    file: File,
    pressed: bool,
}

impl UinputPointer {
    fn new() -> Result<Self, String> {
        let file = OpenOptions::new()
            .write(true)
            .open("/dev/uinput")
            .map_err(|e| format!("no se pudo abrir /dev/uinput: {e}"))?;
        let fd = file.as_raw_fd();

        unsafe {
            if ioctl(fd, UI_SET_EVBIT, EV_SYN as u64) < 0
                || ioctl(fd, UI_SET_EVBIT, EV_KEY as u64) < 0
                || ioctl(fd, UI_SET_KEYBIT, BTN_LEFT as u64) < 0
                || ioctl(fd, UI_SET_EVBIT, EV_ABS as u64) < 0
                || ioctl(fd, UI_SET_ABSBIT, ABS_X as u64) < 0
                || ioctl(fd, UI_SET_ABSBIT, ABS_Y as u64) < 0
                || ioctl(fd, UI_SET_PROPBIT, INPUT_PROP_POINTER) < 0
            {
                return Err("fallo configurando bits de uinput".to_string());
            }

            for code in [ABS_X, ABS_Y] {
                let abs = UinputAbsSetup {
                    code,
                    _pad: 0,
                    value: 0,
                    minimum: 0,
                    maximum: 65535,
                    fuzz: 0,
                    flat: 0,
                    resolution: 0,
                };
                if ioctl(fd, UI_ABS_SETUP, &abs as *const UinputAbsSetup) < 0 {
                    return Err("fallo en UI_ABS_SETUP".to_string());
                }
            }

            let mut name = [0u8; 80];
            let label = b"jmultidisplay-pointer";
            name[..label.len()].copy_from_slice(label);
            let setup = UinputSetup {
                bustype: 0x03, // BUS_USB
                vendor: 0x1234,
                product: 0x5678,
                version: 1,
                name,
                ff_effects_max: 0,
            };
            if ioctl(fd, UI_DEV_SETUP, &setup as *const UinputSetup) < 0
                || ioctl(fd, UI_DEV_CREATE) < 0
            {
                return Err("fallo creando dispositivo uinput".to_string());
            }
        }

        Ok(Self { file, pressed: false })
    }

    fn emit(&mut self, type_: u16, code: u16, value: i32) {
        let ev = InputEvent {
            tv_sec: 0,
            tv_usec: 0,
            type_,
            code,
            value,
        };
        let bytes = unsafe {
            std::slice::from_raw_parts(&ev as *const InputEvent as *const u8, size_of::<InputEvent>())
        };
        let _ = self.file.write_all(bytes);
    }

    fn inject(&mut self, input: InputPayload, layout: DesktopLayout) {
        if input.pointer_id != 0 {
            return;
        }
        let gx = layout.virt_x as f64 + (input.x_norm.min(65535) as f64 / 65535.0) * layout.virt_w as f64;
        let gy = layout.virt_y as f64 + (input.y_norm.min(65535) as f64 / 65535.0) * layout.virt_h as f64;
        let ax = ((gx / layout.total_w.max(1) as f64) * 65535.0)
            .round()
            .clamp(0.0, 65535.0) as i32;
        let ay = ((gy / layout.total_h.max(1) as f64) * 65535.0)
            .round()
            .clamp(0.0, 65535.0) as i32;

        self.emit(EV_ABS, ABS_X, ax);
        self.emit(EV_ABS, ABS_Y, ay);
        match input.action {
            InputAction::Down => {
                self.emit(EV_KEY, BTN_LEFT, 1);
                self.pressed = true;
            }
            InputAction::Up => {
                self.emit(EV_KEY, BTN_LEFT, 0);
                self.pressed = false;
            }
            InputAction::Move => {}
        }
        self.emit(EV_SYN, SYN_REPORT, 0);
    }
}

impl Drop for UinputPointer {
    fn drop(&mut self) {
        if self.pressed {
            self.emit(EV_KEY, BTN_LEFT, 0);
            self.emit(EV_SYN, SYN_REPORT, 0);
        }
        unsafe {
            ioctl(self.file.as_raw_fd(), UI_DEV_DESTROY);
        }
    }
}

fn build_pipeline_desc(
    source: SourceMode,
    pw_serial: Option<u64>,
    plan: DisplayPlan,
    encoder: EncoderMode,
    bitrate_kbps: u32,
    keepalive_ms: u32,
) -> String {
    let source_desc = match source {
        SourceMode::Kde => {
            let serial = pw_serial.expect("pw_serial requerido en modo kde");
            let flip = if plan.config.rotation_deg == 90 {
                "glvideoflip method=counterclockwise ! "
            } else {
                ""
            };
            // Evita que WirePlumber haga fallback a la webcam si el nodo KWin desaparece.
            let base = format!(
                "pipewiresrc target-object={serial} keepalive-time={keepalive_ms} do-timestamp=true \
                 stream-properties=\"props,node.dont-fallback=(boolean)true,node.dont-reconnect=(boolean)true\" ! \
                 glupload ! {flip}"
            );
            match encoder {
                // NVENC acepta GLMemory RGBA directamente: zero-copy en GPU a 60 fps.
                EncoderMode::Nvenc => {
                    format!("{base}queue max-size-buffers=2 leaky=downstream")
                }
                EncoderMode::Openh264 => {
                    format!("{base}glcolorconvert ! gldownload ! video/x-raw,format=NV12 ! queue max-size-buffers=2 leaky=downstream")
                }
            }
        }
        SourceMode::Test => format!(
            "videotestsrc is-live=true pattern=ball ! \
             video/x-raw,width={},height={},framerate=60/1,format=NV12 ! \
             queue max-size-buffers=2 leaky=downstream",
            plan.config.width, plan.config.height
        ),
    };

    let enc_desc = match encoder {
        EncoderMode::Nvenc => format!(
            "nvh264enc tune=ultra-low-latency preset=p1 zerolatency=true \
             rc-mode=cbr bitrate={bitrate_kbps} gop-size=-1 bframes=0 repeat-sequence-header=true"
        ),
        EncoderMode::Openh264 => format!(
            "openh264enc usage-type=screen complexity=low rate-control=bitrate \
             bitrate={} gop-size=60 enable-frame-skip=false ! \
             video/x-h264,profile=constrained-baseline",
            u64::from(bitrate_kbps) * 1000
        ),
    };

    format!(
        "{source_desc} ! {enc_desc} ! \
         h264parse config-interval=-1 ! \
         video/x-h264,stream-format=byte-stream,alignment=au ! \
         appsink name=sink sync=false max-buffers=1 drop=true"
    )
}

fn write_frame(
    writer: &Mutex<TcpStream>,
    frame_type: FrameType,
    pts_us: u64,
    payload: &[u8],
) -> std::io::Result<()> {
    let header = FrameHeader {
        frame_type,
        payload_len: payload.len() as u32,
        pts_us,
    }
    .encode();
    let mut stream = writer.lock().unwrap();
    stream.write_all(&header)?;
    if !payload.is_empty() {
        stream.write_all(payload)?;
    }
    Ok(())
}

fn read_frame(stream: &mut TcpStream) -> std::io::Result<(FrameHeader, Vec<u8>)> {
    let mut hdr_buf = [0u8; HEADER_SIZE];
    stream.read_exact(&mut hdr_buf)?;
    let header = FrameHeader::decode(&hdr_buf)
        .map_err(|e| std::io::Error::new(ErrorKind::InvalidData, e.to_string()))?;
    let mut payload = vec![0u8; header.payload_len as usize];
    if !payload.is_empty() {
        stream.read_exact(&mut payload)?;
    }
    Ok((header, payload))
}

fn handle_client(mut reader: TcpStream, cfg: &CliArgs) -> Result<(), String> {
    let _ = reader.set_nodelay(true);
    let _ = reader.set_read_timeout(Some(Duration::from_secs(5)));

    let (hdr, payload) = read_frame(&mut reader).map_err(|e| format!("error leyendo HELLO: {e}"))?;
    if hdr.frame_type != FrameType::Hello {
        return Err(format!("primer mensaje inesperado: {:?}", hdr.frame_type));
    }
    let hello = HelloPayload::decode(&payload).map_err(|e| format!("HELLO inválido: {e}"))?;
    let (max_w, max_h, default_bitrate, keepalive_ms) = cfg.mode.params();
    let bitrate_kbps = cfg.bitrate_override.unwrap_or(default_bitrate);
    let plan = plan_display(hello, max_w, max_h);
    println!(
        "HELLO: {}x{} @ {:.2} Hz, {} dpi [modo={}] -> monitor {}x{}, stream {}x{} (rot={}°, {} kbps)",
        hello.width,
        hello.height,
        hello.refresh_mhz as f64 / 1000.0,
        hello.dpi,
        cfg.mode.as_str(),
        plan.virtual_width,
        plan.virtual_height,
        plan.config.width,
        plan.config.height,
        plan.config.rotation_deg,
        bitrate_kbps
    );

    let writer = Arc::new(Mutex::new(
        reader
            .try_clone()
            .map_err(|e| format!("error clonando socket: {e}"))?,
    ));

    let config_bytes = plan.config.encode();
    assert_eq!(config_bytes.len(), CONFIG_SIZE);
    write_frame(&writer, FrameType::Config, 0, &config_bytes)
        .map_err(|e| format!("error enviando CONFIG: {e}"))?;

    let _vmon = match cfg.source {
        SourceMode::Kde => {
            let vm = VirtualMonitor::spawn_kde(plan.virtual_width, plan.virtual_height)?;
            println!(
                "Monitor virtual KDE activo: Virtual-{VIRTUAL_MONITOR_NAME} ({}x{}, pw_serial={})",
                plan.virtual_width, plan.virtual_height, vm.pw_serial
            );
            Some(vm)
        }
        SourceMode::Test => None,
    };

    let layout = compute_target_layout(plan.virtual_width, plan.virtual_height);
    let mut pointer = match UinputPointer::new() {
        Ok(p) => {
            println!(
                "Input táctil activo (/dev/uinput) mapeado a {}x{}+{}+{} (escritorio {}x{})",
                layout.virt_w, layout.virt_h, layout.virt_x, layout.virt_y, layout.total_w, layout.total_h
            );
            Some(p)
        }
        Err(e) => {
            eprintln!("Aviso: input táctil deshabilitado ({e})");
            None
        }
    };

    let pw_serial = _vmon.as_ref().map(|v| v.pw_serial);
    let pipeline_desc =
        build_pipeline_desc(cfg.source, pw_serial, plan, cfg.encoder, bitrate_kbps, keepalive_ms);
    println!("Pipeline: {pipeline_desc}");

    let pipeline = gst::parse::launch(&pipeline_desc)
        .map_err(|e| format!("error parseando pipeline GStreamer: {e}"))?
        .downcast::<gst::Pipeline>()
        .map_err(|_| "el elemento raíz no es un GstPipeline".to_string())?;

    let sink = pipeline
        .by_name("sink")
        .ok_or("no se encontró appsink 'sink'")?
        .downcast::<gst_app::AppSink>()
        .map_err(|_| "'sink' no es un AppSink".to_string())?;

    let writer_cb = Arc::clone(&writer);
    let dead = Arc::new(AtomicBool::new(false));
    let dead_cb = Arc::clone(&dead);
    let stats = Arc::new(Mutex::new((0u64, 0u64, Instant::now())));
    let stats_cb = Arc::clone(&stats);

    sink.set_callbacks(
        gst_app::AppSinkCallbacks::builder()
            .new_sample(move |appsink| {
                if dead_cb.load(Ordering::Relaxed) || STOP.load(Ordering::Relaxed) {
                    return Err(gst::FlowError::Eos);
                }
                let sample = appsink.pull_sample().map_err(|_| gst::FlowError::Eos)?;
                let buffer = sample.buffer().ok_or(gst::FlowError::Error)?;
                let map = buffer.map_readable().map_err(|_| gst::FlowError::Error)?;
                let pts_us = buffer.pts().map(|t| t.useconds()).unwrap_or(0);

                if let Err(e) = write_frame(&writer_cb, FrameType::Video, pts_us, map.as_slice()) {
                    eprintln!("Error enviando VIDEO: {e}");
                    dead_cb.store(true, Ordering::Relaxed);
                    return Err(gst::FlowError::Eos);
                }

                let mut st = stats_cb.lock().unwrap();
                st.0 += 1;
                st.1 += (HEADER_SIZE + map.len()) as u64;
                let elapsed = st.2.elapsed().as_secs_f64();
                if elapsed >= 2.0 {
                    let fps = st.0 as f64 / elapsed;
                    let kbps = (st.1 as f64 * 8.0) / (elapsed * 1000.0);
                    println!("TX: {fps:.1} fps | {kbps:.0} kbps");
                    st.0 = 0;
                    st.1 = 0;
                    st.2 = Instant::now();
                }
                Ok(gst::FlowSuccess::Ok)
            })
            .build(),
    );

    pipeline
        .set_state(gst::State::Playing)
        .map_err(|e| format!("no se pudo iniciar el pipeline: {e}"))?;

    let force_kf = gst::event::CustomUpstream::new(gst::Structure::new_empty("GstForceKeyUnit"));
    let _ = sink.send_event(force_kf);

    if cfg.source == SourceMode::Kde {
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(250));
            align_virtual_output_flush(layout);
        });
    }

    let _ = reader.set_read_timeout(Some(Duration::from_millis(200)));
    let bus = pipeline.bus();

    while !STOP.load(Ordering::Relaxed) && !dead.load(Ordering::Relaxed) {
        if let Some(ref b) = bus {
            while let Some(msg) = b.pop() {
                if let gst::MessageView::Error(err) = msg.view() {
                    eprintln!("GStreamer ERROR: {} ({:?})", err.error(), err.debug());
                    dead.store(true, Ordering::Relaxed);
                }
            }
        }

        match read_frame(&mut reader) {
            Ok((h, p)) => match h.frame_type {
                FrameType::Ping => {
                    if let Err(e) = write_frame(&writer, FrameType::Pong, h.pts_us, &p) {
                        eprintln!("Error enviando PONG: {e}");
                        break;
                    }
                }
                FrameType::Input => {
                    if let (Some(ptr), Ok(ev)) = (pointer.as_mut(), InputPayload::decode(&p)) {
                        ptr.inject(ev, layout);
                    }
                }
                _ => {}
            },
            Err(e) if e.kind() == ErrorKind::WouldBlock || e.kind() == ErrorKind::TimedOut => {
                continue;
            }
            Err(_) => {
                println!("Cliente desconectado");
                break;
            }
        }
    }

    let _ = pipeline.set_state(gst::State::Null);
    Ok(())
}

fn main() {
    let cfg = match parse_args() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("Error: {e}");
            std::process::exit(1);
        }
    };

    install_signal_handlers();
    if let Err(e) = gst::init() {
        eprintln!("Error inicializando GStreamer: {e}");
        std::process::exit(1);
    }

    let addr = format!("{}:{}", cfg.host, cfg.port);
    let listener = match TcpListener::bind(&addr) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("No se pudo escuchar en {addr}: {e}");
            std::process::exit(1);
        }
    };
    let _ = listener.set_nonblocking(true);
    println!("Escuchando TCP en {addr} (modo={})", cfg.mode.as_str());

    while !STOP.load(Ordering::Relaxed) {
        match listener.accept() {
            Ok((stream, peer)) => {
                println!("Cliente conectado desde {peer}");
                if let Err(e) = handle_client(stream, &cfg) {
                    eprintln!("Sesión finalizada con error: {e}");
                }
            }
            Err(e) if e.kind() == ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(100));
            }
            Err(e) => {
                eprintln!("Error en accept(): {e}");
                thread::sleep(Duration::from_millis(200));
            }
        }
    }
    println!("Host detenido limpiamente");
}
