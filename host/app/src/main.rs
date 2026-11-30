#![cfg_attr(all(target_os = "windows", not(debug_assertions)), windows_subsystem = "windows")]

#[cfg(target_os = "linux")]
mod platform_linux;
#[cfg(target_os = "linux")]
use platform_linux as platform;

#[cfg(target_os = "windows")]
mod platform_windows;
#[cfg(target_os = "windows")]
use platform_windows as platform;

mod gui;
mod profiles;

use std::env;
use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app as gst_app;
use protocol::{
    CONFIG_SIZE, DisplayPlan, FrameHeader, FrameType, HEADER_SIZE, HelloPayload, InputPayload,
    plan_display,
};

pub use platform::{InputInjector, InputMode, VirtualDisplay};

static GLOBAL_STOP: AtomicBool = AtomicBool::new(false);

pub type StatusCallback = Arc<dyn Fn(&str, &str) + Send + Sync>;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SourceMode {
    Native,
    Test,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum OrientationLock {
    Auto,
    Landscape,
    Portrait,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum EncoderChoice {
    Auto,
    Nvenc,
    Vaapi,
    Qsv,
    Amf,
    Mf,
    Openh264,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ResolvedEncoder {
    pub factory: &'static str,
    pub kind: EncoderKind,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum EncoderKind {
    Nvenc,
    Vaapi,
    Qsv,
    Amf,
    Mf,
    Openh264,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PerfMode {
    Quality,
    Balanced,
    Performance,
}

impl PerfMode {
    pub fn params(self) -> (u32, u32, u32, u32) {
        // (max_enc_w, max_enc_h, default_bitrate_kbps, keepalive_ms)
        match self {
            Self::Quality => (1920, 1080, 20000, 16),
            Self::Balanced => (1600, 900, 12000, 16),
            Self::Performance => (1280, 720, 8000, 12),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Quality => "quality",
            Self::Balanced => "balanced",
            Self::Performance => "performance",
        }
    }
}

#[derive(Clone)]
pub struct HostConfig {
    pub host: String,
    pub port: u16,
    pub source: SourceMode,
    pub encoder: EncoderChoice,
    pub mode: PerfMode,
    pub orientation: OrientationLock,
    pub input_mode: InputMode,
    pub bitrate_override: Option<u32>,
}

impl Default for HostConfig {
    fn default() -> Self {
        Self {
            host: "127.0.0.1".to_string(),
            port: 27183,
            source: SourceMode::Native,
            encoder: EncoderChoice::Auto,
            mode: PerfMode::Quality,
            orientation: OrientationLock::Auto,
            input_mode: InputMode::Touch,
            bitrate_override: None,
        }
    }
}

struct ParsedArgs {
    cfg: HostConfig,
    force_cli: bool,
}

fn parse_args() -> Result<ParsedArgs, String> {
    let mut cfg = HostConfig::default();
    let mut force_cli = false;
    let mut args = env::args().skip(1);
    while let Some(flag) = args.next() {
        let next = |args: &mut dyn Iterator<Item = String>, name: &str| -> Result<String, String> {
            args.next().ok_or_else(|| format!("falta valor para {name}"))
        };
        match flag.as_str() {
            "--cli" => force_cli = true,
            "--host" => {
                cfg.host = next(&mut args, "--host")?;
                force_cli = true;
            }
            "--port" => {
                cfg.port = next(&mut args, "--port")?
                    .parse()
                    .map_err(|_| "puerto inválido".to_string())?;
            }
            "--bitrate" => {
                let kbps: u32 = next(&mut args, "--bitrate")?
                    .parse()
                    .map_err(|_| "bitrate inválido".to_string())?;
                if !(500..=100_000).contains(&kbps) {
                    return Err("bitrate fuera de rango (usa 500..=100000 kbps)".to_string());
                }
                cfg.bitrate_override = Some(kbps);
            }
            "--mode" => {
                force_cli = true;
                match next(&mut args, "--mode")?.as_str() {
                    "quality" => cfg.mode = PerfMode::Quality,
                    "balanced" => cfg.mode = PerfMode::Balanced,
                    "performance" => cfg.mode = PerfMode::Performance,
                    other => {
                        return Err(format!(
                            "modo desconocido: {other} (usa quality|balanced|performance)"
                        ));
                    }
                }
            }
            "--orientation" => match next(&mut args, "--orientation")?.as_str() {
                "auto" => cfg.orientation = OrientationLock::Auto,
                "landscape" => cfg.orientation = OrientationLock::Landscape,
                "portrait" => cfg.orientation = OrientationLock::Portrait,
                other => return Err(format!("orientación desconocida: {other}")),
            },
            "--input" => {
                force_cli = true;
                match next(&mut args, "--input")?.as_str() {
                    "touch" => cfg.input_mode = InputMode::Touch,
                    "pointer" => cfg.input_mode = InputMode::Pointer,
                    other => return Err(format!("input desconocido: {other} (usa touch|pointer)")),
                }
            }
            "--source" => {
                force_cli = true;
                match next(&mut args, "--source")?.as_str() {
                    "kde" | "native" => cfg.source = SourceMode::Native,
                    "test" => cfg.source = SourceMode::Test,
                    other => return Err(format!("source desconocido: {other}")),
                }
            }
            "--encoder" => {
                force_cli = true;
                match next(&mut args, "--encoder")?.as_str() {
                    "auto" => cfg.encoder = EncoderChoice::Auto,
                    "nvenc" => cfg.encoder = EncoderChoice::Nvenc,
                    "vaapi" => cfg.encoder = EncoderChoice::Vaapi,
                    "qsv" => cfg.encoder = EncoderChoice::Qsv,
                    "amf" => cfg.encoder = EncoderChoice::Amf,
                    "mf" => cfg.encoder = EncoderChoice::Mf,
                    "openh264" => cfg.encoder = EncoderChoice::Openh264,
                    other => return Err(format!("encoder desconocido: {other}")),
                }
            }
            "-h" | "--help" => {
                println!(
                    "Uso: jmultidisplay-host [--cli] [--mode quality|balanced|performance] [--orientation auto|landscape|portrait] [--input touch|pointer] [--encoder auto|nvenc|vaapi|qsv|amf|mf|openh264] [--bitrate <kbps>] [--source native|test] [--host 127.0.0.1] [--port 27183]"
                );
                std::process::exit(0);
            }
            other => return Err(format!("argumento desconocido: {other}")),
        }
    }
    Ok(ParsedArgs { cfg, force_cli })
}

pub fn resolve_encoder(choice: EncoderChoice) -> Result<ResolvedEncoder, String> {
    let candidates: &[(&str, EncoderKind)] = match choice {
        EncoderChoice::Auto => &[
            ("nvh264enc", EncoderKind::Nvenc),
            ("vah264enc", EncoderKind::Vaapi),
            ("vaapih264enc", EncoderKind::Vaapi),
            ("qsvh264enc", EncoderKind::Qsv),
            ("amfh264enc", EncoderKind::Amf),
            ("mfh264enc", EncoderKind::Mf),
            ("openh264enc", EncoderKind::Openh264),
        ],
        EncoderChoice::Nvenc => &[("nvh264enc", EncoderKind::Nvenc)],
        EncoderChoice::Vaapi => &[("vah264enc", EncoderKind::Vaapi), ("vaapih264enc", EncoderKind::Vaapi)],
        EncoderChoice::Qsv => &[("qsvh264enc", EncoderKind::Qsv)],
        EncoderChoice::Amf => &[("amfh264enc", EncoderKind::Amf)],
        EncoderChoice::Mf => &[("mfh264enc", EncoderKind::Mf)],
        EncoderChoice::Openh264 => &[("openh264enc", EncoderKind::Openh264)],
    };

    for &(factory, kind) in candidates {
        if gst::ElementFactory::find(factory).is_some() {
            return Ok(ResolvedEncoder { factory, kind });
        }
    }
    Err("no hay ningún codificador H.264 disponible en GStreamer".to_string())
}

fn apply_orientation_lock(mut hello: HelloPayload, lock: OrientationLock) -> HelloPayload {
    match lock {
        OrientationLock::Auto => hello,
        OrientationLock::Landscape => {
            if hello.width < hello.height {
                std::mem::swap(&mut hello.width, &mut hello.height);
            }
            hello
        }
        OrientationLock::Portrait => {
            if hello.width > hello.height {
                std::mem::swap(&mut hello.width, &mut hello.height);
            }
            hello
        }
    }
}

fn build_pipeline_desc(
    source: SourceMode,
    vmon: Option<&VirtualDisplay>,
    plan: DisplayPlan,
    enc: ResolvedEncoder,
    bitrate_kbps: u32,
    keepalive_ms: u32,
) -> String {
    let rotate_90 = plan.config.rotation_deg == 90;
    let download_fmt = match enc.kind {
        EncoderKind::Nvenc => None,
        EncoderKind::Openh264 => Some("I420"),
        _ => Some("NV12"),
    };

    let source_desc = match source {
        SourceMode::Native => vmon
            .expect("VirtualDisplay requerido en modo native")
            .capture_source_desc(
                keepalive_ms,
                download_fmt,
                rotate_90,
                plan.config.width,
                plan.config.height,
            ),
        SourceMode::Test => {
            let fmt = download_fmt.unwrap_or("NV12");
            format!(
                "videotestsrc is-live=true pattern=ball ! \
                 video/x-raw,width={},height={},framerate=60/1,format={fmt} ! \
                 queue max-size-buffers=2 leaky=downstream",
                plan.config.width, plan.config.height
            )
        }
    };

    let enc_desc = match enc.kind {
        EncoderKind::Nvenc => format!(
            "{} tune=ultra-low-latency preset=p1 zerolatency=true \
             rc-mode=cbr bitrate={bitrate_kbps} gop-size=-1 bframes=0 repeat-sequence-header=true",
            enc.factory
        ),
        EncoderKind::Vaapi => format!(
            "{} rate-control=cbr bitrate={bitrate_kbps} key-int-max=60 b-frames=0",
            enc.factory
        ),
        EncoderKind::Qsv => format!(
            "{} rate-control=cbr bitrate={bitrate_kbps} gop-size=60 b-frames=0 low-latency=true",
            enc.factory
        ),
        EncoderKind::Amf => format!(
            "{} rate-control=cbr bitrate={} usage=ultra-low-latency gop-size=60 b-frames=0",
            enc.factory,
            u64::from(bitrate_kbps) * 1000
        ),
        EncoderKind::Mf => format!(
            "{} bitrate={bitrate_kbps} low-latency=true gop-size=60 bframes=0",
            enc.factory
        ),
        EncoderKind::Openh264 => format!(
            "{} usage-type=screen complexity=low rate-control=bitrate \
             bitrate={} gop-size=60 enable-frame-skip=false ! \
             video/x-h264,profile=constrained-baseline",
            enc.factory,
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

const MAX_CLIENT_PAYLOAD: u32 = 64 * 1024;
const VMON_GRACE_PERIOD: Duration = Duration::from_secs(5);

fn read_frame(stream: &mut TcpStream) -> std::io::Result<(FrameHeader, Vec<u8>)> {
    let mut hdr_buf = [0u8; HEADER_SIZE];
    stream.read_exact(&mut hdr_buf)?;
    let header = FrameHeader::decode(&hdr_buf)
        .map_err(|e| std::io::Error::new(ErrorKind::InvalidData, e.to_string()))?;
    if header.payload_len > MAX_CLIENT_PAYLOAD {
        return Err(std::io::Error::new(
            ErrorKind::InvalidData,
            format!("payload demasiado grande: {} bytes", header.payload_len),
        ));
    }
    let mut payload = vec![0u8; header.payload_len as usize];
    if !payload.is_empty() {
        stream.read_exact(&mut payload)?;
    }
    Ok((header, payload))
}

fn is_stopped(session_stop: &AtomicBool) -> bool {
    GLOBAL_STOP.load(Ordering::Relaxed) || session_stop.load(Ordering::Relaxed)
}

fn handle_client(
    mut reader: TcpStream,
    cfg: &HostConfig,
    enc: ResolvedEncoder,
    session_stop: &Arc<AtomicBool>,
    on_status: &StatusCallback,
    cached_vmon: &mut Option<(VirtualDisplay, Instant)>,
) -> Result<(), String> {
    // En Windows los sockets aceptados de un listener no-bloqueante heredan non-blocking.
    let _ = reader.set_nonblocking(false);
    let _ = reader.set_nodelay(true);
    let _ = reader.set_read_timeout(Some(Duration::from_secs(5)));

    let (hdr, payload) = read_frame(&mut reader).map_err(|e| format!("error leyendo HELLO: {e}"))?;
    if hdr.frame_type != FrameType::Hello {
        return Err(format!("primer mensaje inesperado: {:?}", hdr.frame_type));
    }
    let raw_hello = HelloPayload::decode(&payload).map_err(|e| format!("HELLO inválido: {e}"))?;
    let hello = apply_orientation_lock(raw_hello, cfg.orientation);
    let (max_w, max_h, default_bitrate, keepalive_ms) = cfg.mode.params();
    let bitrate_kbps = cfg.bitrate_override.unwrap_or(default_bitrate);
    let plan = plan_display(hello, max_w, max_h);

    let msg = format!(
        "Transmitiendo {}x{} ({}) · {}",
        plan.virtual_width,
        plan.virtual_height,
        if plan.config.rotation_deg == 90 { "vertical" } else { "horizontal" },
        enc.factory
    );
    let codec_cap = if hello.max_codec_w > 0 && hello.max_codec_h > 0 {
        format!(", dec_max={}x{}", hello.max_codec_w, hello.max_codec_h)
    } else {
        String::new()
    };
    println!(
        "HELLO: {}x{} @ {:.2} Hz, {} dpi{codec_cap} [modo={}, enc={}] -> monitor {}x{}, stream {}x{} (rot={}°, {} kbps)",
        hello.width,
        hello.height,
        hello.refresh_mhz as f64 / 1000.0,
        hello.dpi,
        cfg.mode.as_str(),
        enc.factory,
        plan.virtual_width,
        plan.virtual_height,
        plan.config.width,
        plan.config.height,
        plan.config.rotation_deg,
        bitrate_kbps
    );
    on_status(&msg, "Conectando monitor virtual...");

    let writer = Arc::new(Mutex::new(
        reader
            .try_clone()
            .map_err(|e| format!("error clonando socket: {e}"))?,
    ));

    let config_bytes = plan.config.encode();
    assert_eq!(config_bytes.len(), CONFIG_SIZE);
    write_frame(&writer, FrameType::Config, 0, &config_bytes)
        .map_err(|e| format!("error enviando CONFIG: {e}"))?;

    let mut vmon = match cfg.source {
        SourceMode::Native => {
            let reused = cached_vmon
                .take()
                .map(|(vm, _)| vm)
                .filter(|vm| vm.size() == (plan.virtual_width, plan.virtual_height))
                .and_then(|mut vm| vm.is_alive().then_some(vm));
            let vm = match reused {
                Some(vm) => {
                    println!(
                        "Reutilizando monitor virtual activo: {}x{} (pw_serial={})",
                        plan.virtual_width,
                        plan.virtual_height,
                        vm.pw_serial(),
                    );
                    vm
                }
                None => {
                    let vm = VirtualDisplay::spawn(plan.virtual_width, plan.virtual_height)?;
                    println!(
                        "Monitor virtual activo: {}x{} (pw_serial={}, pos={}+{})",
                        plan.virtual_width,
                        plan.virtual_height,
                        vm.pw_serial(),
                        vm.layout.virt_x,
                        vm.layout.virt_y
                    );
                    vm
                }
            };
            Some(vm)
        }
        SourceMode::Test => {
            *cached_vmon = None;
            None
        }
    };

    let layout = vmon
        .as_ref()
        .map(|v| v.layout)
        .unwrap_or(platform::DesktopLayout {
            virt_x: 1920,
            virt_y: 0,
            virt_w: plan.virtual_width as i32,
            virt_h: plan.virtual_height as i32,
            total_w: 1920 + plan.virtual_width as i32,
            total_h: plan.virtual_height as i32,
        });

    let output_name = vmon
        .as_ref()
        .map(|v| v.output_name())
        .unwrap_or("Virtual-jmultidisplay");
    let mut injector = match InputInjector::create(cfg.input_mode, layout, output_name) {
        Ok((inj, desc)) => {
            println!("Input activo: {desc}");
            Some(inj)
        }
        Err(e) => {
            eprintln!("Aviso: input deshabilitado ({e})");
            None
        }
    };

    let pipeline_desc =
        build_pipeline_desc(cfg.source, vmon.as_ref(), plan, enc, bitrate_kbps, keepalive_ms);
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
    let stop_cb = Arc::clone(session_stop);
    let status_cb = Arc::clone(on_status);
    let msg_cb = msg.clone();
    let stats = Arc::new(Mutex::new((0u64, 0u64, Instant::now())));
    let stats_cb = Arc::clone(&stats);

    sink.set_callbacks(
        gst_app::AppSinkCallbacks::builder()
            .new_sample(move |appsink| {
                if dead_cb.load(Ordering::Relaxed) || is_stopped(&stop_cb) {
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
                    let tel = format!("{fps:.1} fps | {kbps:.0} kbps");
                    println!("TX: {tel}");
                    status_cb(&msg_cb, &tel);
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

    if let Some(ref vm) = vmon {
        vm.align_and_wake();
    }

    let _ = reader.set_read_timeout(Some(Duration::from_millis(200)));
    let bus = pipeline.bus();

    while !is_stopped(session_stop) && !dead.load(Ordering::Relaxed) {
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
                    if let (Some(inj), Ok(ev)) = (injector.as_mut(), InputPayload::decode(&p)) {
                        inj.inject(ev);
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

    // Cierra el socket antes de bajar GStreamer para desbloquear cualquier write_all en new_sample.
    let _ = reader.shutdown(std::net::Shutdown::Both);
    let _ = pipeline.set_state(gst::State::Null);

    // Mantiene el monitor virtual vivo unos segundos para reconexiones breves sin perder ventanas.
    if !is_stopped(session_stop) {
        if let Some(mut vm) = vmon.take() {
            if vm.is_alive() {
                *cached_vmon = Some((vm, Instant::now()));
            }
        }
    }
    Ok(())
}

pub fn run_server(
    cfg: HostConfig,
    session_stop: Arc<AtomicBool>,
    on_status: StatusCallback,
) -> Result<(), String> {
    let enc = resolve_encoder(cfg.encoder)?;
    let addr = format!("{}:{}", cfg.host, cfg.port);
    let listener = TcpListener::bind(&addr).map_err(|e| format!("No se pudo escuchar en {addr}: {e}"))?;
    if let Ok(local) = listener.local_addr() {
        if !local.ip().is_loopback() {
            eprintln!(
                "ADVERTENCIA DE SEGURIDAD: escuchando en interfaz no-loopback ({local}) sin TLS ni autenticación."
            );
        }
    }
    let _ = listener.set_nonblocking(true);
    let wait_msg = format!("Esperando dispositivo en {addr} ({})", enc.factory);
    println!("Escuchando TCP en {addr} (modo={}, encoder={})", cfg.mode.as_str(), enc.factory);
    on_status(&wait_msg, "0.0 fps | 0 kbps");

    let mut cached_vmon: Option<(VirtualDisplay, Instant)> = None;

    while !is_stopped(&session_stop) {
        match listener.accept() {
            Ok((stream, peer)) => {
                println!("Cliente conectado desde {peer}");
                if let Err(e) =
                    handle_client(stream, &cfg, enc, &session_stop, &on_status, &mut cached_vmon)
                {
                    eprintln!("Sesión finalizada con error: {e}");
                    on_status(&format!("Error de sesión: {e}"), "0.0 fps | 0 kbps");
                } else if !is_stopped(&session_stop) {
                    on_status(&wait_msg, "0.0 fps | 0 kbps");
                }
            }
            Err(e) if e.kind() == ErrorKind::WouldBlock => {
                if let Some((_, idle_since)) = &cached_vmon {
                    if idle_since.elapsed() >= VMON_GRACE_PERIOD {
                        cached_vmon = None;
                        println!("Monitor virtual liberado tras inactividad");
                    }
                }
                thread::sleep(Duration::from_millis(100));
            }
            Err(e) => {
                eprintln!("Error en accept(): {e}");
                thread::sleep(Duration::from_millis(200));
            }
        }
    }
    drop(cached_vmon);
    on_status("Detenido", "0.0 fps | 0 kbps");
    println!("Host detenido limpiamente");
    Ok(())
}

fn has_gui_session() -> bool {
    #[cfg(target_os = "windows")]
    {
        true
    }
    #[cfg(not(target_os = "windows"))]
    {
        env::var_os("WAYLAND_DISPLAY").is_some() || env::var_os("DISPLAY").is_some()
    }
}

fn main() {
    let parsed = match parse_args() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("Error: {e}");
            std::process::exit(1);
        }
    };

    platform::install_signal_handlers(&GLOBAL_STOP);
    if let Err(e) = gst::init() {
        eprintln!("Error inicializando GStreamer: {e}");
        std::process::exit(1);
    }

    if !parsed.force_cli && has_gui_session() {
        if let Err(e) = gui::run_gui(parsed.cfg, &GLOBAL_STOP) {
            eprintln!("Error en interfaz gráfica: {e}");
            std::process::exit(1);
        }
    } else {
        let stop = Arc::new(AtomicBool::new(false));
        let noop: StatusCallback = Arc::new(|_, _| {});
        if let Err(e) = run_server(parsed.cfg, stop, noop) {
            eprintln!("Error: {e}");
            std::process::exit(1);
        }
    }
}
