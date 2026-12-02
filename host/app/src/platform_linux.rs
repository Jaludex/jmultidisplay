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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinuxSession {
    KdeWayland,
    GnomeWayland,
    Hyprland,
    Sway,
    Wlroots,
    X11,
    OtherWayland,
}

fn detect_session_from_env(
    session_type: Option<&str>,
    wayland_display: Option<&str>,
    x11_display: Option<&str>,
    desktop: Option<&str>,
    hypr_sig: Option<&str>,
    sway_sock: Option<&str>,
) -> LinuxSession {
    let st = session_type.unwrap_or("").trim().to_ascii_lowercase();
    let desk = desktop.unwrap_or("").trim().to_ascii_lowercase();
    let has_wayland = st == "wayland" || wayland_display.is_some_and(|v| !v.trim().is_empty());

    if st == "x11" || (!has_wayland && x11_display.is_some_and(|v| !v.trim().is_empty())) {
        return LinuxSession::X11;
    }
    if hypr_sig.is_some_and(|v| !v.trim().is_empty()) || desk.contains("hyprland") {
        return LinuxSession::Hyprland;
    }
    if sway_sock.is_some_and(|v| !v.trim().is_empty()) || desk.contains("sway") {
        return LinuxSession::Sway;
    }
    if desk.contains("kde") || desk.contains("plasma") {
        return LinuxSession::KdeWayland;
    }
    if desk.contains("gnome") {
        return LinuxSession::GnomeWayland;
    }
    if desk.contains("wlroots")
        || desk.contains("river")
        || desk.contains("wayfire")
        || desk.contains("niri")
    {
        return LinuxSession::Wlroots;
    }
    if has_wayland {
        LinuxSession::OtherWayland
    } else {
        LinuxSession::X11
    }
}

fn detect_session() -> LinuxSession {
    detect_session_from_env(
        env::var("XDG_SESSION_TYPE").ok().as_deref(),
        env::var("WAYLAND_DISPLAY").ok().as_deref(),
        env::var("DISPLAY").ok().as_deref(),
        env::var("XDG_CURRENT_DESKTOP").ok().as_deref(),
        env::var("HYPRLAND_INSTANCE_SIGNATURE").ok().as_deref(),
        env::var("SWAYSOCK").ok().as_deref(),
    )
}

#[derive(Clone, Debug)]
enum WlrootsHeadless {
    Hyprland(String),
    Sway(String),
}

enum VirtualBackend {
    Portal {
        conn: Connection,
        session_path: OwnedObjectPath,
        pw_fd: OwnedFd,
        node_id: u32,
        headless: Option<WlrootsHeadless>,
    },
    Krfb {
        child: Child,
        pw_serial: u64,
    },
    X11 {
        output_name: String,
        mode_name: String,
        x: i32,
        y: i32,
        w: u32,
        h: u32,
    },
}

use crate::DisplayPosition;

pub struct VirtualDisplay {
    session: LinuxSession,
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

#[derive(Clone, Debug, PartialEq, Eq)]
struct XrandrOutput {
    name: String,
    connected: bool,
    active: bool,
    rect: Option<(i32, i32, i32, i32)>,
}

fn parse_xrandr_outputs(text: &str) -> Vec<XrandrOutput> {
    let mut out = Vec::new();
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let Some(name) = parts.next() else { continue };
        let Some(state) = parts.next() else { continue };
        if state != "connected" && state != "disconnected" {
            continue;
        }
        let connected = state == "connected";
        let mut rect = None;
        for tok in parts {
            // Formato típico xrandr: 1920x1080+0+0
            if let Some((wh, xy)) = tok.split_once('+')
                && let Some((w_s, h_s)) = wh.split_once('x')
                    && let Some((x_s, y_s)) = xy.split_once('+')
                        && let (Ok(w), Ok(h), Ok(x), Ok(y)) = (
                            w_s.parse::<i32>(),
                            h_s.parse::<i32>(),
                            x_s.parse::<i32>(),
                            y_s.parse::<i32>(),
                        )
                            && w > 0 && h > 0 {
                                rect = Some((x, y, w, h));
                                break;
                            }
        }
        out.push(XrandrOutput {
            name: name.to_string(),
            connected,
            active: rect.is_some(),
            rect,
        });
    }
    out
}

fn find_evdi_drm_connectors() -> HashSet<String> {
    let mut evdi_cards = HashSet::new();
    let Ok(entries) = fs::read_dir("/sys/class/drm") else {
        return evdi_cards;
    };
    let mut card_prefixes = Vec::new();
    for entry in entries.flatten() {
        let fname = entry.file_name();
        let Some(name) = fname.to_str() else { continue };
        if name.starts_with("card") && !name.contains('-') {
            let uevent = entry.path().join("device/uevent");
            if let Ok(txt) = fs::read_to_string(uevent)
                && txt.lines().any(|l| l.trim() == "DRIVER=evdi") {
                    card_prefixes.push(format!("{name}-"));
                }
        }
    }
    if card_prefixes.is_empty() {
        return evdi_cards;
    }
    if let Ok(entries) = fs::read_dir("/sys/class/drm") {
        for entry in entries.flatten() {
            let fname = entry.file_name();
            let Some(name) = fname.to_str() else { continue };
            for p in &card_prefixes {
                if let Some(conn) = name.strip_prefix(p) {
                    evdi_cards.insert(conn.to_string());
                }
            }
        }
    }
    evdi_cards
}

fn find_x11_virtual_output(outputs: &[XrandrOutput], exclude: &[String]) -> Option<String> {
    let evdi = find_evdi_drm_connectors();
    let is_avail = |o: &XrandrOutput| !o.active && !exclude.contains(&o.name);

    // 1) Salida VIRTUAL* explícita (modesetting / intel VirtualHeads) o conector evdi libre.
    if let Some(o) = outputs.iter().find(|o| {
        is_avail(o)
            && (o.name.to_ascii_uppercase().starts_with("VIRTUAL") || evdi.contains(&o.name))
    }) {
        return Some(o.name.clone());
    }
    None
}

fn generate_x11_modeline(w: u32, h: u32) -> Result<(String, Vec<String>), String> {
    let out = Command::new("cvt")
        .args([&w.to_string(), &h.to_string(), "60"])
        .output()
        .map_err(|e| format!("no se pudo ejecutar cvt: {e}"))?;
    if !out.status.success() {
        return Err("cvt devolvió error generando modeline".to_string());
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    for line in stdout.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("Modeline ") {
            let mut parts = rest.split_whitespace();
            let _raw_name = parts.next();
            let params: Vec<String> = parts.map(|s| s.to_string()).collect();
            if params.len() >= 9 {
                return Ok((format!("jmd_{w}x{h}"), params));
            }
        }
    }
    Err("cvt no produjo una línea Modeline válida".to_string())
}

fn apply_x11_mode(
    output_name: &str,
    mode_name: &str,
    params: &[String],
    x: i32,
    y: i32,
) -> Result<(), String> {
    let mut newmode_args = vec!["--newmode".to_string(), mode_name.to_string()];
    newmode_args.extend(params.iter().cloned());
    // Ignoramos si el modo ya existía previamente en el servidor X.
    let _ = Command::new("xrandr")
        .args(&newmode_args)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();

    let add_status = Command::new("xrandr")
        .args(["--addmode", output_name, mode_name])
        .status()
        .map_err(|e| format!("xrandr --addmode falló: {e}"))?;
    if !add_status.success() {
        return Err(format!("xrandr --addmode {output_name} {mode_name} falló"));
    }

    let pos_arg = format!("{x}x{y}");
    let out_status = Command::new("xrandr")
        .args(["--output", output_name, "--mode", mode_name, "--pos", &pos_arg])
        .status()
        .map_err(|e| format!("xrandr --output falló: {e}"))?;
    if !out_status.success() {
        return Err(format!(
            "xrandr --output {output_name} --mode {mode_name} --pos {pos_arg} falló"
        ));
    }
    Ok(())
}

fn query_hyprland_monitors() -> Vec<(String, (i32, i32, i32, i32))> {
    let mut res = Vec::new();
    let Ok(out) = Command::new("hyprctl").args(["monitors", "-j"]).output() else {
        return res;
    };
    let Ok(json) = serde_json::from_slice::<serde_json::Value>(&out.stdout) else {
        return res;
    };
    if let Some(arr) = json.as_array() {
        for m in arr {
            let name = m.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let x = m.get("x").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
            let y = m.get("y").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
            let w = m.get("width").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
            let h = m.get("height").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
            if !name.is_empty() && w > 0 && h > 0 {
                res.push((name.to_string(), (x, y, w, h)));
            }
        }
    }
    res
}

fn query_sway_outputs() -> Vec<(String, (i32, i32, i32, i32))> {
    let mut res = Vec::new();
    let Ok(out) = Command::new("swaymsg").args(["-t", "get_outputs"]).output() else {
        return res;
    };
    let Ok(json) = serde_json::from_slice::<serde_json::Value>(&out.stdout) else {
        return res;
    };
    if let Some(arr) = json.as_array() {
        for o in arr {
            let active = o.get("active").and_then(|v| v.as_bool()).unwrap_or(false);
            let name = o.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let x = o.pointer("/rect/x").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
            let y = o.pointer("/rect/y").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
            let w = o.pointer("/rect/width").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
            let h = o.pointer("/rect/height").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
            if active && !name.is_empty() && w > 0 && h > 0 {
                res.push((name.to_string(), (x, y, w, h)));
            }
        }
    }
    res
}

fn query_wlrrandr_outputs() -> Vec<(String, (i32, i32, i32, i32))> {
    let mut res = Vec::new();
    let Ok(out) = Command::new("wlr-randr").arg("--json").output() else {
        return res;
    };
    let Ok(json) = serde_json::from_slice::<serde_json::Value>(&out.stdout) else {
        return res;
    };
    if let Some(arr) = json.as_array() {
        for o in arr {
            let enabled = o.get("enabled").and_then(|v| v.as_bool()).unwrap_or(false);
            let name = o.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let x = o.pointer("/position/x").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
            let y = o.pointer("/position/y").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
            let mut w = 0i32;
            let mut h = 0i32;
            if let Some(modes) = o.get("modes").and_then(|v| v.as_array()) {
                for m in modes {
                    if m.get("current").and_then(|v| v.as_bool()).unwrap_or(false) {
                        w = m.get("width").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
                        h = m.get("height").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
                        break;
                    }
                }
            }
            if enabled && !name.is_empty() && w > 0 && h > 0 {
                res.push((name.to_string(), (x, y, w, h)));
            }
        }
    }
    res
}

fn kscreen_output_is_enabled(o: &serde_json::Value) -> bool {
    if let Some(enabled) = o.get("enabled").and_then(|v| v.as_bool()) {
        return enabled;
    }
    // En Plasma 6 las salidas virtuales del portal omiten `"enabled"` cuando están activas.
    let connected = o.get("connected").and_then(|v| v.as_bool()) != Some(false);
    let w = o.pointer("/size/width").and_then(|v| v.as_i64()).unwrap_or(0);
    let h = o.pointer("/size/height").and_then(|v| v.as_i64()).unwrap_or(0);
    connected && w > 0 && h > 0
}

fn find_kscreen_portal_output(
    json: &serde_json::Value,
    before: &HashSet<String>,
) -> Option<String> {
    let outputs = json.get("outputs")?.as_array()?;
    // 1) Salida habilitada nueva que no existía antes de abrir el portal.
    for o in outputs {
        let enabled = kscreen_output_is_enabled(o);
        let rep = o.get("replicationSource").and_then(|v| v.as_i64()).unwrap_or(0);
        let name = o.get("name").and_then(|v| v.as_str()).unwrap_or("");
        if enabled && rep == 0 && !before.contains(name) && !name.is_empty() {
            return Some(name.to_string());
        }
    }
    // 2) Respaldo: cualquier salida Virtual-* activa no espejada.
    for o in outputs {
        let enabled = kscreen_output_is_enabled(o);
        let rep = o.get("replicationSource").and_then(|v| v.as_i64()).unwrap_or(0);
        let name = o.get("name").and_then(|v| v.as_str()).unwrap_or("");
        if enabled && rep == 0 && name.starts_with("Virtual-") {
            return Some(name.to_string());
        }
    }
    None
}

fn list_session_output_names(session: LinuxSession) -> HashSet<String> {
    let mut names = HashSet::new();
    match session {
        LinuxSession::KdeWayland => {
            if let Ok(out) = Command::new("kscreen-doctor").arg("-j").output()
                && let Ok(json) = serde_json::from_slice::<serde_json::Value>(&out.stdout)
                    && let Some(outputs) = json.get("outputs").and_then(|v| v.as_array()) {
                        for o in outputs {
                            if kscreen_output_is_enabled(o)
                                && let Some(n) = o.get("name").and_then(|v| v.as_str()) {
                                    names.insert(n.to_string());
                                }
                        }
                    }
        }
        LinuxSession::Hyprland => {
            for (n, _) in query_hyprland_monitors() {
                names.insert(n);
            }
        }
        LinuxSession::Sway => {
            for (n, _) in query_sway_outputs() {
                names.insert(n);
            }
        }
        LinuxSession::Wlroots => {
            for (n, _) in query_wlrrandr_outputs() {
                names.insert(n);
            }
        }
        _ => {}
    }
    names
}

fn find_portal_output_now(session: LinuxSession, before: &HashSet<String>) -> Option<String> {
    match session {
        LinuxSession::KdeWayland => {
            let out = Command::new("kscreen-doctor").arg("-j").output().ok()?;
            let json = serde_json::from_slice::<serde_json::Value>(&out.stdout).ok()?;
            find_kscreen_portal_output(&json, before)
        }
        LinuxSession::Hyprland | LinuxSession::Sway | LinuxSession::Wlroots => {
            let current = list_session_output_names(session);
            current
                .iter()
                .find(|n| !before.contains(*n))
                .cloned()
                .or_else(|| {
                    current
                        .into_iter()
                        .find(|n| n.starts_with("HEADLESS-") || n.starts_with("Virtual-"))
                })
        }
        _ => None,
    }
}

fn detect_new_virtual_output(session: LinuxSession, before: &HashSet<String>) -> String {
    if matches!(
        session,
        LinuxSession::KdeWayland
            | LinuxSession::Hyprland
            | LinuxSession::Sway
            | LinuxSession::Wlroots
    ) {
        for _ in 0..8 {
            if let Some(name) = find_portal_output_now(session, before) {
                return name;
            }
            thread::sleep(Duration::from_millis(80));
        }
    }
    format!("Virtual-{VIRTUAL_MONITOR_NAME}")
}

fn position_wlroots_output(
    session: LinuxSession,
    output_name: &str,
    layout: DesktopLayout,
) {
    match session {
        LinuxSession::Hyprland => {
            let arg = format!(
                "{output_name},{}x{}@60,{}x{},1",
                layout.virt_w, layout.virt_h, layout.virt_x, layout.virt_y
            );
            let _ = Command::new("hyprctl")
                .args(["keyword", "monitor", &arg])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
        LinuxSession::Sway => {
            let _ = Command::new("swaymsg")
                .args([
                    "output",
                    output_name,
                    "mode",
                    &format!("{}x{}", layout.virt_w, layout.virt_h),
                    "position",
                    &layout.virt_x.to_string(),
                    &layout.virt_y.to_string(),
                ])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
        LinuxSession::Wlroots => {
            let _ = Command::new("wlr-randr")
                .args([
                    "--output",
                    output_name,
                    "--pos",
                    &format!("{},{}", layout.virt_x, layout.virt_y),
                ])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
        _ => {}
    }
}

fn create_wlroots_headless(
    session: LinuxSession,
    width: u32,
    height: u32,
    pos: DisplayPosition,
) -> Result<(WlrootsHeadless, String), String> {
    let before = list_session_output_names(session);
    match session {
        LinuxSession::Hyprland => {
            let st = Command::new("hyprctl")
                .args(["output", "create", "headless"])
                .status()
                .map_err(|e| format!("hyprctl falló: {e}"))?;
            if !st.success() {
                return Err("hyprctl output create headless falló".to_string());
            }
            thread::sleep(Duration::from_millis(200));
            let name = find_portal_output_now(session, &before)
                .ok_or("no apareció salida HEADLESS en Hyprland")?;
            let layout = compute_target_layout(session, width, height, &name, pos);
            position_wlroots_output(session, &name, layout);
            Ok((WlrootsHeadless::Hyprland(name.clone()), name))
        }
        LinuxSession::Sway => {
            let st = Command::new("swaymsg")
                .arg("create_output")
                .status()
                .map_err(|e| format!("swaymsg falló: {e}"))?;
            if !st.success() {
                return Err("swaymsg create_output falló".to_string());
            }
            thread::sleep(Duration::from_millis(200));
            let name = find_portal_output_now(session, &before)
                .ok_or("no apareció salida HEADLESS en Sway")?;
            let layout = compute_target_layout(session, width, height, &name, pos);
            position_wlroots_output(session, &name, layout);
            Ok((WlrootsHeadless::Sway(name.clone()), name))
        }
        _ => Err("compositor wlroots sin creación headless automática".to_string()),
    }
}

fn cleanup_wlroots_headless(h: &WlrootsHeadless) {
    match h {
        WlrootsHeadless::Hyprland(name) => {
            let _ = Command::new("hyprctl")
                .args(["output", "remove", name])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
        WlrootsHeadless::Sway(name) => {
            let _ = Command::new("swaymsg")
                .args(["output", name, "unplug"])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }
}

impl VirtualDisplay {
    pub fn spawn(
        width: u32,
        height: u32,
        pos: DisplayPosition,
        exclude_devices: &[String],
    ) -> Result<Self, String> {
        let session = detect_session();
        if session == LinuxSession::X11 {
            return Self::spawn_x11(width, height, pos, exclude_devices);
        }

        // Wayland: intenta portal VIRTUAL (types=4) en KDE/GNOME/wlroots;
        // si falla en wlroots, intenta salida headless + portal MONITOR (types=1);
        // en KDE mantiene respaldo automático a krfb-virtualmonitor.
        match Self::spawn_portal_inner(session, width, height, pos, 4u32, None, None) {
            Ok(vm) if !exclude_devices.contains(&vm.output_name) => Ok(vm),
            Ok(vm) => {
                drop(vm);
                if session == LinuxSession::KdeWayland {
                    Self::spawn_krfb(width, height, pos, exclude_devices)
                } else {
                    Err("no se pudo crear un monitor virtual distinto vía portal".to_string())
                }
            }
            Err(portal_err) => {
                if matches!(session, LinuxSession::Hyprland | LinuxSession::Sway)
                    && let Ok((headless, out_name)) =
                        create_wlroots_headless(session, width, height, pos)
                    {
                        match Self::spawn_portal_inner(
                            session,
                            width,
                            height,
                            pos,
                            1u32,
                            Some(headless.clone()),
                            Some(out_name),
                        ) {
                            Ok(vm) => return Ok(vm),
                            Err(e) => {
                                cleanup_wlroots_headless(&headless);
                                return Err(format!(
                                    "portal wlroots falló tras crear salida headless: {e}"
                                ));
                            }
                        }
                    }
                if session == LinuxSession::KdeWayland {
                    eprintln!(
                        "Aviso: portal ScreenCast no disponible ({portal_err}); usando respaldo krfb-virtualmonitor"
                    );
                    Self::spawn_krfb(width, height, pos, exclude_devices)
                } else {
                    Err(format!(
                        "portal ScreenCast ({session:?}) no disponible: {portal_err}"
                    ))
                }
            }
        }
    }

    pub fn spawn_portal(width: u32, height: u32, pos: DisplayPosition) -> Result<Self, String> {
        let session = detect_session();
        Self::spawn_portal_inner(session, width, height, pos, 4u32, None, None)
    }

    fn spawn_portal_inner(
        session: LinuxSession,
        width: u32,
        height: u32,
        pos: DisplayPosition,
        source_types: u32,
        headless: Option<WlrootsHeadless>,
        known_output: Option<String>,
    ) -> Result<Self, String> {
        let before_outputs = list_session_output_names(session);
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

        // types=4 (VIRTUAL) o types=1 (MONITOR para wlroots headless), cursor_mode=2 (Embedded)
        let saved_token = if source_types == 4 {
            load_portal_token()
        } else {
            None
        };
        let tok_sel = format!("jmd_sel_{}", &generate_ephemeral_password()[..12]);
        let mut opts_sel: HashMap<&str, Value<'_>> = HashMap::new();
        opts_sel.insert("handle_token", Value::from(tok_sel.as_str()));
        opts_sel.insert("types", Value::from(source_types));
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
            return Err(format!(
                "SelectSources(types={source_types}, Embedded) falló (code={code})"
            ));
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

        if source_types == 4
            && let Some(val) = res_start.get("restore_token")
                && let Ok(rt) = val.try_clone().and_then(String::try_from)
                    && !rt.is_empty() {
                        save_portal_token(&rt);
                    }

        let streams_val = res_start
            .get("streams")
            .ok_or("Start no devolvió streams")?
            .try_clone()
            .map_err(|e| format!("streams inválido: {e}"))?;
        let streams: Vec<(u32, HashMap<String, OwnedValue>)> =
            Vec::try_from(streams_val).map_err(|e| format!("formato de streams inválido: {e}"))?;
        let (node_id, stream_props) = streams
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

        let output_name =
            known_output.unwrap_or_else(|| detect_new_virtual_output(session, &before_outputs));
        let mut layout = compute_target_layout(session, width, height, &output_name, pos);

        // GNOME Wayland (Mutter) reporta posición y tamaño reales en `stream_props`.
        if session == LinuxSession::GnomeWayland {
            let stream_pos = stream_props
                .get("position")
                .and_then(|v| v.try_clone().ok())
                .and_then(|v| <(i32, i32)>::try_from(v).ok());
            let stream_size = stream_props
                .get("size")
                .and_then(|v| v.try_clone().ok())
                .and_then(|v| <(i32, i32)>::try_from(v).ok());
            if let (Some((px, py)), Some((sw, sh))) = (stream_pos, stream_size)
                && sw > 0 && sh > 0 {
                    layout.virt_x = px;
                    layout.virt_y = py;
                    layout.virt_w = sw;
                    layout.virt_h = sh;
                }
        }

        println!(
            "Portal VIRTUAL activo ({session:?}): output={output_name}, node_id={node_id} (cursor embebido)"
        );

        Ok(Self {
            session,
            backend: VirtualBackend::Portal {
                conn,
                session_path,
                pw_fd,
                node_id,
                headless,
            },
            output_name,
            before_outputs,
            req_w: width,
            req_h: height,
            pos,
            layout,
        })
    }

    pub fn spawn_x11(
        width: u32,
        height: u32,
        pos: DisplayPosition,
        exclude_devices: &[String],
    ) -> Result<Self, String> {
        let out = Command::new("xrandr")
            .arg("--query")
            .output()
            .map_err(|e| format!("no se pudo ejecutar xrandr: {e}"))?;
        if !out.status.success() {
            return Err("xrandr --query falló".to_string());
        }
        let parsed = parse_xrandr_outputs(&String::from_utf8_lossy(&out.stdout));
        let output_name = find_x11_virtual_output(&parsed, exclude_devices).ok_or_else(|| {
            "no se encontró salida virtual X11 disponible (VIRTUAL* o driver evdi); habilita evdi, intel VirtualHeads o xserver-xorg-video-dummy".to_string()
        })?;

        let others: Vec<(i32, i32, i32, i32)> = parsed
            .iter()
            .filter(|o| o.name != output_name)
            .filter_map(|o| o.rect)
            .collect();
        let layout = compute_layout_from_rects(&others, width, height, pos);
        let (mode_name, params) = generate_x11_modeline(width, height)?;
        apply_x11_mode(&output_name, &mode_name, &params, layout.virt_x, layout.virt_y)?;
        println!(
            "Monitor virtual X11 activo: output={output_name}, mode={mode_name}, pos={}x{}",
            layout.virt_x, layout.virt_y
        );

        Ok(Self {
            session: LinuxSession::X11,
            backend: VirtualBackend::X11 {
                output_name: output_name.clone(),
                mode_name,
                x: layout.virt_x,
                y: layout.virt_y,
                w: width,
                h: height,
            },
            output_name,
            before_outputs: HashSet::new(),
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
                let layout = compute_target_layout(
                    LinuxSession::KdeWayland,
                    width,
                    height,
                    &output_name,
                    pos,
                );
                return Ok(Self {
                    session: LinuxSession::KdeWayland,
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
        if let VirtualBackend::X11 { x, y, w, h, .. } = &self.backend {
            let x2 = (x + *w as i32 - 1).max(*x);
            let y2 = (y + *h as i32 - 1).max(*y);
            let sw_flip = if rotate_90 {
                "videoflip method=counterclockwise ! "
            } else {
                ""
            };
            let base = format!(
                "ximagesrc xid=0 startx={x} starty={y} endx={x2} endy={y2} use-damage=false show-pointer=true ! \
                 videoconvert ! {sw_flip}videoscale ! "
            );
            return if let Some(fmt) = download_format {
                format!(
                    "{base}video/x-raw,format={fmt},width={enc_w},height={enc_h} ! queue max-size-buffers=2 leaky=downstream"
                )
            } else {
                format!(
                    "{base}glupload ! video/x-raw(memory:GLMemory),format=RGBA,width={enc_w},height={enc_h} ! queue max-size-buffers=2 leaky=downstream"
                )
            };
        }

        if let VirtualBackend::Portal { pw_fd, node_id, .. } = &self.backend {
            let (src_w, src_h) = if rotate_90 { (enc_h, enc_w) } else { (enc_w, enc_h) };
            let sw_flip = if rotate_90 {
                "videoflip method=counterclockwise ! "
            } else {
                ""
            };
            // Sin OpenGL en Portal: evita doble ida/vuelta Intel EGL -> CPU glReadPixels -> CUDA en sistemas híbridos.
            let base = format!(
                "pipewiresrc fd={} path={} keepalive-time={keepalive_ms} do-timestamp=true \
                 stream-properties=\"props,node.dont-fallback=(boolean)true,node.dont-reconnect=(boolean)true\" ! \
                 video/x-raw ! videoscale ! video/x-raw,width={src_w},height={src_h} ! {sw_flip}",
                pw_fd.as_raw_fd(),
                node_id
            );
            return if let Some(fmt) = download_format {
                format!(
                    "{base}videoconvert ! video/x-raw,format={fmt} ! queue max-size-buffers=2 leaky=downstream"
                )
            } else {
                format!("{base}queue max-size-buffers=2 leaky=downstream")
            };
        }

        // Evita que WirePlumber haga fallback a la webcam si el nodo PipeWire desaparece.
        let base = match &self.backend {
            VirtualBackend::Krfb { pw_serial, .. } => format!(
                "pipewiresrc target-object={pw_serial} keepalive-time={keepalive_ms} do-timestamp=true \
                 stream-properties=\"props,node.dont-fallback=(boolean)true,node.dont-reconnect=(boolean)true\" ! \
                 glupload ! {flip}"
            ),
            VirtualBackend::Portal { .. } | VirtualBackend::X11 { .. } => unreachable!(),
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
            VirtualBackend::X11 { .. } => 0,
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
        let session = self.session;
        match &mut self.backend {
            VirtualBackend::Portal { .. } => {
                self.req_w = width;
                self.req_h = height;
                self.pos = pos;
                self.layout = compute_target_layout(session, width, height, &self.output_name, pos);
                self.align_and_wake();
                Ok(())
            }
            VirtualBackend::X11 {
                output_name,
                mode_name,
                x,
                y,
                w,
                h,
            } => {
                let layout = compute_target_layout(session, width, height, output_name, pos);
                let (new_mode, params) = generate_x11_modeline(width, height)?;
                apply_x11_mode(output_name, &new_mode, &params, layout.virt_x, layout.virt_y)?;
                *mode_name = new_mode;
                *x = layout.virt_x;
                *y = layout.virt_y;
                *w = width;
                *h = height;
                self.req_w = width;
                self.req_h = height;
                self.pos = pos;
                self.layout = layout;
                Ok(())
            }
            VirtualBackend::Krfb { .. } => {
                Err("krfb-virtualmonitor requiere recrear la sesión".to_string())
            }
        }
    }

    pub fn is_alive(&mut self) -> bool {
        match &mut self.backend {
            VirtualBackend::Portal { .. } | VirtualBackend::X11 { .. } => true,
            VirtualBackend::Krfb { child, .. } => matches!(child.try_wait(), Ok(None)),
        }
    }

    pub fn align_and_wake(&self) {
        let session = self.session;
        if matches!(
            session,
            LinuxSession::X11 | LinuxSession::GnomeWayland | LinuxSession::OtherWayland
        ) {
            return;
        }
        let layout = self.layout;
        let fallback_name = self.output_name.clone();
        let before = self.before_outputs.clone();
        let pos = self.pos;
        let is_portal = matches!(self.backend, VirtualBackend::Portal { .. });
        thread::spawn(move || {
            let mut out_name = fallback_name;
            if is_portal {
                for _ in 0..20 {
                    if let Some(found) = find_portal_output_now(session, &before) {
                        out_name = found;
                        break;
                    }
                    thread::sleep(Duration::from_millis(100));
                }
            } else {
                thread::sleep(Duration::from_millis(250));
            }
            let target = compute_target_layout(
                session,
                layout.virt_w as u32,
                layout.virt_h as u32,
                &out_name,
                pos,
            );
            if session == LinuxSession::KdeWayland {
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
                match bind_kwin_touchscreen_output("jmultidisplay-touch", &out_name) {
                    Some(ev) => println!("Input táctil vinculado en KWin: {ev} -> {out_name}"),
                    None => eprintln!("Aviso: no se pudo vincular el input táctil a {out_name} en KWin"),
                }
            } else {
                position_wlroots_output(session, &out_name, target);
            }
        });
    }
}

impl Drop for VirtualDisplay {
    fn drop(&mut self) {
        match &mut self.backend {
            VirtualBackend::Portal {
                conn,
                session_path,
                headless,
                ..
            } => {
                let _ = conn.call_method(
                    Some("org.freedesktop.portal.Desktop"),
                    session_path.as_str(),
                    Some("org.freedesktop.portal.Session"),
                    "Close",
                    &(),
                );
                if let Some(h) = headless {
                    cleanup_wlroots_headless(h);
                }
            }
            VirtualBackend::Krfb { child, .. } => {
                let _ = child.kill();
                let _ = child.wait();
            }
            VirtualBackend::X11 { output_name, .. } => {
                let _ = Command::new("xrandr")
                    .args(["--output", output_name, "--off"])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
            }
        }
    }
}

fn compute_layout_from_rects(
    others: &[(i32, i32, i32, i32)],
    virt_w: u32,
    virt_h: u32,
    pos: DisplayPosition,
) -> DesktopLayout {
    let mut min_x = i32::MAX;
    let mut min_y = i32::MAX;
    let mut max_right = i32::MIN;
    let mut max_bottom = i32::MIN;
    let mut found_other = false;

    for &(x, y, w, h) in others {
        if w > 0 && h > 0 {
            found_other = true;
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_right = max_right.max(x + w);
            max_bottom = max_bottom.max(y + h);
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

fn collect_other_rects(session: LinuxSession, virt_name: &str) -> Vec<(i32, i32, i32, i32)> {
    let mut rects = Vec::new();
    match session {
        LinuxSession::KdeWayland => {
            if let Ok(out) = Command::new("kscreen-doctor").arg("-j").output()
                && let Ok(json) = serde_json::from_slice::<serde_json::Value>(&out.stdout)
                    && let Some(outputs) = json.get("outputs").and_then(|v| v.as_array()) {
                        for o in outputs {
                            let enabled = kscreen_output_is_enabled(o);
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
                                rects.push((x, y, w, h));
                            }
                        }
                    }
        }
        LinuxSession::X11 => {
            if let Ok(out) = Command::new("xrandr").arg("--query").output() {
                for o in parse_xrandr_outputs(&String::from_utf8_lossy(&out.stdout)) {
                    if o.name != virt_name
                        && let Some(r) = o.rect {
                            rects.push(r);
                        }
                }
            }
        }
        LinuxSession::Hyprland => {
            for (n, r) in query_hyprland_monitors() {
                if n != virt_name {
                    rects.push(r);
                }
            }
        }
        LinuxSession::Sway => {
            for (n, r) in query_sway_outputs() {
                if n != virt_name {
                    rects.push(r);
                }
            }
        }
        LinuxSession::Wlroots => {
            for (n, r) in query_wlrrandr_outputs() {
                if n != virt_name {
                    rects.push(r);
                }
            }
        }
        LinuxSession::GnomeWayland | LinuxSession::OtherWayland => {}
    }
    rects
}

fn compute_target_layout(
    session: LinuxSession,
    virt_w: u32,
    virt_h: u32,
    virt_name: &str,
    pos: DisplayPosition,
) -> DesktopLayout {
    let others = collect_other_rects(session, virt_name);
    compute_layout_from_rects(&others, virt_w, virt_h, pos)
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
        if let Ok(content) = fs::read_to_string(&name_path)
            && content.trim() == device_name
                && let Ok(subs) = fs::read_dir(entry.path()) {
                    for sub in subs.flatten() {
                        if let Some(s) = sub.file_name().to_str()
                            && s.starts_with("event") {
                                return Some(s.to_string());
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

fn bind_x11_touchscreen_output(device_name: &str, output_name: &str) -> bool {
    for _ in 0..10 {
        let ok = Command::new("xinput")
            .args(["map-to-output", device_name, output_name])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if ok {
            return true;
        }
        thread::sleep(Duration::from_millis(100));
    }
    false
}

fn bind_wlroots_touchscreen_output(session: LinuxSession, output_name: &str) -> bool {
    match session {
        LinuxSession::Sway => Command::new("swaymsg")
            .args(["input", "4660:22137:jmultidisplay-touch", "map_to_output", output_name])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false),
        LinuxSession::Hyprland => Command::new("hyprctl")
            .args([
                "keyword",
                "device[jmultidisplay-touch]:output",
                output_name,
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false),
        _ => false,
    }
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
        let session = detect_session();
        match mode {
            InputMode::Touch => {
                let touch = UinputTouchscreen::new()?;
                let desc = match session {
                    LinuxSession::KdeWayland => {
                        match bind_kwin_touchscreen_output("jmultidisplay-touch", output_name) {
                            Some(ev) => format!(
                                "pantalla táctil multitáctil (/dev/uinput {ev} -> {output_name})"
                            ),
                            None => format!(
                                "pantalla táctil multitáctil (/dev/uinput; aviso: no se pudo asociar a {output_name} en KWin)"
                            ),
                        }
                    }
                    LinuxSession::X11 => {
                        if bind_x11_touchscreen_output("jmultidisplay-touch", output_name) {
                            format!("pantalla táctil multitáctil (/dev/uinput + xinput -> {output_name})")
                        } else {
                            format!("pantalla táctil multitáctil (/dev/uinput; aviso: xinput map-to-output {output_name} falló)")
                        }
                    }
                    LinuxSession::Sway | LinuxSession::Hyprland => {
                        if bind_wlroots_touchscreen_output(session, output_name) {
                            format!("pantalla táctil multitáctil (/dev/uinput -> {output_name})")
                        } else {
                            format!("pantalla táctil multitáctil (/dev/uinput; sin mapeo automático en {session:?})")
                        }
                    }
                    _ => format!(
                        "pantalla táctil multitáctil (/dev/uinput creado; {session:?})"
                    ),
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

fn autostart_desktop_path() -> Option<std::path::PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".config")))?;
    Some(base.join("autostart").join("jmultidisplay.desktop"))
}

pub fn is_autostart_enabled() -> bool {
    autostart_desktop_path().is_some_and(|p| p.is_file())
}

pub fn set_autostart_enabled(enable: bool) -> Result<(), String> {
    let path = autostart_desktop_path()
        .ok_or_else(|| "no se pudo resolver el directorio ~/.config/autostart".to_string())?;
    if enable {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("no se pudo crear {}: {e}", parent.display()))?;
        }
        let exe = std::env::current_exe()
            .and_then(std::fs::canonicalize)
            .map_err(|e| format!("no se pudo resolver el ejecutable actual: {e}"))?;
        let escaped = exe.to_string_lossy().replace('"', "\\\"");
        let content = format!(
            "[Desktop Entry]\nType=Application\nName=JMultiDisplay\nExec=\"{escaped}\" --gui --minimized\nIcon=jmultidisplay\nTerminal=false\nX-GNOME-Autostart-enabled=true\n"
        );
        std::fs::write(&path, content)
            .map_err(|e| format!("no se pudo escribir {}: {e}", path.display()))?;
    } else if path.exists() {
        std::fs::remove_file(&path)
            .map_err(|e| format!("no se pudo eliminar {}: {e}", path.display()))?;
    }
    Ok(())
}

#[allow(dead_code)]
fn _path_unused(_: &Path) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_linux_sessions_from_env() {
        assert_eq!(
            detect_session_from_env(Some("wayland"), Some("wayland-0"), None, Some("KDE"), None, None),
            LinuxSession::KdeWayland
        );
        assert_eq!(
            detect_session_from_env(Some("wayland"), Some("wayland-0"), None, Some("GNOME"), None, None),
            LinuxSession::GnomeWayland
        );
        assert_eq!(
            detect_session_from_env(
                Some("wayland"),
                Some("wayland-1"),
                None,
                Some("Hyprland"),
                Some("abc"),
                None
            ),
            LinuxSession::Hyprland
        );
        assert_eq!(
            detect_session_from_env(
                Some("wayland"),
                Some("wayland-1"),
                None,
                Some("sway"),
                None,
                Some("/run/user/1000/sway-ipc.sock")
            ),
            LinuxSession::Sway
        );
        assert_eq!(
            detect_session_from_env(Some("x11"), None, Some(":0"), Some("XFCE"), None, None),
            LinuxSession::X11
        );
    }

    #[test]
    fn parses_xrandr_outputs_and_finds_virtual_output() {
        let sample = "\
Screen 0: minimum 320 x 200, current 1920 x 1080, maximum 16384 x 16384
eDP-1 connected primary 1920x1080+0+0 (normal left inverted right x axis y axis) 309mm x 174mm
   1920x1080     60.00*+
HDMI-1 disconnected (normal left inverted right x axis y axis)
VIRTUAL1 disconnected (normal left inverted right x axis y axis)
";
        let parsed = parse_xrandr_outputs(sample);
        assert_eq!(parsed.len(), 3);
        assert_eq!(parsed[0].rect, Some((0, 0, 1920, 1080)));
        assert!(parsed[0].active);
        assert_eq!(find_x11_virtual_output(&parsed, &[]), Some("VIRTUAL1".to_string()));
        assert_eq!(
            find_x11_virtual_output(&parsed, &["VIRTUAL1".to_string()]),
            None
        );
    }

    #[test]
    fn computes_layout_for_all_four_positions() {
        let others = vec![(0, 0, 1920, 1080)];
        let r = compute_layout_from_rects(&others, 1736, 1088, DisplayPosition::Right);
        assert_eq!((r.virt_x, r.virt_y, r.total_w, r.total_h), (1920, 0, 3656, 1088));

        let l = compute_layout_from_rects(&others, 1736, 1088, DisplayPosition::Left);
        assert_eq!((l.virt_x, l.virt_y, l.total_w, l.total_h), (-1736, 0, 3656, 1088));

        let t = compute_layout_from_rects(&others, 1736, 1088, DisplayPosition::Top);
        assert_eq!((t.virt_x, t.virt_y, t.total_w, t.total_h), (0, -1088, 1920, 2168));

        let b = compute_layout_from_rects(&others, 1736, 1088, DisplayPosition::Bottom);
        assert_eq!((b.virt_x, b.virt_y, b.total_w, b.total_h), (0, 1080, 1920, 2168));
    }

    #[test]
    fn detects_plasma6_portal_output_without_enabled_field() {
        let json: serde_json::Value = serde_json::json!({
            "outputs": [
                {
                    "name": "Virtual-virtual-xdp-kde-org.kde.konsole",
                    "connected": true,
                    "replicationSource": 0,
                    "pos": {"x": 1920, "y": 0},
                    "size": {"width": 1088, "height": 1736}
                },
                {
                    "name": "Virtual-1",
                    "connected": true,
                    "enabled": false,
                    "replicationSource": 3,
                    "pos": {"x": 1920, "y": 0},
                    "size": {"width": 1024, "height": 768}
                },
                {
                    "name": "eDP-1",
                    "connected": true,
                    "enabled": true,
                    "replicationSource": 0,
                    "pos": {"x": 0, "y": 0},
                    "size": {"width": 1920, "height": 1080}
                }
            ]
        });
        let mut before = HashSet::new();
        before.insert("eDP-1".to_string());
        assert_eq!(
            find_kscreen_portal_output(&json, &before),
            Some("Virtual-virtual-xdp-kde-org.kde.konsole".to_string())
        );
    }
}
