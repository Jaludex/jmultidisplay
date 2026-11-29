use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::net::TcpListener;
use std::os::fd::AsRawFd;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use protocol::{InputAction, InputPayload};

const VIRTUAL_MONITOR_NAME: &str = "jmultidisplay";

static STOP_FLAG: Option<&'static AtomicBool> = None;
static mut STOP_PTR: Option<&'static AtomicBool> = None;

unsafe extern "C" {
    fn signal(sig: i32, handler: extern "C" fn(i32)) -> usize;
    fn ioctl(fd: i32, req: u64, ...) -> i32;
}

extern "C" fn on_signal(_sig: i32) {
    unsafe {
        if let Some(flag) = STOP_PTR {
            flag.store(true, Ordering::SeqCst);
        }
    }
}

pub fn install_signal_handlers(stop: &'static AtomicBool) {
    let _ = STOP_FLAG;
    unsafe {
        STOP_PTR = Some(stop);
        signal(2, on_signal);
        signal(15, on_signal);
    }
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

pub struct VirtualDisplay {
    child: Child,
    pw_serial: u64,
    pub layout: DesktopLayout,
}

impl VirtualDisplay {
    pub fn spawn(width: u32, height: u32) -> Result<Self, String> {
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

        // Fuerza modificador lineal (modifier=0) para evitar EGL_BAD_MATCH con DMABuf 4-tiled de Intel.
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
                let layout = compute_target_layout(width, height);
                return Ok(Self {
                    child,
                    pw_serial: serial,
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

    pub fn capture_source_desc(&self, keepalive_ms: u32, download_format: Option<&str>, rotate_90: bool) -> String {
        let flip = if rotate_90 {
            "glvideoflip method=counterclockwise ! "
        } else {
            ""
        };
        // Evita que WirePlumber haga fallback a la webcam si el nodo KWin desaparece.
        let base = format!(
            "pipewiresrc target-object={} keepalive-time={keepalive_ms} do-timestamp=true \
             stream-properties=\"props,node.dont-fallback=(boolean)true,node.dont-reconnect=(boolean)true\" ! \
             glupload ! {flip}",
            self.pw_serial
        );
        if let Some(fmt) = download_format {
            format!("{base}glcolorconvert ! gldownload ! video/x-raw,format={fmt} ! queue max-size-buffers=2 leaky=downstream")
        } else {
            format!("{base}queue max-size-buffers=2 leaky=downstream")
        }
    }

    pub fn pw_serial(&self) -> u64 {
        self.pw_serial
    }

    pub fn align_and_wake(&self) {
        let layout = self.layout;
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(250));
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
        });
    }
}

impl Drop for VirtualDisplay {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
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
    pub fn create(mode: InputMode, layout: DesktopLayout) -> Result<(Self, String), String> {
        match mode {
            InputMode::Touch => {
                let touch = UinputTouchscreen::new()?;
                let output_name = format!("Virtual-{VIRTUAL_MONITOR_NAME}");
                let desc = match bind_kwin_touchscreen_output("jmultidisplay-touch", &output_name) {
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
