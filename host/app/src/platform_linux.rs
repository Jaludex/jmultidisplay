use std::collections::{HashMap, HashSet};
use std::env;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use protocol::{InputAction, InputPayload};
use zbus::MatchRule;
use zbus::blocking::{Connection, MessageIterator};
use zbus::zvariant::{OwnedFd, OwnedObjectPath, OwnedValue, Value};

const VIRTUAL_MONITOR_NAME: &str = "jmultidisplay";

static STOP_PTR: AtomicPtr<AtomicBool> = AtomicPtr::new(ptr::null_mut());

unsafe extern "C" {
    fn signal(sig: i32, handler: extern "C" fn(i32)) -> usize;
    fn ioctl(fd: i32, req: u64, ...) -> i32;
}

extern "C" fn on_signal(_sig: i32) {
    let p = STOP_PTR.load(Ordering::Acquire);
    if !p.is_null() {
        // SAFETY: `install_signal_handlers` solo almacena referencias `&'static AtomicBool`.
        unsafe {
            (*p).store(true, Ordering::SeqCst);
        }
    }
}

pub fn install_signal_handlers(stop: &'static AtomicBool) {
    STOP_PTR.store(stop as *const AtomicBool as *mut AtomicBool, Ordering::Release);
    unsafe {
        signal(2, on_signal);
        signal(15, on_signal);
    }
}

fn generate_ephemeral_password() -> String {
    let mut bytes = [0u8; 16];
    if File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut bytes))
        .is_ok()
    {
        let mut hex = String::with_capacity(32);
        for b in bytes {
            use std::fmt::Write as _;
            let _ = write!(&mut hex, "{b:02x}");
        }
        return hex;
    }
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("jmd{nonce:x}{:x}", std::process::id())
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum InputMode {
    Touch,
    Pointer,
}

#[derive(Clone, Copy, Debug)]
pub struct DesktopLayout {
    pub virt_x: i32,
    pub virt_y: i32,
    pub virt_w: i32,
    pub virt_h: i32,
    pub total_w: i32,
    pub total_h: i32,
}

enum VirtualBackend {
    Portal {
        conn: Connection,
        session_path: OwnedObjectPath,
        pw_fd: OwnedFd,
        node_id: u32,
    },
    Krfb {
        child: Child,
        pw_serial: u64,
    },
}

use crate::DisplayPosition;

pub struct VirtualDisplay {
    backend: VirtualBackend,
    output_name: String,
    before_outputs: HashSet<String>,
    req_w: u32,
    req_h: u32,
    pos: DisplayPosition,
    pub layout: DesktopLayout,
}

fn portal_token_path() -> Option<PathBuf> {
    let base = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("jmultidisplay").join("portal_token"))
}

fn load_portal_token() -> Option<String> {
    let path = portal_token_path()?;
    let tok = fs::read_to_string(path).ok()?;
    let trimmed = tok.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn save_portal_token(token: &str) {
    let Some(path) = portal_token_path() else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(mut f) = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&path)
    {
        let _ = f.write_all(token.as_bytes());
    }
}

fn portal_call_and_wait<B: serde::Serialize + zbus::zvariant::DynamicType>(
    conn: &Connection,
    method: &str,
    handle_token: &str,
    body: &B,
) -> Result<(u32, HashMap<String, OwnedValue>), String> {
    let unique = conn
        .unique_name()
        .ok_or_else(|| "conexión D-Bus sin unique_name".to_string())?
        .as_str();
    let sender = unique.trim_start_matches(':').replace('.', "_");
    let req_path = format!("/org/freedesktop/portal/desktop/request/{sender}/{handle_token}");

    let rule = MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .sender("org.freedesktop.portal.Desktop")
        .map_err(|e| e.to_string())?
        .interface("org.freedesktop.portal.Request")
        .map_err(|e| e.to_string())?
        .member("Response")
        .map_err(|e| e.to_string())?
        .path(req_path.as_str())
        .map_err(|e| e.to_string())?
        .build();
    let mut iter = MessageIterator::for_match_rule(rule, conn, None)
        .map_err(|e| format!("error suscribiendo señal del portal: {e}"))?;

    conn.call_method(
        Some("org.freedesktop.portal.Desktop"),
        "/org/freedesktop/portal/desktop",
        Some("org.freedesktop.portal.ScreenCast"),
        method,
        body,
    )
    .map_err(|e| format!("error llamando ScreenCast.{method}: {e}"))?;

    let msg = iter
        .next()
        .ok_or_else(|| format!("D-Bus cerrado esperando respuesta de {method}"))?
        .map_err(|e| format!("error leyendo respuesta de {method}: {e}"))?;
    msg.body()
        .deserialize()
        .map_err(|e| format!("respuesta inválida de {method}: {e}"))
}

fn list_kscreen_output_names() -> HashSet<String> {
    let mut names = HashSet::new();
    if let Ok(out) = Command::new("kscreen-doctor").arg("-j").output() {
        if let Ok(json) = serde_json::from_slice::<serde_json::Value>(&out.stdout) {
            if let Some(outputs) = json.get("outputs").and_then(|v| v.as_array()) {
                for o in outputs {
                    let enabled = o.get("enabled").and_then(|v| v.as_bool()).unwrap_or(false);
                    if enabled {
                        if let Some(n) = o.get("name").and_then(|v| v.as_str()) {
                            names.insert(n.to_string());
                        }
                    }
                }
            }
        }
    }
    names
}

fn find_portal_output_now(before: &HashSet<String>) -> Option<String> {
    let out = Command::new("kscreen-doctor").arg("-j").output().ok()?;
    let json = serde_json::from_slice::<serde_json::Value>(&out.stdout).ok()?;
    let outputs = json.get("outputs")?.as_array()?;
    // 1) Salida habilitada nueva que no existía antes de abrir el portal.
    for o in outputs {
        let enabled = o.get("enabled").and_then(|v| v.as_bool()).unwrap_or(false);
        let rep = o.get("replicationSource").and_then(|v| v.as_i64()).unwrap_or(0);
        let name = o.get("name").and_then(|v| v.as_str()).unwrap_or("");
        if enabled && rep == 0 && !before.contains(name) && !name.is_empty() {
            return Some(name.to_string());
        }
    }
    // 2) Respaldo: cualquier salida Virtual-* activa no espejada.
    for o in outputs {
        let enabled = o.get("enabled").and_then(|v| v.as_bool()).unwrap_or(false);
        let rep = o.get("replicationSource").and_then(|v| v.as_i64()).unwrap_or(0);
        let name = o.get("name").and_then(|v| v.as_str()).unwrap_or("");
        if enabled && rep == 0 && name.starts_with("Virtual-") {
            return Some(name.to_string());
        }
    }
    None
}

fn detect_new_virtual_output(before: &HashSet<String>) -> String {
    for _ in 0..8 {
        if let Some(name) = find_portal_output_now(before) {
            return name;
        }
        thread::sleep(Duration::from_millis(80));
    }
    format!("Virtual-{VIRTUAL_MONITOR_NAME}")
}

impl VirtualDisplay {
    pub fn spawn(
        width: u32,
        height: u32,
        pos: DisplayPosition,
        exclude_devices: &[String],
    ) -> Result<Self, String> {
        // Si ya hay otra sesión portal activa, intenta portal igualmente o usa krfb con nombre distinto.
        match Self::spawn_portal(width, height, pos) {
            Ok(vm) if !exclude_devices.contains(&vm.output_name) => Ok(vm),
            Ok(vm) => {
                drop(vm);
                Self::spawn_krfb(width, height, pos, exclude_devices)
            }
            Err(portal_err) => {
                eprintln!(
                    "Aviso: portal ScreenCast no disponible ({portal_err}); usando respaldo krfb-virtualmonitor"
                );
                Self::spawn_krfb(width, height, pos, exclude_devices)
            }
        }
    }

    pub fn spawn_portal(width: u32, height: u32, pos: DisplayPosition) -> Result<Self, String> {
        let before_outputs = list_kscreen_output_names();
        let conn = Connection::session()
            .map_err(|e| format!("no se pudo conectar al bus de sesión D-Bus: {e}"))?;

        let tok_create = format!("jmd_c_{}", &generate_ephemeral_password()[..12]);
        let sess_tok = format!("jmd_s_{}", &generate_ephemeral_password()[..12]);
        let mut opts_create: HashMap<&str, Value<'_>> = HashMap::new();
        opts_create.insert("handle_token", Value::from(tok_create.as_str()));
        opts_create.insert("session_handle_token", Value::from(sess_tok.as_str()));

        let (code, res) = portal_call_and_wait(&conn, "CreateSession", &tok_create, &(opts_create,))?;
        if code != 0 {
            return Err(format!("CreateSession rechazado (code={code})"));
        }
        let session_str: String = res
            .get("session_handle")
            .ok_or("CreateSession sin session_handle")?
            .try_clone()
            .and_then(String::try_from)
            .map_err(|e| format!("session_handle inválido: {e}"))?;
        let session_path = OwnedObjectPath::try_from(session_str)
            .map_err(|e| format!("ruta de sesión inválida: {e}"))?;

        // types=4 (VIRTUAL), cursor_mode=2 (Embedded), persist_mode=2 (persistente con restore_token)
        let saved_token = load_portal_token();
        let tok_sel = format!("jmd_sel_{}", &generate_ephemeral_password()[..12]);
        let mut opts_sel: HashMap<&str, Value<'_>> = HashMap::new();
        opts_sel.insert("handle_token", Value::from(tok_sel.as_str()));
        opts_sel.insert("types", Value::from(4u32));
        opts_sel.insert("cursor_mode", Value::from(2u32));
        opts_sel.insert("multiple", Value::from(false));
        opts_sel.insert("persist_mode", Value::from(2u32));
        if let Some(ref rt) = saved_token {
            opts_sel.insert("restore_token", Value::from(rt.as_str()));
        }

        let (code, _) = portal_call_and_wait(
            &conn,
            "SelectSources",
            &tok_sel,
            &(&session_path, opts_sel),
        )?;
        if code != 0 {
            return Err(format!("SelectSources(VIRTUAL, Embedded) falló (code={code})"));
        }

        let tok_start = format!("jmd_st_{}", &generate_ephemeral_password()[..12]);
        let mut opts_start: HashMap<&str, Value<'_>> = HashMap::new();
        opts_start.insert("handle_token", Value::from(tok_start.as_str()));

        println!("Iniciando pantalla virtual vía xdg-desktop-portal (cursor embebido)...");
        let (code, res_start) = portal_call_and_wait(
            &conn,
            "Start",
            &tok_start,
            &(&session_path, "", opts_start),
        )?;
        if code != 0 {
            return Err(format!("Start cancelado o fallido (code={code})"));
        }

        if let Some(val) = res_start.get("restore_token") {
            if let Ok(rt) = val.try_clone().and_then(String::try_from) {
                if !rt.is_empty() {
                    save_portal_token(&rt);
                }
            }
        }

        let streams_val = res_start
            .get("streams")
            .ok_or("Start no devolvió streams")?
            .try_clone()
            .map_err(|e| format!("streams inválido: {e}"))?;
        let streams: Vec<(u32, HashMap<String, OwnedValue>)> =
            Vec::try_from(streams_val).map_err(|e| format!("formato de streams inválido: {e}"))?;
        let (node_id, _props) = streams
            .into_iter()
            .next()
            .ok_or("el portal no devolvió ningún nodo PipeWire")?;

        let empty_opts: HashMap<&str, Value<'_>> = HashMap::new();
        let reply = conn
            .call_method(
                Some("org.freedesktop.portal.Desktop"),
                "/org/freedesktop/portal/desktop",
                Some("org.freedesktop.portal.ScreenCast"),
                "OpenPipeWireRemote",
                &(&session_path, empty_opts),
            )
            .map_err(|e| format!("OpenPipeWireRemote falló: {e}"))?;
        let pw_fd: OwnedFd = reply
            .body()
            .deserialize()
            .map_err(|e| format!("fd PipeWire inválido: {e}"))?;

        let output_name = detect_new_virtual_output(&before_outputs);
        let layout = compute_target_layout(width, height, &output_name, pos);
        println!("Portal VIRTUAL activo: output={output_name}, node_id={node_id} (cursor embebido)");

        Ok(Self {
            backend: VirtualBackend::Portal {
                conn,
                session_path,
                pw_fd,
                node_id,
            },
            output_name,
            before_outputs,
            req_w: width,
            req_h: height,
            pos,
            layout,
        })
    }

    pub fn spawn_krfb(
        width: u32,
        height: u32,
        pos: DisplayPosition,
        exclude_devices: &[String],
    ) -> Result<Self, String> {
        let rfb_port = TcpListener::bind("127.0.0.1:0")
            .and_then(|l| l.local_addr())
            .map(|a| a.port())
            .map_err(|e| format!("no se pudo reservar puerto efímero: {e}"))?;
        let password = generate_ephemeral_password();
        let res = format!("{width}x{height}");
        let mon_name = if exclude_devices.is_empty() {
            VIRTUAL_MONITOR_NAME.to_string()
        } else {
            format!("{VIRTUAL_MONITOR_NAME}-{}", exclude_devices.len() + 1)
        };

        // Fuerza modificador lineal (modifier=0) para evitar EGL_BAD_MATCH con DMABuf 4-tiled de Intel.
        let mut child = Command::new("krfb-virtualmonitor")
            .env("LIBGL_ALWAYS_SOFTWARE", "1")
            .args([
                "--resolution",
                &res,
                "--name",
                &mon_name,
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

        let output_name = format!("Virtual-{mon_name}");
        let target_media_name = format!("kwin-screencast-{output_name}");
        let deadline = Instant::now() + Duration::from_secs(4);
        while Instant::now() < deadline {
            if let Ok(Some(status)) = child.try_wait() {
                return Err(format!("krfb-virtualmonitor terminó prematuramente: {status}"));
            }
            if let Some(serial) = find_kwin_pipewire_serial(&target_media_name) {
                let layout = compute_target_layout(width, height, &output_name, pos);
                return Ok(Self {
                    backend: VirtualBackend::Krfb {
                        child,
                        pw_serial: serial,
                    },
                    output_name,
                    before_outputs: HashSet::new(),
                    req_w: width,
                    req_h: height,
                    pos,
                    layout,
                });
            }
            thread::sleep(Duration::from_millis(100));
        }

        let _ = child.kill();
        let _ = child.wait();
        Err(format!(
            "no apareció el nodo PipeWire '{target_media_name}' tras 4 s; abortando sin abrir pipeline"
        ))
    }

    pub fn capture_source_desc(
        &self,
        keepalive_ms: u32,
        download_format: Option<&str>,
        rotate_90: bool,
        enc_w: u32,
        enc_h: u32,
    ) -> String {
        let flip = if rotate_90 {
            "glvideoflip method=counterclockwise ! "
        } else {
            ""
        };
        // Evita que WirePlumber haga fallback a la webcam si el nodo KWin desaparece.
        let base = match &self.backend {
            VirtualBackend::Portal { pw_fd, node_id, .. } => {
                // `video/x-raw` evita EGL_BAD_MATCH con DMABuf 4-tiled en sistemas híbridos Intel+NVIDIA;
                // `glcolorconvert` convierte BGRx->RGBA en GPU y `glcolorscale` ajusta al tamaño negociado.
                format!(
                    "pipewiresrc fd={} path={} keepalive-time={keepalive_ms} do-timestamp=true \
                     stream-properties=\"props,node.dont-fallback=(boolean)true,node.dont-reconnect=(boolean)true\" ! \
                     video/x-raw ! glupload ! glcolorconvert ! {flip}glcolorscale ! \
                     video/x-raw(memory:GLMemory),format=RGBA,width={enc_w},height={enc_h} ! ",
                    pw_fd.as_raw_fd(),
                    node_id
                )
            }
            VirtualBackend::Krfb { pw_serial, .. } => format!(
                "pipewiresrc target-object={pw_serial} keepalive-time={keepalive_ms} do-timestamp=true \
                 stream-properties=\"props,node.dont-fallback=(boolean)true,node.dont-reconnect=(boolean)true\" ! \
                 glupload ! {flip}"
            ),
        };
        if let Some(fmt) = download_format {
            format!("{base}glcolorconvert ! gldownload ! video/x-raw,format={fmt} ! queue max-size-buffers=2 leaky=downstream")
        } else {
            format!("{base}queue max-size-buffers=2 leaky=downstream")
        }
    }

    pub fn pw_serial(&self) -> u64 {
        match &self.backend {
            VirtualBackend::Portal { node_id, .. } => u64::from(*node_id),
            VirtualBackend::Krfb { pw_serial, .. } => *pw_serial,
        }
    }

    pub fn output_name(&self) -> &str {
        &self.output_name
    }

    pub fn size(&self) -> (u32, u32) {
        (self.req_w, self.req_h)
    }

    pub fn position(&self) -> DisplayPosition {
        self.pos
    }

    pub fn reconfigure(
        &mut self,
        width: u32,
        height: u32,
        pos: DisplayPosition,
    ) -> Result<(), String> {
        match &self.backend {
            VirtualBackend::Portal { .. } => {
                self.req_w = width;
                self.req_h = height;
                self.pos = pos;
                self.layout = compute_target_layout(width, height, &self.output_name, pos);
                self.align_and_wake();
                Ok(())
            }
            VirtualBackend::Krfb { .. } => {
                Err("krfb-virtualmonitor requiere recrear la sesión".to_string())
            }
        }
    }

    pub fn is_alive(&mut self) -> bool {
        match &mut self.backend {
            VirtualBackend::Portal { .. } => true,
            VirtualBackend::Krfb { child, .. } => matches!(child.try_wait(), Ok(None)),
        }
    }

    pub fn align_and_wake(&self) {
        let layout = self.layout;
        let fallback_name = self.output_name.clone();
        let before = self.before_outputs.clone();
        let pos = self.pos;
        let is_portal = matches!(self.backend, VirtualBackend::Portal { .. });
        thread::spawn(move || {
            // En portal Wayland la salida virtual puede aparecer en KScreen tras iniciar pipewiresrc.
            let mut out_name = fallback_name;
            if is_portal {
                for _ in 0..20 {
                    if let Some(found) = find_portal_output_now(&before) {
                        out_name = found;
                        break;
                    }
                    thread::sleep(Duration::from_millis(100));
                }
            } else {
                thread::sleep(Duration::from_millis(250));
            }
            let target = compute_target_layout(
                layout.virt_w as u32,
                layout.virt_h as u32,
                &out_name,
                pos,
            );
            let out_pos = format!("output.{out_name}.position");
            let _ = Command::new("kscreen-doctor")
                .arg(format!("{out_pos}.{},{}", target.virt_x, target.virt_y + 1))
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            thread::sleep(Duration::from_millis(100));
            let _ = Command::new("kscreen-doctor")
                .arg(format!("{out_pos}.{},{}", target.virt_x, target.virt_y))
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            // Re-vincula la pantalla táctil en KWin al nombre real de la salida recién detectada.
            let _ = bind_kwin_touchscreen_output("jmultidisplay-touch", &out_name);
        });
    }
}

impl Drop for VirtualDisplay {
    fn drop(&mut self) {
        match &mut self.backend {
            VirtualBackend::Portal {
                conn, session_path, ..
            } => {
                let _ = conn.call_method(
                    Some("org.freedesktop.portal.Desktop"),
                    session_path.as_str(),
                    Some("org.freedesktop.portal.Session"),
                    "Close",
                    &(),
                );
            }
            VirtualBackend::Krfb { child, .. } => {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }
}

fn compute_target_layout(
    virt_w: u32,
    virt_h: u32,
    virt_name: &str,
    pos: DisplayPosition,
) -> DesktopLayout {
    let mut min_x = i32::MAX;
    let mut min_y = i32::MAX;
    let mut max_right = i32::MIN;
    let mut max_bottom = i32::MIN;
    let mut found_other = false;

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
                    if w > 0 && h > 0 {
                        found_other = true;
                        min_x = min_x.min(x);
                        min_y = min_y.min(y);
                        max_right = max_right.max(x + w);
                        max_bottom = max_bottom.max(y + h);
                    }
                }
            }
        }
    }

    if !found_other {
        min_x = 0;
        min_y = 0;
        max_right = 1920;
        max_bottom = 1080;
    }

    let vw = virt_w as i32;
    let vh = virt_h as i32;
    let (virt_x, virt_y) = match pos {
        DisplayPosition::Right => (max_right, 0),
        DisplayPosition::Left => (min_x - vw, 0),
        DisplayPosition::Top => (0, min_y - vh),
        DisplayPosition::Bottom => (0, max_bottom),
    };
    let all_min_x = min_x.min(virt_x);
    let all_min_y = min_y.min(virt_y);
    let all_max_r = max_right.max(virt_x + vw);
    let all_max_b = max_bottom.max(virt_y + vh);
    DesktopLayout {
        virt_x,
        virt_y,
        virt_w: vw,
        virt_h: vh,
        total_w: (all_max_r - all_min_x).max(1),
        total_h: (all_max_b - all_min_y).max(1),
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

// --- Inyección de input vía /dev/uinput ---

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
const BTN_TOUCH: u16 = 0x14a;

const ABS_X: u16 = 0x00;
const ABS_Y: u16 = 0x01;
const ABS_MT_SLOT: u16 = 0x2f;
const ABS_MT_POSITION_X: u16 = 0x35;
const ABS_MT_POSITION_Y: u16 = 0x36;
const ABS_MT_TRACKING_ID: u16 = 0x39;

const INPUT_PROP_POINTER: u64 = 0x00;
const INPUT_PROP_DIRECT: u64 = 0x01;

const MAX_SLOTS: usize = 10;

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

fn emit_raw(file: &mut File, type_: u16, code: u16, value: i32) {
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
    let _ = file.write_all(bytes);
}

fn setup_abs_axis(fd: i32, code: u16, maximum: i32) -> Result<(), String> {
    let abs = UinputAbsSetup {
        code,
        _pad: 0,
        value: 0,
        minimum: 0,
        maximum,
        fuzz: 0,
        flat: 0,
        resolution: 0,
    };
    unsafe {
        if ioctl(fd, UI_SET_ABSBIT, code as u64) < 0
            || ioctl(fd, UI_ABS_SETUP, &abs as *const UinputAbsSetup) < 0
        {
            return Err(format!("fallo configurando eje ABS {code:#x}"));
        }
    }
    Ok(())
}

fn create_uinput_device(fd: i32, label: &[u8], product: u16) -> Result<(), String> {
    let mut name = [0u8; 80];
    let n = label.len().min(79);
    name[..n].copy_from_slice(&label[..n]);
    let setup = UinputSetup {
        bustype: 0x03, // BUS_USB
        vendor: 0x1234,
        product,
        version: 1,
        name,
        ff_effects_max: 0,
    };
    unsafe {
        if ioctl(fd, UI_DEV_SETUP, &setup as *const UinputSetup) < 0 || ioctl(fd, UI_DEV_CREATE) < 0 {
            return Err("fallo en UI_DEV_SETUP/UI_DEV_CREATE".to_string());
        }
    }
    Ok(())
}

fn find_uinput_event_name(device_name: &str) -> Option<String> {
    let entries = fs::read_dir("/sys/devices/virtual/input").ok()?;
    for entry in entries.flatten() {
        let name_path = entry.path().join("name");
        if let Ok(content) = fs::read_to_string(&name_path) {
            if content.trim() == device_name {
                if let Ok(subs) = fs::read_dir(entry.path()) {
                    for sub in subs.flatten() {
                        if let Some(s) = sub.file_name().to_str() {
                            if s.starts_with("event") {
                                return Some(s.to_string());
                            }
                        }
                    }
                }
            }
        }
    }
    None
}

fn bind_kwin_touchscreen_output(device_name: &str, output_name: &str) -> Option<String> {
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut event_name = None;
    while Instant::now() < deadline {
        event_name = find_uinput_event_name(device_name);
        if event_name.is_some() {
            break;
        }
        thread::sleep(Duration::from_millis(50));
    }
    let ev = event_name?;
    let obj_path = format!("/org/kde/KWin/InputDevice/{ev}");
    let arg_val = format!("<'{output_name}'>");

    // Reintenta brevemente porque KWin puede tardar unos milisegundos en registrar el eventXX nuevo.
    for _ in 0..10 {
        let ok = Command::new("gdbus")
            .args([
                "call",
                "--session",
                "--dest",
                "org.kde.KWin",
                "--object-path",
                &obj_path,
                "--method",
                "org.freedesktop.DBus.Properties.Set",
                "org.kde.KWin.InputDevice",
                "outputName",
                &arg_val,
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if ok {
            return Some(ev);
        }
        thread::sleep(Duration::from_millis(100));
    }
    None
}

pub enum InputInjector {
    Touch(UinputTouchscreen),
    Pointer(UinputPointer),
}

impl InputInjector {
    pub fn create(
        mode: InputMode,
        layout: DesktopLayout,
        output_name: &str,
    ) -> Result<(Self, String), String> {
        match mode {
            InputMode::Touch => {
                let touch = UinputTouchscreen::new()?;
                let desc = match bind_kwin_touchscreen_output("jmultidisplay-touch", output_name) {
                    Some(ev) => format!("pantalla táctil multitáctil (/dev/uinput {ev} -> {output_name})"),
                    None => format!("pantalla táctil multitáctil (/dev/uinput; aviso: no se pudo asociar a {output_name} en KWin)"),
                };
                Ok((Self::Touch(touch), desc))
            }
            InputMode::Pointer => {
                let ptr = UinputPointer::new(layout)?;
                let desc = format!(
                    "puntero absoluto (/dev/uinput mapeado a {}x{}+{}+{})",
                    layout.virt_w, layout.virt_h, layout.virt_x, layout.virt_y
                );
                Ok((Self::Pointer(ptr), desc))
            }
        }
    }

    pub fn inject(&mut self, input: InputPayload) {
        match self {
            Self::Touch(t) => t.inject(input),
            Self::Pointer(p) => p.inject(input),
        }
    }
}

pub struct UinputTouchscreen {
    file: File,
    active_ids: [Option<i32>; MAX_SLOTS],
    next_tracking_id: i32,
}

impl UinputTouchscreen {
    fn new() -> Result<Self, String> {
        let file = OpenOptions::new()
            .write(true)
            .open("/dev/uinput")
            .map_err(|e| format!("no se pudo abrir /dev/uinput: {e}"))?;
        let fd = file.as_raw_fd();

        unsafe {
            if ioctl(fd, UI_SET_EVBIT, EV_SYN as u64) < 0
                || ioctl(fd, UI_SET_EVBIT, EV_KEY as u64) < 0
                || ioctl(fd, UI_SET_KEYBIT, BTN_TOUCH as u64) < 0
                || ioctl(fd, UI_SET_EVBIT, EV_ABS as u64) < 0
                || ioctl(fd, UI_SET_PROPBIT, INPUT_PROP_DIRECT) < 0
            {
                return Err("fallo configurando bits de pantalla táctil uinput".to_string());
            }
        }
        setup_abs_axis(fd, ABS_X, 65535)?;
        setup_abs_axis(fd, ABS_Y, 65535)?;
        setup_abs_axis(fd, ABS_MT_SLOT, (MAX_SLOTS - 1) as i32)?;
        setup_abs_axis(fd, ABS_MT_POSITION_X, 65535)?;
        setup_abs_axis(fd, ABS_MT_POSITION_Y, 65535)?;
        setup_abs_axis(fd, ABS_MT_TRACKING_ID, 65535)?;
        create_uinput_device(fd, b"jmultidisplay-touch", 0x5679)?;

        Ok(Self {
            file,
            active_ids: [None; MAX_SLOTS],
            next_tracking_id: 1,
        })
    }

    fn inject(&mut self, input: InputPayload) {
        let slot = input.pointer_id as usize;
        if slot >= MAX_SLOTS {
            return;
        }
        let x = input.x_norm.min(65535) as i32;
        let y = input.y_norm.min(65535) as i32;
        let was_any_down = self.active_ids.iter().any(|id| id.is_some());

        emit_raw(&mut self.file, EV_ABS, ABS_MT_SLOT, slot as i32);
        match input.action {
            InputAction::Down => {
                let tid = self.next_tracking_id;
                self.next_tracking_id = if tid >= 65535 { 1 } else { tid + 1 };
                self.active_ids[slot] = Some(tid);
                emit_raw(&mut self.file, EV_ABS, ABS_MT_TRACKING_ID, tid);
                emit_raw(&mut self.file, EV_ABS, ABS_MT_POSITION_X, x);
                emit_raw(&mut self.file, EV_ABS, ABS_MT_POSITION_Y, y);
                if !was_any_down {
                    emit_raw(&mut self.file, EV_KEY, BTN_TOUCH, 1);
                }
                if slot == 0 || !was_any_down {
                    emit_raw(&mut self.file, EV_ABS, ABS_X, x);
                    emit_raw(&mut self.file, EV_ABS, ABS_Y, y);
                }
            }
            InputAction::Move => {
                if self.active_ids[slot].is_none() {
                    return;
                }
                emit_raw(&mut self.file, EV_ABS, ABS_MT_POSITION_X, x);
                emit_raw(&mut self.file, EV_ABS, ABS_MT_POSITION_Y, y);
                if slot == 0 {
                    emit_raw(&mut self.file, EV_ABS, ABS_X, x);
                    emit_raw(&mut self.file, EV_ABS, ABS_Y, y);
                }
            }
            InputAction::Up => {
                if self.active_ids[slot].is_none() {
                    return;
                }
                self.active_ids[slot] = None;
                emit_raw(&mut self.file, EV_ABS, ABS_MT_TRACKING_ID, -1);
                if was_any_down && self.active_ids.iter().all(|id| id.is_none()) {
                    emit_raw(&mut self.file, EV_KEY, BTN_TOUCH, 0);
                }
            }
        }
        emit_raw(&mut self.file, EV_SYN, SYN_REPORT, 0);
    }
}

impl Drop for UinputTouchscreen {
    fn drop(&mut self) {
        let mut released = false;
        for slot in 0..MAX_SLOTS {
            if self.active_ids[slot].take().is_some() {
                emit_raw(&mut self.file, EV_ABS, ABS_MT_SLOT, slot as i32);
                emit_raw(&mut self.file, EV_ABS, ABS_MT_TRACKING_ID, -1);
                released = true;
            }
        }
        if released {
            emit_raw(&mut self.file, EV_KEY, BTN_TOUCH, 0);
            emit_raw(&mut self.file, EV_SYN, SYN_REPORT, 0);
        }
        unsafe {
            ioctl(self.file.as_raw_fd(), UI_DEV_DESTROY);
        }
    }
}

pub struct UinputPointer {
    file: File,
    layout: DesktopLayout,
    pressed: bool,
}

impl UinputPointer {
    fn new(layout: DesktopLayout) -> Result<Self, String> {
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
                || ioctl(fd, UI_SET_PROPBIT, INPUT_PROP_POINTER) < 0
            {
                return Err("fallo configurando bits de puntero uinput".to_string());
            }
        }
        setup_abs_axis(fd, ABS_X, 65535)?;
        setup_abs_axis(fd, ABS_Y, 65535)?;
        create_uinput_device(fd, b"jmultidisplay-pointer", 0x5678)?;

        Ok(Self {
            file,
            layout,
            pressed: false,
        })
    }

    fn inject(&mut self, input: InputPayload) {
        if input.pointer_id != 0 {
            return;
        }
        let l = self.layout;
        let gx = l.virt_x as f64 + (input.x_norm.min(65535) as f64 / 65535.0) * l.virt_w as f64;
        let gy = l.virt_y as f64 + (input.y_norm.min(65535) as f64 / 65535.0) * l.virt_h as f64;
        let ax = ((gx / l.total_w.max(1) as f64) * 65535.0)
            .round()
            .clamp(0.0, 65535.0) as i32;
        let ay = ((gy / l.total_h.max(1) as f64) * 65535.0)
            .round()
            .clamp(0.0, 65535.0) as i32;

        emit_raw(&mut self.file, EV_ABS, ABS_X, ax);
        emit_raw(&mut self.file, EV_ABS, ABS_Y, ay);
        match input.action {
            InputAction::Down => {
                emit_raw(&mut self.file, EV_KEY, BTN_LEFT, 1);
                self.pressed = true;
            }
            InputAction::Up => {
                emit_raw(&mut self.file, EV_KEY, BTN_LEFT, 0);
                self.pressed = false;
            }
            InputAction::Move => {}
        }
        emit_raw(&mut self.file, EV_SYN, SYN_REPORT, 0);
    }
}

impl Drop for UinputPointer {
    fn drop(&mut self) {
        if self.pressed {
            emit_raw(&mut self.file, EV_KEY, BTN_LEFT, 0);
            emit_raw(&mut self.file, EV_SYN, SYN_REPORT, 0);
        }
        unsafe {
            ioctl(self.file.as_raw_fd(), UI_DEV_DESTROY);
        }
    }
}

#[allow(dead_code)]
fn _path_unused(_: &Path) {}
