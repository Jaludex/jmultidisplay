use std::env;
use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app as gst_app;
use protocol::{
    CONFIG_SIZE, DisplayPlan, FrameHeader, FrameType, HEADER_SIZE, HelloPayload, plan_display,
};

const MAX_ENC_WIDTH: u32 = 1920;
const MAX_ENC_HEIGHT: u32 = 1080;
const VIRTUAL_MONITOR_NAME: &str = "jmultidisplay";

static STOP: AtomicBool = AtomicBool::new(false);

unsafe extern "C" {
    fn signal(sig: i32, handler: extern "C" fn(i32)) -> usize;
}

extern "C" fn on_signal(_sig: i32) {
    STOP.store(true, Ordering::SeqCst);
}

fn install_signal_handlers() {
    // Asegura que Drop destruya el monitor virtual al recibir SIGINT (2) o SIGTERM (15).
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

struct CliArgs {
    host: String,
    port: u16,
    source: SourceMode,
    encoder: EncoderMode,
    bitrate_kbps: u32,
}

fn parse_args() -> Result<CliArgs, String> {
    let mut cfg = CliArgs {
        host: "127.0.0.1".to_string(),
        port: 27183,
        source: SourceMode::Kde,
        encoder: EncoderMode::Nvenc,
        bitrate_kbps: 20000,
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
                cfg.bitrate_kbps = next(&mut args, "--bitrate")?
                    .parse()
                    .map_err(|_| "bitrate inválido".to_string())?;
            }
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
                    "Uso: jmultidisplay-host [--host 127.0.0.1] [--port 27183] [--source kde|test] [--encoder nvenc|openh264] [--bitrate 20000]"
                );
                std::process::exit(0);
            }
            other => return Err(format!("argumento desconocido: {other}")),
        }
    }
    Ok(cfg)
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

fn find_virtual_output_pos() -> Option<(i32, i32)> {
    let out = Command::new("kscreen-doctor").arg("-o").output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let marker = format!("Virtual-{VIRTUAL_MONITOR_NAME}");
    let mut in_target = false;
    for line in text.lines() {
        if line.contains("Output:") {
            in_target = line.contains(&marker);
        } else if in_target && line.contains("Geometry:") {
            let coords = line.split("Geometry:").nth(1)?.trim().split_whitespace().next()?;
            let (xs, ys) = coords.split_once(',')?;
            return Some((xs.parse().ok()?, ys.parse().ok()?));
        }
    }
    None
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

fn build_pipeline_desc(
    source: SourceMode,
    pw_serial: Option<u64>,
    plan: DisplayPlan,
    encoder: EncoderMode,
    bitrate_kbps: u32,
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
            format!(
                "pipewiresrc target-object={serial} keepalive-time=33 do-timestamp=true \
                 stream-properties=\"props,node.dont-fallback=(boolean)true,node.dont-reconnect=(boolean)true\" ! \
                 glupload ! {flip}glcolorconvert ! gldownload ! video/x-raw,format=NV12"
            )
        }
        SourceMode::Test => format!(
            "videotestsrc is-live=true pattern=ball ! \
             video/x-raw,width={},height={},framerate=60/1,format=NV12",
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
    let plan = plan_display(hello, MAX_ENC_WIDTH, MAX_ENC_HEIGHT);
    println!(
        "HELLO: {}x{} @ {:.2} Hz, {} dpi -> monitor {}x{}, stream {}x{} (rot={}°)",
        hello.width,
        hello.height,
        hello.refresh_mhz as f64 / 1000.0,
        hello.dpi,
        plan.virtual_width,
        plan.virtual_height,
        plan.config.width,
        plan.config.height,
        plan.config.rotation_deg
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

    let pw_serial = _vmon.as_ref().map(|v| v.pw_serial);
    let pipeline_desc =
        build_pipeline_desc(cfg.source, pw_serial, plan, cfg.encoder, cfg.bitrate_kbps);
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
        // KWin no emite frames hasta detectar daño en la salida virtual; un toque de 1 px lo dispara.
        thread::spawn(|| {
            thread::sleep(Duration::from_millis(250));
            let (x, y) = find_virtual_output_pos().unwrap_or((2944, 0));
            let out_name = format!("output.Virtual-{VIRTUAL_MONITOR_NAME}.position");
            let _ = Command::new("kscreen-doctor")
                .arg(format!("{out_name}.{x},{}", y + 1))
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            thread::sleep(Duration::from_millis(100));
            let _ = Command::new("kscreen-doctor")
                .arg(format!("{out_name}.{x},{y}"))
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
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
            Ok((h, p)) => {
                if h.frame_type == FrameType::Ping {
                    if let Err(e) = write_frame(&writer, FrameType::Pong, h.pts_us, &p) {
                        eprintln!("Error enviando PONG: {e}");
                        break;
                    }
                }
            }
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
    println!("Escuchando TCP en {addr}");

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
