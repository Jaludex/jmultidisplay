#[cfg(target_os = "linux")]
mod platform_linux;
#[cfg(target_os = "linux")]
use platform_linux as platform;

#[cfg(target_os = "windows")]
mod platform_windows;
#[cfg(target_os = "windows")]
use platform_windows as platform;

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

use platform::{InputInjector, InputMode, VirtualDisplay};

static STOP: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, PartialEq, Eq)]
enum SourceMode {
    Native,
    Test,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum EncoderChoice {
    Auto,
    Nvenc,
    Vaapi,
    Qsv,
    Amf,
    Mf,
    Openh264,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct ResolvedEncoder {
    factory: &'static str,
    kind: EncoderKind,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum EncoderKind {
    Nvenc,
    Vaapi,
    Qsv,
    Amf,
    Mf,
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
    encoder: EncoderChoice,
    mode: PerfMode,
    input_mode: InputMode,
    bitrate_override: Option<u32>,
}

fn parse_args() -> Result<CliArgs, String> {
    let mut cfg = CliArgs {
        host: "127.0.0.1".to_string(),
        port: 27183,
        source: SourceMode::Native,
        encoder: EncoderChoice::Auto,
        mode: PerfMode::Quality,
        input_mode: InputMode::Touch,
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
            "--input" => match next(&mut args, "--input")?.as_str() {
                "touch" => cfg.input_mode = InputMode::Touch,
                "pointer" => cfg.input_mode = InputMode::Pointer,
                other => return Err(format!("input desconocido: {other} (usa touch|pointer)")),
            },
            "--source" => match next(&mut args, "--source")?.as_str() {
                "kde" | "native" => cfg.source = SourceMode::Native,
                "test" => cfg.source = SourceMode::Test,
                other => return Err(format!("source desconocido: {other}")),
            },
            "--encoder" => match next(&mut args, "--encoder")?.as_str() {
                "auto" => cfg.encoder = EncoderChoice::Auto,
                "nvenc" => cfg.encoder = EncoderChoice::Nvenc,
                "vaapi" => cfg.encoder = EncoderChoice::Vaapi,
                "qsv" => cfg.encoder = EncoderChoice::Qsv,
                "amf" => cfg.encoder = EncoderChoice::Amf,
                "mf" => cfg.encoder = EncoderChoice::Mf,
                "openh264" => cfg.encoder = EncoderChoice::Openh264,
                other => return Err(format!("encoder desconocido: {other}")),
            },
            "-h" | "--help" => {
                println!(
                    "Uso: jmultidisplay-host [--mode quality|balanced|performance] [--input touch|pointer] [--encoder auto|nvenc|vaapi|qsv|amf|mf|openh264] [--bitrate <kbps>] [--source native|test] [--host 127.0.0.1] [--port 27183]"
                );
                std::process::exit(0);
            }
            other => return Err(format!("argumento desconocido: {other}")),
        }
    }
    Ok(cfg)
}

fn has_gst_factory(name: &str) -> bool {
    gst::ElementFactory::find(name).is_some()
}

fn resolve_encoder(choice: EncoderChoice) -> Result<ResolvedEncoder, String> {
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
        if has_gst_factory(factory) {
            return Ok(ResolvedEncoder { factory, kind });
        }
    }
    Err("no hay ningún codificador H.264 disponible en GStreamer".to_string())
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
            .capture_source_desc(keepalive_ms, download_fmt, rotate_90),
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

fn handle_client(mut reader: TcpStream, cfg: &CliArgs, enc: ResolvedEncoder) -> Result<(), String> {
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
        "HELLO: {}x{} @ {:.2} Hz, {} dpi [modo={}, enc={}] -> monitor {}x{}, stream {}x{} (rot={}°, {} kbps)",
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

    let writer = Arc::new(Mutex::new(
        reader
            .try_clone()
            .map_err(|e| format!("error clonando socket: {e}"))?,
    ));

    let config_bytes = plan.config.encode();
    assert_eq!(config_bytes.len(), CONFIG_SIZE);
    write_frame(&writer, FrameType::Config, 0, &config_bytes)
        .map_err(|e| format!("error enviando CONFIG: {e}"))?;

    let vmon = match cfg.source {
        SourceMode::Native => {
            let vm = VirtualDisplay::spawn(plan.virtual_width, plan.virtual_height)?;
            println!(
                "Monitor virtual activo: {}x{} (pw_serial={}, pos={}+{})",
                plan.virtual_width,
                plan.virtual_height,
                vm.pw_serial(),
                vm.layout.virt_x,
                vm.layout.virt_y
            );
            Some(vm)
        }
        SourceMode::Test => None,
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

    let mut injector = match InputInjector::create(cfg.input_mode, layout) {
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

    if let Some(ref vm) = vmon {
        vm.align_and_wake();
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

    platform::install_signal_handlers(&STOP);
    if let Err(e) = gst::init() {
        eprintln!("Error inicializando GStreamer: {e}");
        std::process::exit(1);
    }

    let enc = match resolve_encoder(cfg.encoder) {
        Ok(e) => e,
        Err(e) => {
            eprintln!("Error: {e}");
            std::process::exit(1);
        }
    };

    let addr = format!("{}:{}", cfg.host, cfg.port);
    let listener = match TcpListener::bind(&addr) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("No se pudo escuchar en {addr}: {e}");
            std::process::exit(1);
        }
    };
    let _ = listener.set_nonblocking(true);
    println!("Escuchando TCP en {addr} (modo={}, encoder={})", cfg.mode.as_str(), enc.factory);

    while !STOP.load(Ordering::Relaxed) {
        match listener.accept() {
            Ok((stream, peer)) => {
                println!("Cliente conectado desde {peer}");
                if let Err(e) = handle_client(stream, &cfg, enc) {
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
