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
mod wifi;

use std::env;
use std::io::ErrorKind;
use std::net::{IpAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app as gst_app;
use protocol::{
    AdaptiveBitrateController, CODEC_FLAG_HEVC, CONFIG_SIZE, CONFIG_V2_SIZE, DisplayPlan,
    FeedbackPayload, FrameType, HelloPayload, InputPayload, VideoCodec, plan_display,
};
use wifi::{PinRateLimiter, TransportReader, TransportWriter, UdpVideoSender};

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

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DisplayPosition {
    Right,
    Left,
    Top,
    Bottom,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CodecChoice {
    Auto,
    H264,
    Hevc,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ResolvedEncoder {
    pub factory: &'static str,
    pub kind: EncoderKind,
    pub codec: VideoCodec,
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
    pub codec: CodecChoice,
    pub mode: PerfMode,
    pub orientation: OrientationLock,
    pub position: DisplayPosition,
    pub input_mode: InputMode,
    pub bitrate_override: Option<u32>,
    pub wifi_mode: bool,
    pub pairing_pin: Option<String>,
}

impl Default for HostConfig {
    fn default() -> Self {
        Self {
            host: "127.0.0.1".to_string(),
            port: 27183,
            source: SourceMode::Native,
            encoder: EncoderChoice::Auto,
            codec: CodecChoice::Auto,
            mode: PerfMode::Quality,
            orientation: OrientationLock::Auto,
            position: DisplayPosition::Right,
            input_mode: InputMode::Touch,
            bitrate_override: None,
            wifi_mode: false,
            pairing_pin: None,
        }
    }
}

#[cfg(target_os = "windows")]
enum VddAction {
    Install(std::path::PathBuf),
    Uninstall,
}

struct ParsedArgs {
    cfg: HostConfig,
    force_cli: bool,
    start_minimized: bool,
    #[cfg(target_os = "windows")]
    vdd_action: Option<VddAction>,
}

fn parse_args() -> Result<ParsedArgs, String> {
    parse_args_from(env::args().skip(1))
}

fn parse_args_from<I: IntoIterator<Item = String>>(iter: I) -> Result<ParsedArgs, String> {
    let mut cfg = HostConfig::default();
    let mut force_cli = false;
    let mut start_minimized = false;
    #[cfg(target_os = "windows")]
    let mut vdd_action: Option<VddAction> = None;
    let mut args = iter.into_iter();
    while let Some(flag) = args.next() {
        let next = |args: &mut dyn Iterator<Item = String>, name: &str| -> Result<String, String> {
            args.next().ok_or_else(|| format!("falta valor para {name}"))
        };
        match flag.as_str() {
            "--cli" => force_cli = true,
            "--gui" => force_cli = false,
            "--minimized" => {
                force_cli = false;
                start_minimized = true;
            }
            #[cfg(target_os = "windows")]
            "--install-vdd" => {
                let p = next(&mut args, "--install-vdd")?;
                vdd_action = Some(VddAction::Install(std::path::PathBuf::from(p)));
            }
            #[cfg(target_os = "windows")]
            "--uninstall-vdd" => {
                vdd_action = Some(VddAction::Uninstall);
            }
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
            "--codec" => {
                force_cli = true;
                match next(&mut args, "--codec")?.as_str() {
                    "auto" => cfg.codec = CodecChoice::Auto,
                    "h264" => cfg.codec = CodecChoice::H264,
                    "hevc" | "h265" => cfg.codec = CodecChoice::Hevc,
                    other => return Err(format!("códec desconocido: {other} (usa auto|h264|hevc)")),
                }
            }
            "--position" => {
                force_cli = true;
                match next(&mut args, "--position")?.as_str() {
                    "right" => cfg.position = DisplayPosition::Right,
                    "left" => cfg.position = DisplayPosition::Left,
                    "top" => cfg.position = DisplayPosition::Top,
                    "bottom" => cfg.position = DisplayPosition::Bottom,
                    other => {
                        return Err(format!(
                            "posición desconocida: {other} (usa right|left|top|bottom)"
                        ));
                    }
                }
            }
            "--wifi" => {
                cfg.wifi_mode = true;
                cfg.host = "0.0.0.0".to_string();
                force_cli = true;
            }
            "--pin" => {
                let pin = next(&mut args, "--pin")?;
                if !(4..=12).contains(&pin.len()) || !pin.bytes().all(|b| b.is_ascii_digit()) {
                    return Err("PIN inválido (usa 4..=12 dígitos)".to_string());
                }
                cfg.pairing_pin = Some(pin);
            }
            "-h" | "--help" => {
                println!(
                    "Uso: jmultidisplay-host [--gui] [--cli] [--wifi] [--pin <dígitos>] [--mode quality|balanced|performance] [--orientation auto|landscape|portrait] [--position right|left|top|bottom] [--input touch|pointer] [--encoder auto|nvenc|vaapi|qsv|amf|mf|openh264] [--codec auto|h264|hevc] [--bitrate <kbps>] [--source native|test] [--host 127.0.0.1] [--port 27183]"
                );
                std::process::exit(0);
            }
            other => return Err(format!("argumento desconocido: {other}")),
        }
    }
    Ok(ParsedArgs {
        cfg,
        force_cli,
        start_minimized,
        #[cfg(target_os = "windows")]
        vdd_action,
    })
}

pub fn resolve_encoder_for_codec(
    choice: EncoderChoice,
    codec: VideoCodec,
) -> Result<ResolvedEncoder, String> {
    let candidates: &[(&str, EncoderKind)] = match (codec, choice) {
        (VideoCodec::H264, EncoderChoice::Auto) => &[
            ("nvh264enc", EncoderKind::Nvenc),
            ("vah264enc", EncoderKind::Vaapi),
            ("vaapih264enc", EncoderKind::Vaapi),
            ("qsvh264enc", EncoderKind::Qsv),
            ("amfh264enc", EncoderKind::Amf),
            ("mfh264enc", EncoderKind::Mf),
            ("openh264enc", EncoderKind::Openh264),
        ],
        (VideoCodec::H264, EncoderChoice::Nvenc) => &[("nvh264enc", EncoderKind::Nvenc)],
        (VideoCodec::H264, EncoderChoice::Vaapi) => &[
            ("vah264enc", EncoderKind::Vaapi),
            ("vaapih264enc", EncoderKind::Vaapi),
        ],
        (VideoCodec::H264, EncoderChoice::Qsv) => &[("qsvh264enc", EncoderKind::Qsv)],
        (VideoCodec::H264, EncoderChoice::Amf) => &[("amfh264enc", EncoderKind::Amf)],
        (VideoCodec::H264, EncoderChoice::Mf) => &[("mfh264enc", EncoderKind::Mf)],
        (VideoCodec::H264, EncoderChoice::Openh264) => &[("openh264enc", EncoderKind::Openh264)],
        (VideoCodec::Hevc, EncoderChoice::Auto) => &[
            ("nvh265enc", EncoderKind::Nvenc),
            ("vah265enc", EncoderKind::Vaapi),
            ("vaapih265enc", EncoderKind::Vaapi),
            ("qsvh265enc", EncoderKind::Qsv),
            ("amfh265enc", EncoderKind::Amf),
            ("mfh265enc", EncoderKind::Mf),
        ],
        (VideoCodec::Hevc, EncoderChoice::Nvenc) => &[("nvh265enc", EncoderKind::Nvenc)],
        (VideoCodec::Hevc, EncoderChoice::Vaapi) => &[
            ("vah265enc", EncoderKind::Vaapi),
            ("vaapih265enc", EncoderKind::Vaapi),
        ],
        (VideoCodec::Hevc, EncoderChoice::Qsv) => &[("qsvh265enc", EncoderKind::Qsv)],
        (VideoCodec::Hevc, EncoderChoice::Amf) => &[("amfh265enc", EncoderKind::Amf)],
        (VideoCodec::Hevc, EncoderChoice::Mf) => &[("mfh265enc", EncoderKind::Mf)],
        (VideoCodec::Hevc, EncoderChoice::Openh264) => &[],
    };

    for &(factory, kind) in candidates {
        if gst::ElementFactory::find(factory).is_some() {
            return Ok(ResolvedEncoder {
                factory,
                kind,
                codec,
            });
        }
    }
    Err(format!(
        "no hay ningún codificador {:?} disponible en GStreamer",
        codec
    ))
}

fn negotiate_encoder_with<F>(
    codec_choice: CodecChoice,
    enc_choice: EncoderChoice,
    hello: HelloPayload,
    mut resolver: F,
) -> Result<ResolvedEncoder, String>
where
    F: FnMut(EncoderChoice, VideoCodec) -> Result<ResolvedEncoder, String>,
{
    let client_hevc = (hello.codec_flags & CODEC_FLAG_HEVC) != 0;
    if client_hevc && matches!(codec_choice, CodecChoice::Auto | CodecChoice::Hevc)
        && let Ok(enc) = resolver(enc_choice, VideoCodec::Hevc) {
            return Ok(enc);
        }
    resolver(enc_choice, VideoCodec::H264)
}

fn negotiate_encoder(cfg: &HostConfig, hello: HelloPayload) -> Result<ResolvedEncoder, String> {
    negotiate_encoder_with(cfg.codec, cfg.encoder, hello, resolve_encoder_for_codec)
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
    wifi_mode: bool,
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
        EncoderKind::Nvenc => {
            let vbv_opt = if wifi_mode {
                format!(" vbv-buffer-size={}", (bitrate_kbps / 4).max(1000))
            } else {
                String::new()
            };
            format!(
                "{} name=enc tune=ultra-low-latency preset=p3 zerolatency=true \
                 rc-mode=cbr bitrate={bitrate_kbps}{vbv_opt} gop-size=-1 bframes=0 repeat-sequence-header=true",
                enc.factory
            )
        }
        EncoderKind::Vaapi => format!(
            "{} name=enc rate-control=cbr bitrate={bitrate_kbps} key-int-max=60 b-frames=0",
            enc.factory
        ),
        EncoderKind::Qsv => format!(
            "{} name=enc rate-control=cbr bitrate={bitrate_kbps} gop-size=60 b-frames=0 low-latency=true",
            enc.factory
        ),
        EncoderKind::Amf => format!(
            "{} name=enc rate-control=cbr bitrate={} usage=ultra-low-latency gop-size=60 b-frames=0",
            enc.factory,
            u64::from(bitrate_kbps) * 1000
        ),
        EncoderKind::Mf => format!(
            "{} name=enc bitrate={bitrate_kbps} low-latency=true gop-size=60 bframes=0",
            enc.factory
        ),
        EncoderKind::Openh264 => {
            let threads = std::thread::available_parallelism()
                .map(|n| n.get().clamp(1, 4))
                .unwrap_or(2);
            format!(
                "{} name=enc usage-type=screen complexity=low rate-control=bitrate \
                 bitrate={} gop-size=60 enable-frame-skip=false \
                 multi-thread={threads} slice-mode=auto ! \
                 video/x-h264,profile=constrained-baseline",
                enc.factory,
                u64::from(bitrate_kbps) * 1000
            )
        }
    };

    let parser_caps = match enc.codec {
        VideoCodec::H264 => {
            "h264parse config-interval=-1 ! video/x-h264,stream-format=byte-stream,alignment=au"
        }
        VideoCodec::Hevc => {
            "h265parse config-interval=-1 ! video/x-h265,stream-format=byte-stream,alignment=au"
        }
    };

    format!(
        "{source_desc} ! {enc_desc} ! {parser_caps} ! \
         appsink name=sink sync=false max-buffers=4 drop=false"
    )
}

fn apply_encoder_bitrate(enc_elem: &gst::Element, kind: EncoderKind, kbps: u32) {
    let val: u64 = match kind {
        EncoderKind::Amf | EncoderKind::Openh264 => u64::from(kbps) * 1000,
        _ => u64::from(kbps),
    };
    enc_elem.set_property_from_str("bitrate", &val.to_string());
    if kind == EncoderKind::Nvenc {
        enc_elem.set_property_from_str("vbv-buffer-size", &(kbps / 4).max(1000).to_string());
    }
}

const VMON_GRACE_PERIOD: Duration = Duration::from_secs(5);
const MAX_CONCURRENT_CLIENTS: usize = 8;

fn is_stopped(session_stop: &AtomicBool) -> bool {
    GLOBAL_STOP.load(Ordering::Relaxed) || session_stop.load(Ordering::Relaxed)
}

#[derive(Default)]
struct ServerPool {
    cached_vmon: Option<(VirtualDisplay, Instant)>,
    active_outputs: Vec<String>,
    active_count: usize,
}

struct ActiveSlot {
    pool: Arc<Mutex<ServerPool>>,
    output_name: Option<String>,
}

impl Drop for ActiveSlot {
    fn drop(&mut self) {
        let mut p = self.pool.lock().unwrap_or_else(|e| e.into_inner());
        p.active_count = p.active_count.saturating_sub(1);
        if let Some(ref out) = self.output_name {
            p.active_outputs.retain(|o| o != out);
        }
    }
}

fn acquire_virtual_display(
    pool: &Arc<Mutex<ServerPool>>,
    slot: &mut ActiveSlot,
    width: u32,
    height: u32,
    pos: DisplayPosition,
) -> Result<VirtualDisplay, String> {
    let (cached, exclude, single_client) = {
        let mut p = pool.lock().unwrap_or_else(|e| e.into_inner());
        let single = p.active_count <= 1;
        let cached = if single { p.cached_vmon.take() } else { None };
        let exclude = p.active_outputs.clone();
        (cached, exclude, single)
    };

    if single_client
        && let Some((mut vm, _)) = cached
            && vm.is_alive() {
                if vm.size() == (width, height) && vm.position() == pos {
                    println!(
                        "Reutilizando monitor virtual activo: {}x{} (pw_serial={})",
                        width,
                        height,
                        vm.pw_serial(),
                    );
                    let name = vm.output_name().to_string();
                    slot.output_name = Some(name.clone());
                    pool.lock().unwrap_or_else(|e| e.into_inner()).active_outputs.push(name);
                    return Ok(vm);
                }
                if vm.reconfigure(width, height, pos).is_ok() {
                    println!(
                        "Rotación/reconfiguración en caliente sin recrear monitor: {}x{} (pos={}+{})",
                        width,
                        height,
                        vm.layout.virt_x,
                        vm.layout.virt_y,
                    );
                    let name = vm.output_name().to_string();
                    slot.output_name = Some(name.clone());
                    pool.lock().unwrap_or_else(|e| e.into_inner()).active_outputs.push(name);
                    return Ok(vm);
                }
            }

    let vm = VirtualDisplay::spawn(width, height, pos, &exclude)?;
    println!(
        "Monitor virtual activo: {}x{} ({}, pw_serial={}, pos={}+{})",
        width,
        height,
        vm.output_name(),
        vm.pw_serial(),
        vm.layout.virt_x,
        vm.layout.virt_y
    );
    let name = vm.output_name().to_string();
    slot.output_name = Some(name.clone());
    pool.lock().unwrap_or_else(|e| e.into_inner()).active_outputs.push(name);
    Ok(vm)
}

type WifiAuthCtx = (Arc<rustls::ServerConfig>, String, Arc<Mutex<PinRateLimiter>>);

#[allow(clippy::too_many_arguments)]
fn handle_client(
    stream: TcpStream,
    peer_ip: IpAddr,
    cfg: &HostConfig,
    session_stop: &Arc<AtomicBool>,
    on_status: &StatusCallback,
    pool: &Arc<Mutex<ServerPool>>,
    slot: &mut ActiveSlot,
    wifi_ctx: Option<&WifiAuthCtx>,
) -> Result<(), String> {
    // En Windows los sockets aceptados de un listener no-bloqueante heredan non-blocking.
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_nodelay(true);
    if wifi_ctx.is_some() {
        // Evita bufferbloat en WiFi (enlaces 2.4 GHz / congestión) acotando la cola TCP del kernel.
        let _ = socket2::SockRef::from(&stream).set_send_buffer_size(64 * 1024);
    }

    let (writer, mut reader) = if let Some((tls_cfg, pin, limiter)) = wifi_ctx {
        wifi::accept_tls_and_authenticate(stream, tls_cfg, pin, peer_ip, limiter)?
    } else {
        let w = TransportWriter::Plain(Arc::new(Mutex::new(stream)));
        let r = TransportReader::new(w.clone());
        (w, r)
    };

    let mut udp_sender: Option<Arc<UdpVideoSender>> = None;
    let (hdr, payload) = loop {
        let (h, p) = reader
            .read_frame_blocking(Duration::from_secs(5))
            .map_err(|e| format!("error leyendo HELLO: {e}"))?;
        if h.frame_type == FrameType::UdpSetup && wifi_ctx.is_some() && udp_sender.is_none() {
            if p.len() != 2 {
                return Err(format!("UDP_SETUP inválido ({} bytes)", p.len()));
            }
            let client_port = u16::from_be_bytes([p[0], p[1]]);
            if client_port == 0 {
                return Err("puerto UDP inválido (0)".to_string());
            }
            let (sender, session_key) = UdpVideoSender::new(peer_ip, client_port)?;
            writer
                .write_frame(FrameType::UdpSetup, 0, &session_key)
                .map_err(|e| format!("error enviando clave UDP_SETUP: {e}"))?;
            println!("Canal UDP cifrado AES-128-GCM + XOR-FEC activo ({peer_ip}:{client_port})");
            udp_sender = Some(Arc::new(sender));
            continue;
        }
        break (h, p);
    };
    if hdr.frame_type != FrameType::Hello {
        return Err(format!("primer mensaje inesperado: {:?}", hdr.frame_type));
    }
    let raw_hello = HelloPayload::decode(&payload).map_err(|e| format!("HELLO inválido: {e}"))?;
    let hello = apply_orientation_lock(raw_hello, cfg.orientation);
    let enc = negotiate_encoder(cfg, hello)?;
    let (max_w, max_h, default_bitrate, keepalive_ms) = cfg.mode.params();
    let initial_bitrate = if cfg.wifi_mode {
        match cfg.mode {
            PerfMode::Quality => 8_000,
            PerfMode::Balanced => 6_000,
            PerfMode::Performance => 4_000,
        }
    } else {
        default_bitrate
    };
    let bitrate_kbps = cfg.bitrate_override.unwrap_or(initial_bitrate);
    let mut plan = plan_display(hello, max_w, max_h);
    plan.config.codec = enc.codec;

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
        "HELLO: {}x{} @ {:.2} Hz, {} dpi{codec_cap} [modo={}, enc={}, codec={:?}] -> monitor {}x{}, stream {}x{} (rot={}°, {} kbps)",
        hello.width,
        hello.height,
        hello.refresh_mhz as f64 / 1000.0,
        hello.dpi,
        cfg.mode.as_str(),
        enc.factory,
        enc.codec,
        plan.virtual_width,
        plan.virtual_height,
        plan.config.width,
        plan.config.height,
        plan.config.rotation_deg,
        bitrate_kbps
    );
    on_status(&msg, "Conectando monitor virtual...");

    let mut vmon = match cfg.source {
        SourceMode::Native => Some(acquire_virtual_display(
            pool,
            slot,
            plan.virtual_width,
            plan.virtual_height,
            cfg.position,
        )?),
        SourceMode::Test => {
            pool.lock().unwrap_or_else(|e| e.into_inner()).cached_vmon = None;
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

    let pipeline_desc = build_pipeline_desc(
        cfg.source,
        vmon.as_ref(),
        plan,
        enc,
        bitrate_kbps,
        keepalive_ms,
        cfg.wifi_mode,
    );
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

    let writer_cb = writer.clone();
    let udp_cb = udp_sender.clone();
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

                let tx_res = if let Some(ref udp) = udp_cb {
                    udp.send_au(pts_us, map.as_slice())
                } else {
                    writer_cb.write_frame(FrameType::Video, pts_us, map.as_slice())
                };
                if let Err(e) = tx_res {
                    eprintln!("Error enviando VIDEO: {e}");
                    dead_cb.store(true, Ordering::Relaxed);
                    return Err(gst::FlowError::Eos);
                }

                let mut st = stats_cb.lock().unwrap();
                st.0 += 1;
                st.1 += (protocol::HEADER_SIZE + map.len()) as u64;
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

    // Enviar CONFIG justo antes de iniciar el pipeline evita ~2.5 s de RTT inicial en el cliente mientras abre Portal/input.
    let use_v2_cfg = payload.len() >= protocol::HELLO_V2_SIZE || enc.codec != VideoCodec::H264;
    if use_v2_cfg {
        let config_bytes = plan.config.encode_v2();
        assert_eq!(config_bytes.len(), CONFIG_V2_SIZE);
        writer
            .write_frame(FrameType::Config, 0, &config_bytes)
            .map_err(|e| format!("error enviando CONFIG: {e}"))?;
    } else {
        let config_bytes = plan.config.encode();
        assert_eq!(config_bytes.len(), CONFIG_SIZE);
        writer
            .write_frame(FrameType::Config, 0, &config_bytes)
            .map_err(|e| format!("error enviando CONFIG: {e}"))?;
    }

    pipeline
        .set_state(gst::State::Playing)
        .map_err(|e| format!("no se pudo iniciar el pipeline: {e}"))?;

    let force_kf = gst::event::CustomUpstream::new(gst::Structure::new_empty("GstForceKeyUnit"));
    let _ = sink.send_event(force_kf);

    if let Some(ref vm) = vmon {
        vm.align_and_wake();
    }

    let enc_elem = pipeline.by_name("enc");
    let mut aimd = AdaptiveBitrateController::new(bitrate_kbps, 2_500, bitrate_kbps);
    let mut last_idr = Instant::now() - Duration::from_secs(1);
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

        match reader.read_frame_poll() {
            Ok(Some((h, p))) => match h.frame_type {
                FrameType::Ping => {
                    if let Err(e) = writer.write_frame(FrameType::Pong, h.pts_us, &p) {
                        eprintln!("Error enviando PONG: {e}");
                        break;
                    }
                }
                FrameType::Input => {
                    if let (Some(inj), Ok(ev)) = (injector.as_mut(), InputPayload::decode(&p)) {
                        inj.inject(ev);
                    }
                }
                FrameType::Feedback => {
                    if cfg.wifi_mode && cfg.bitrate_override.is_none()
                        && let Ok(fb) = FeedbackPayload::decode(&p)
                            && let Some(new_kbps) = aimd.update(fb.rtt_us, fb.loss_permille)
                                && let Some(ref elem) = enc_elem {
                                    apply_encoder_bitrate(elem, enc.kind, new_kbps);
                                    println!(
                                        "AIMD WiFi bitrate -> {} kbps (rtt={:.1} ms, loss={}‰)",
                                        new_kbps,
                                        fb.rtt_us as f64 / 1000.0,
                                        fb.loss_permille
                                    );
                                }
                }
                FrameType::RequestIdr if last_idr.elapsed() >= Duration::from_millis(250) => {
                    let kf = gst::event::CustomUpstream::new(
                        gst::Structure::new_empty("GstForceKeyUnit"),
                    );
                    let _ = sink.send_event(kf);
                    println!("RX: RequestIdr -> GstForceKeyUnit");
                    last_idr = Instant::now();
                }
                _ => {}
            },
            Ok(None) => thread::sleep(Duration::from_millis(2)),
            Err(_) => {
                println!("Cliente desconectado");
                break;
            }
        }
    }

    // Cierra el socket antes de bajar GStreamer para desbloquear cualquier write_all en new_sample.
    writer.shutdown();
    let _ = pipeline.set_state(gst::State::Null);

    // Mantiene el monitor virtual vivo unos segundos si no quedan más clientes activos.
    if !is_stopped(session_stop)
        && let Some(mut vm) = vmon.take()
            && vm.is_alive() {
                let mut p = pool.lock().unwrap_or_else(|e| e.into_inner());
                if p.active_count <= 1 {
                    if let Some(ref out) = slot.output_name {
                        p.active_outputs.retain(|o| o != out);
                    }
                    slot.output_name = None;
                    p.cached_vmon = Some((vm, Instant::now()));
                }
            }
    Ok(())
}

pub fn run_server(
    cfg: HostConfig,
    session_stop: Arc<AtomicBool>,
    on_status: StatusCallback,
) -> Result<(), String> {
    let default_enc = resolve_encoder_for_codec(cfg.encoder, VideoCodec::H264)
        .or_else(|_| resolve_encoder_for_codec(cfg.encoder, VideoCodec::Hevc))?;

    let (wifi_ctx, _mdns_guard, wait_msg) = if cfg.wifi_mode {
        let local_ip = wifi::detect_local_ipv4();
        let tls_id = wifi::load_or_generate_tls_identity(&local_ip)?;
        let pin = cfg
            .pairing_pin
            .clone()
            .unwrap_or_else(wifi::generate_ephemeral_pin);
        let uri = wifi::build_pairing_uri(&local_ip, cfg.port, &pin, &tls_id.fingerprint_hex);
        let mdns = match wifi::MdnsAdvertiser::start(cfg.port, &local_ip, &tls_id.fingerprint_hex) {
            Ok(m) => Some(m),
            Err(e) => {
                eprintln!("Aviso mDNS no disponible: {e}");
                None
            }
        };
        println!("WiFi TLS activo: {local_ip}:{} | PIN: {pin} | FP: {}", cfg.port, tls_id.fingerprint_hex);
        println!("URI de emparejamiento: {uri}");
        println!("{}", wifi::render_qr_ascii(&uri));
        let msg = format!(
            "WiFi TLS en {local_ip}:{} · PIN: {pin} · FP: {}...",
            cfg.port,
            &tls_id.fingerprint_hex[..12]
        );
        let limiter = Arc::new(Mutex::new(PinRateLimiter::default()));
        (Some((tls_id.server_config, pin, limiter)), mdns, msg)
    } else {
        (
            None,
            None,
            format!(
                "Esperando dispositivo en {}:{} ({})",
                cfg.host, cfg.port, default_enc.factory
            ),
        )
    };

    let addr = format!("{}:{}", cfg.host, cfg.port);
    let listener = TcpListener::bind(&addr).map_err(|e| format!("No se pudo escuchar en {addr}: {e}"))?;
    if !cfg.wifi_mode
        && let Ok(local) = listener.local_addr()
            && !local.ip().is_loopback() {
                eprintln!(
                    "ADVERTENCIA DE SEGURIDAD: escuchando en interfaz no-loopback ({local}) sin TLS ni autenticación."
                );
            }
    let _ = listener.set_nonblocking(true);
    println!(
        "Escuchando TCP{} en {addr} (modo={}, encoder={}, codec={:?})",
        if cfg.wifi_mode { " (TLS+PIN)" } else { "" },
        cfg.mode.as_str(),
        default_enc.factory,
        cfg.codec
    );
    on_status(&wait_msg, "0.0 fps | 0 kbps");

    let pool = Arc::new(Mutex::new(ServerPool::default()));
    let mut workers: Vec<thread::JoinHandle<()>> = Vec::new();

    while !is_stopped(&session_stop) {
        workers.retain(|h| !h.is_finished());
        match listener.accept() {
            Ok((stream, peer)) => {
                let reject = {
                    let mut p = pool.lock().unwrap_or_else(|e| e.into_inner());
                    if p.active_count >= MAX_CONCURRENT_CLIENTS {
                        true
                    } else {
                        p.active_count += 1;
                        false
                    }
                };
                if reject {
                    eprintln!(
                        "Conexión rechazada desde {peer}: límite de {MAX_CONCURRENT_CLIENTS} clientes concurrentes alcanzado"
                    );
                    drop(stream);
                    continue;
                }
                println!("Cliente conectado desde {peer}");
                let cfg_c = cfg.clone();
                let stop_c = Arc::clone(&session_stop);
                let status_c = Arc::clone(&on_status);
                let pool_c = Arc::clone(&pool);
                let wait_c = wait_msg.clone();
                let wifi_c = wifi_ctx.clone();
                let h = thread::spawn(move || {
                    let mut slot = ActiveSlot {
                        pool: Arc::clone(&pool_c),
                        output_name: None,
                    };
                    if let Err(e) = handle_client(
                        stream,
                        peer.ip(),
                        &cfg_c,
                        &stop_c,
                        &status_c,
                        &pool_c,
                        &mut slot,
                        wifi_c.as_ref(),
                    ) {
                        eprintln!("Sesión finalizada con error: {e}");
                        status_c(&format!("Error de sesión: {e}"), "0.0 fps | 0 kbps");
                    } else if !is_stopped(&stop_c)
                        && pool_c.lock().map(|p| p.active_count <= 1).unwrap_or(true)
                    {
                        status_c(&wait_c, "0.0 fps | 0 kbps");
                    }
                });
                workers.push(h);
            }
            Err(e) if e.kind() == ErrorKind::WouldBlock => {
                let expired = {
                    let mut p = pool.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some((_, idle_since)) = &p.cached_vmon {
                        if idle_since.elapsed() >= VMON_GRACE_PERIOD {
                            p.cached_vmon = None;
                            true
                        } else {
                            false
                        }
                    } else {
                        false
                    }
                };
                if expired {
                    println!("Monitor virtual liberado tras inactividad");
                }
                thread::sleep(Duration::from_millis(100));
            }
            Err(e) => {
                eprintln!("Error en accept(): {e}");
                thread::sleep(Duration::from_millis(200));
            }
        }
    }
    for h in workers {
        let _ = h.join();
    }
    pool.lock().unwrap_or_else(|e| e.into_inner()).cached_vmon = None;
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

    // Despacha acciones de driver MttVDD ANTES de inicializar GStreamer para evitar cargar plugins como SYSTEM.
    #[cfg(target_os = "windows")]
    if let Some(action) = parsed.vdd_action {
        let res = match action {
            VddAction::Install(inf) => platform::install_vdd_driver(&inf),
            VddAction::Uninstall => platform::uninstall_vdd_driver(),
        };
        if let Err(e) = res {
            eprintln!("Error MttVDD: {e}");
            std::process::exit(1);
        }
        return;
    }

    platform::install_signal_handlers(&GLOBAL_STOP);
    if let Err(e) = gst::init() {
        eprintln!("Error inicializando GStreamer: {e}");
        std::process::exit(1);
    }

    if !parsed.force_cli && has_gui_session() {
        if let Err(e) = gui::run_gui(parsed.cfg, &GLOBAL_STOP, parsed.start_minimized) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use protocol::CODEC_FLAG_H264;

    #[test]
    fn codec_negotiation_picks_hevc_only_when_supported_and_allowed() {
        let mock = |_enc: EncoderChoice, codec: VideoCodec| -> Result<ResolvedEncoder, String> {
            Ok(ResolvedEncoder {
                factory: if codec == VideoCodec::Hevc { "nvh265enc" } else { "nvh264enc" },
                kind: EncoderKind::Nvenc,
                codec,
            })
        };
        let mut hello = HelloPayload {
            width: 1920,
            height: 1200,
            dpi: 240,
            refresh_mhz: 60000,
            max_codec_w: 2048,
            max_codec_h: 1088,
            codec_flags: CODEC_FLAG_H264 | CODEC_FLAG_HEVC,
        };
        assert_eq!(
            negotiate_encoder_with(CodecChoice::Auto, EncoderChoice::Auto, hello, mock)
                .unwrap()
                .codec,
            VideoCodec::Hevc
        );
        assert_eq!(
            negotiate_encoder_with(CodecChoice::H264, EncoderChoice::Auto, hello, mock)
                .unwrap()
                .codec,
            VideoCodec::H264
        );

        hello.codec_flags = CODEC_FLAG_H264;
        assert_eq!(
            negotiate_encoder_with(CodecChoice::Auto, EncoderChoice::Auto, hello, mock)
                .unwrap()
                .codec,
            VideoCodec::H264
        );
    }

    #[test]
    fn parse_args_supports_minimized_and_vdd_flags() {
        let p = parse_args_from(["--gui".to_string(), "--minimized".to_string()]).unwrap();
        assert!(!p.force_cli);
        assert!(p.start_minimized);

        #[cfg(target_os = "windows")]
        {
            let inst = parse_args_from([
                "--install-vdd".to_string(),
                r"C:\VirtualDisplayDriver\MttVDD.inf".to_string(),
            ])
            .unwrap();
            assert!(matches!(inst.vdd_action, Some(VddAction::Install(_))));

            let uninst = parse_args_from(["--uninstall-vdd".to_string()]).unwrap();
            assert!(matches!(uninst.vdd_action, Some(VddAction::Uninstall)));
        }
    }
}
