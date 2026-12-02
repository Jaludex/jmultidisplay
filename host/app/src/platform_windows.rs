use std::collections::HashMap;
use std::env;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::mem::{size_of, zeroed};
use std::path::{Path, PathBuf};
use std::ptr::{self, null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};
use std::thread;
use std::time::Duration;

use protocol::{InputAction, InputPayload};
use windows_sys::core::GUID;
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
    DICD_GENERATE_ID, DIF_REGISTERDEVICE, DIF_REMOVE, INSTALLFLAG_FORCE, SP_DEVINFO_DATA,
    SPDRP_HARDWAREID, SetupDiCallClassInstaller, SetupDiCreateDeviceInfoList,
    SetupDiCreateDeviceInfoW, SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInfo,
    SetupDiGetClassDevsW, SetupDiGetDeviceRegistryPropertyW, SetupDiSetDeviceRegistryPropertyW,
    UpdateDriverForPlugAndPlayDevicesW,
};
use windows_sys::Win32::Foundation::{
    BOOL, ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, FALSE, GetLastError, INVALID_HANDLE_VALUE, LPARAM,
    POINT, POINTL, RECT, TRUE,
};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_SZ, RegCloseKey,
    RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
};
use windows_sys::Win32::Graphics::Gdi::{
    CDS_NORESET, CDS_UPDATEREGISTRY, ChangeDisplaySettingsExW, DEVMODEW, DISP_CHANGE_SUCCESSFUL,
    DISPLAY_DEVICE_ATTACHED_TO_DESKTOP, DISPLAY_DEVICEW, DM_BITSPERPEL, DM_DISPLAYFREQUENCY,
    DM_PELSHEIGHT, DM_PELSWIDTH, DM_POSITION, ENUM_CURRENT_SETTINGS, EnumDisplayDevicesW,
    EnumDisplayMonitors, EnumDisplaySettingsW, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO,
    MONITORINFOEXW,
};
use windows_sys::Win32::System::Console::{
    CTRL_BREAK_EVENT, CTRL_C_EVENT, CTRL_CLOSE_EVENT, SetConsoleCtrlHandler,
};
use windows_sys::Win32::UI::Controls::{
    CreateSyntheticPointerDevice, DestroySyntheticPointerDevice, HSYNTHETICPOINTERDEVICE,
    POINTER_FEEDBACK_DEFAULT, POINTER_TYPE_INFO, POINTER_TYPE_INFO_0,
};
use windows_sys::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP,
    MOUSEEVENTF_MOVE, MOUSEEVENTF_VIRTUALDESK, MOUSEINPUT, SendInput,
};
use windows_sys::Win32::UI::Input::Pointer::{
    InjectSyntheticPointerInput, POINTER_CHANGE_NONE, POINTER_FLAG_DOWN, POINTER_FLAG_INCONTACT,
    POINTER_FLAG_INRANGE, POINTER_FLAG_PRIMARY, POINTER_FLAG_UP, POINTER_FLAG_UPDATE,
    POINTER_INFO, POINTER_TOUCH_INFO,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, PT_TOUCH, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
    SM_YVIRTUALSCREEN, TOUCH_FLAG_NONE, TOUCH_MASK_CONTACTAREA,
};

const VDD_SETTINGS_PATH: &str = r"C:\VirtualDisplayDriver\vdd_settings.xml";
const MAX_TOUCH_CONTACTS: usize = 10;
const MTTVDD_HWID: &str = r"Root\MttVDD";
const AUTOSTART_REG_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const AUTOSTART_VALUE_NAME: &str = "JMultiDisplay";
const GUID_DEVCLASS_DISPLAY: GUID = GUID {
    data1: 0x4d36_e968,
    data2: 0xe325,
    data3: 0x11ce,
    data4: [0xbf, 0xc1, 0x08, 0x00, 0x2b, 0xe1, 0x03, 0x18],
};

static STOP_PTR: AtomicPtr<AtomicBool> = AtomicPtr::new(ptr::null_mut());

unsafe extern "system" fn on_console_ctrl(ctrl_type: u32) -> BOOL {
    if matches!(
        ctrl_type,
        CTRL_C_EVENT | CTRL_BREAK_EVENT | CTRL_CLOSE_EVENT
    ) {
        let p = STOP_PTR.load(Ordering::Acquire);
        if !p.is_null() {
            // SAFETY: `install_signal_handlers` solo guarda referencias `&'static AtomicBool`.
            unsafe {
                (*p).store(true, Ordering::SeqCst);
            }
        }
        return TRUE;
    }
    FALSE
}

pub fn install_signal_handlers(stop: &'static AtomicBool) {
    // Asegura coordenadas físicas consistentes entre GDI, DXGI y Pointer/SendInput en pantallas con escala DPI.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    STOP_PTR.store(stop as *const AtomicBool as *mut AtomicBool, Ordering::Release);
    unsafe {
        let _ = SetConsoleCtrlHandler(Some(on_console_ctrl), TRUE);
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

use crate::DisplayPosition;

pub struct VirtualDisplay {
    device_name: String,
    device_wide: Vec<u16>,
    hmonitor: usize,
    pos: DisplayPosition,
    pub layout: DesktopLayout,
}

fn utf16_to_string(buf: &[u16]) -> String {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len])
}

fn to_wide_z(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Inserta la resolución solicitada en `vdd_settings.xml` si no está presente y garantiza `<count>` >= `min_count`.
fn ensure_vdd_resolution(
    xml: &str,
    width: u32,
    height: u32,
    min_count: u32,
) -> Option<String> {
    let mut updated = xml.to_string();
    let mut changed = false;

    if let (Some(s), Some(e)) = (updated.find("<count>"), updated.find("</count>")) {
        let start = s + "<count>".len();
        if start <= e
            && let Ok(cur) = updated[start..e].trim().parse::<u32>()
            && cur < min_count
        {
            updated.replace_range(start..e, &min_count.to_string());
            changed = true;
        }
    }

    let w_tag = format!("<width>{width}</width>");
    let h_tag = format!("<height>{height}</height>");
    let has_res = updated
        .split("<resolution>")
        .skip(1)
        .filter_map(|blk| blk.split("</resolution>").next())
        .any(|blk| blk.contains(&w_tag) && blk.contains(&h_tag));

    if !has_res
        && let Some(idx) = updated.rfind("</resolutions>")
    {
        let entry = format!(
            "    <resolution>\r\n      <width>{width}</width>\r\n      <height>{height}</height>\r\n      <refresh_rate>60</refresh_rate>\r\n    </resolution>\r\n  "
        );
        updated.insert_str(idx, &entry);
        changed = true;
    }

    changed.then_some(updated)
}

fn maybe_update_vdd_settings(width: u32, height: u32, min_count: u32) -> bool {
    let path = Path::new(VDD_SETTINGS_PATH);
    let Ok(xml) = fs::read_to_string(path) else {
        return false;
    };
    if let Some(new_xml) = ensure_vdd_resolution(&xml, width, height, min_count) {
        match fs::write(path, new_xml) {
            Ok(()) => {
                thread::sleep(Duration::from_millis(250));
                return true;
            }
            Err(e) => eprintln!("Aviso: no se pudo actualizar {VDD_SETTINGS_PATH}: {e}"),
        }
    }
    false
}

fn is_vdd_adapter(device_string: &str) -> bool {
    let lower = device_string.to_ascii_lowercase();
    lower.contains("virtual display") || lower.contains("mttvdd") || lower.contains("iddsample")
}

fn find_vdd_device(exclude: &[String]) -> Option<(String, Vec<u16>)> {
    let mut i = 0u32;
    loop {
        let mut dd: DISPLAY_DEVICEW = unsafe { zeroed() };
        dd.cb = size_of::<DISPLAY_DEVICEW>() as u32;
        if unsafe { EnumDisplayDevicesW(null(), i, &mut dd, 0) } == 0 {
            break;
        }
        let dev_str = utf16_to_string(&dd.DeviceString);
        if is_vdd_adapter(&dev_str) {
            let dev_name = utf16_to_string(&dd.DeviceName);
            if !exclude.iter().any(|ex| ex.eq_ignore_ascii_case(&dev_name)) {
                let wide = to_wide_z(&dev_name);
                return Some((dev_name, wide));
            }
        }
        i += 1;
    }
    None
}

fn compute_layout_from_rects(
    virt_w: u32,
    virt_h: u32,
    pos: DisplayPosition,
    others: &[(i32, i32, i32, i32)],
) -> DesktopLayout {
    let vw = virt_w as i32;
    let vh = virt_h as i32;
    let (min_x, min_y, max_right, max_bottom) = if others.is_empty() {
        (0, 0, 1920, 1080)
    } else {
        let mut min_x = i32::MAX;
        let mut min_y = i32::MAX;
        let mut max_r = i32::MIN;
        let mut max_b = i32::MIN;
        for &(x, y, w, h) in others {
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_r = max_r.max(x + w);
            max_b = max_b.max(y + h);
        }
        (min_x, min_y, max_r, max_b)
    };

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

fn compute_target_layout(
    virt_w: u32,
    virt_h: u32,
    virt_device: &str,
    pos: DisplayPosition,
) -> DesktopLayout {
    let mut others = Vec::new();
    let mut i = 0u32;
    loop {
        let mut dd: DISPLAY_DEVICEW = unsafe { zeroed() };
        dd.cb = size_of::<DISPLAY_DEVICEW>() as u32;
        if unsafe { EnumDisplayDevicesW(null(), i, &mut dd, 0) } == 0 {
            break;
        }
        i += 1;
        if (dd.StateFlags & DISPLAY_DEVICE_ATTACHED_TO_DESKTOP) == 0 {
            continue;
        }
        let dev_name = utf16_to_string(&dd.DeviceName);
        if dev_name.eq_ignore_ascii_case(virt_device) {
            continue;
        }
        let mut dm: DEVMODEW = unsafe { zeroed() };
        dm.dmSize = size_of::<DEVMODEW>() as u16;
        if unsafe { EnumDisplaySettingsW(dd.DeviceName.as_ptr(), ENUM_CURRENT_SETTINGS, &mut dm) }
            != 0
        {
            let p = unsafe { dm.Anonymous1.Anonymous2.dmPosition };
            let w = dm.dmPelsWidth as i32;
            let h = dm.dmPelsHeight as i32;
            if w > 0 && h > 0 {
                others.push((p.x, p.y, w, h));
            }
        }
    }
    compute_layout_from_rects(virt_w, virt_h, pos, &others)
}

fn apply_display_mode(
    device_wide: &[u16],
    x: i32,
    y: i32,
    w: u32,
    h: u32,
    hz: Option<u32>,
) -> i32 {
    let mut dm: DEVMODEW = unsafe { zeroed() };
    dm.dmSize = size_of::<DEVMODEW>() as u16;
    dm.dmFields = DM_PELSWIDTH | DM_PELSHEIGHT | DM_POSITION;
    dm.dmPelsWidth = w;
    dm.dmPelsHeight = h;
    dm.Anonymous1.Anonymous2.dmPosition = POINTL { x, y };
    if w > 0 && h > 0 {
        dm.dmFields |= DM_BITSPERPEL;
        dm.dmBitsPerPel = 32;
    }
    if let Some(freq) = hz {
        dm.dmFields |= DM_DISPLAYFREQUENCY;
        dm.dmDisplayFrequency = freq;
    }
    let rc = unsafe {
        ChangeDisplaySettingsExW(
            device_wide.as_ptr(),
            &dm,
            null_mut(),
            CDS_UPDATEREGISTRY | CDS_NORESET,
            null(),
        )
    };
    if rc != DISP_CHANGE_SUCCESSFUL {
        return rc;
    }
    unsafe { ChangeDisplaySettingsExW(null(), null(), null_mut(), 0, null()) }
}

struct MonitorSearch<'a> {
    target_device: &'a str,
    found: Option<usize>,
}

unsafe extern "system" fn enum_monitor_cb(
    hmon: HMONITOR,
    _hdc: HDC,
    _rect: *mut RECT,
    lparam: LPARAM,
) -> BOOL {
    let search = unsafe { &mut *(lparam as *mut MonitorSearch<'_>) };
    let mut info: MONITORINFOEXW = unsafe { zeroed() };
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    if unsafe { GetMonitorInfoW(hmon, &mut info as *mut MONITORINFOEXW as *mut MONITORINFO) } != 0 {
        let name = utf16_to_string(&info.szDevice);
        if name.eq_ignore_ascii_case(search.target_device) {
            search.found = Some(hmon as usize);
            return FALSE;
        }
    }
    TRUE
}

fn find_hmonitor(device_name: &str) -> Option<usize> {
    let mut search = MonitorSearch {
        target_device: device_name,
        found: None,
    };
    unsafe {
        EnumDisplayMonitors(
            null_mut(),
            null(),
            Some(enum_monitor_cb),
            &mut search as *mut MonitorSearch<'_> as LPARAM,
        );
    }
    search.found
}

fn has_display_mode(device_wide: &[u16], width: u32, height: u32) -> bool {
    let mut i = 0u32;
    loop {
        let mut dm: DEVMODEW = unsafe { zeroed() };
        dm.dmSize = size_of::<DEVMODEW>() as u16;
        if unsafe { EnumDisplaySettingsW(device_wide.as_ptr(), i, &mut dm) } == 0 {
            return false;
        }
        if dm.dmPelsWidth == width && dm.dmPelsHeight == height {
            return true;
        }
        i += 1;
    }
}

fn reload_vdd_driver() -> std::io::Result<()> {
    let mut pipe = OpenOptions::new()
        .read(true)
        .write(true)
        .open(r"\\.\pipe\MTTVirtualDisplayPipe")?;
    let payload: Vec<u8> = "RELOAD_DRIVER\0"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    pipe.write_all(&payload)?;
    pipe.flush()
}

fn ensure_mode_and_commit(
    device_name: &mut String,
    device_wide: &mut Vec<u16>,
    width: u32,
    height: u32,
    pos: DisplayPosition,
    min_count: u32,
    exclude: &[String],
) -> Result<(DesktopLayout, usize), String> {
    if !has_display_mode(device_wide, width, height) {
        maybe_update_vdd_settings(width, height, min_count);
        if let Err(e) = reload_vdd_driver() {
            eprintln!("Aviso: no se pudo recargar MttVDD vía pipe ({e})");
        } else {
            for _ in 0..30 {
                thread::sleep(Duration::from_millis(150));
                if let Some((name, wide)) = find_vdd_device(exclude)
                    && has_display_mode(&wide, width, height)
                {
                    *device_name = name;
                    *device_wide = wide;
                    break;
                }
            }
        }
    }

    let layout = compute_target_layout(width, height, device_name, pos);
    let mut rc = apply_display_mode(
        device_wide,
        layout.virt_x,
        layout.virt_y,
        width,
        height,
        Some(60),
    );
    if rc != DISP_CHANGE_SUCCESSFUL {
        rc = apply_display_mode(device_wide, layout.virt_x, layout.virt_y, width, height, None);
    }
    if rc != DISP_CHANGE_SUCCESSFUL {
        let hint = if !has_display_mode(device_wide, width, height) {
            " (el modo no aparece en MttVDD; verifica HKLM\\SOFTWARE\\MikeTheTech\\VirtualDisplayDriver\\VDDPATH)"
        } else {
            ""
        };
        return Err(format!(
            "ChangeDisplaySettingsExW falló para {device_name} ({width}x{height}): código {rc}{hint}"
        ));
    }

    for _ in 0..20 {
        if let Some(hm) = find_hmonitor(device_name) {
            return Ok((layout, hm));
        }
        thread::sleep(Duration::from_millis(50));
    }
    Err(format!(
        "no se pudo resolver HMONITOR para {device_name} tras activar el monitor virtual"
    ))
}

impl VirtualDisplay {
    pub fn spawn(
        width: u32,
        height: u32,
        pos: DisplayPosition,
        exclude_devices: &[String],
    ) -> Result<Self, String> {
        let min_count = (exclude_devices.len() + 1) as u32;
        let found = find_vdd_device(exclude_devices).or_else(|| {
            if maybe_update_vdd_settings(width, height, min_count) {
                let _ = reload_vdd_driver();
                for _ in 0..30 {
                    thread::sleep(Duration::from_millis(150));
                    if let Some(dev) = find_vdd_device(exclude_devices) {
                        return Some(dev);
                    }
                }
            }
            None
        });
        let (mut device_name, mut device_wide) = found.ok_or_else(|| {
            "no se encontró un adaptador Virtual Display Driver (MttVDD) libre; verifica que esté instalado e iniciado en Windows".to_string()
        })?;

        let (layout, hmonitor) = ensure_mode_and_commit(
            &mut device_name,
            &mut device_wide,
            width,
            height,
            pos,
            min_count,
            exclude_devices,
        )?;

        Ok(Self {
            device_name,
            device_wide,
            hmonitor,
            pos,
            layout,
        })
    }

    /// Reconfigura resolución/orientación o posición sin destruir el monitor virtual activo.
    pub fn reconfigure(
        &mut self,
        width: u32,
        height: u32,
        pos: DisplayPosition,
    ) -> Result<(), String> {
        let (layout, hmonitor) = ensure_mode_and_commit(
            &mut self.device_name,
            &mut self.device_wide,
            width,
            height,
            pos,
            1,
            &[],
        )?;
        self.layout = layout;
        self.hmonitor = hmonitor;
        self.pos = pos;
        Ok(())
    }

    pub fn position(&self) -> DisplayPosition {
        self.pos
    }

    pub fn capture_source_desc(
        &self,
        _keepalive_ms: u32,
        download_format: Option<&str>,
        rotate_90: bool,
        enc_w: u32,
        enc_h: u32,
    ) -> String {
        let fmt = download_format.unwrap_or("NV12");
        if rotate_90 {
            format!(
                "d3d11screencapturesrc monitor-handle={} show-cursor=true ! \
                 d3d11convert ! d3d11download ! video/x-raw,format={fmt} ! \
                 videoflip method=counterclockwise ! \
                 video/x-raw,width={enc_w},height={enc_h},framerate=60/1,format={fmt} ! \
                 queue max-size-buffers=2 leaky=downstream",
                self.hmonitor
            )
        } else {
            format!(
                "d3d11screencapturesrc monitor-handle={} show-cursor=true ! \
                 d3d11convert ! d3d11download ! \
                 video/x-raw,width={enc_w},height={enc_h},framerate=60/1,format={fmt} ! \
                 queue max-size-buffers=2 leaky=downstream",
                self.hmonitor
            )
        }
    }

    pub fn pw_serial(&self) -> u64 {
        self.hmonitor as u64
    }

    pub fn output_name(&self) -> &str {
        &self.device_name
    }

    pub fn size(&self) -> (u32, u32) {
        (self.layout.virt_w as u32, self.layout.virt_h as u32)
    }

    pub fn is_alive(&mut self) -> bool {
        let mut dm: DEVMODEW = unsafe { zeroed() };
        dm.dmSize = size_of::<DEVMODEW>() as u16;
        if unsafe { EnumDisplaySettingsW(self.device_wide.as_ptr(), ENUM_CURRENT_SETTINGS, &mut dm) }
            == 0
        {
            return false;
        }
        dm.dmPelsWidth > 0 && dm.dmPelsHeight > 0
    }

    pub fn align_and_wake(&self) {}
}

impl Drop for VirtualDisplay {
    fn drop(&mut self) {
        // Desacopla la pantalla virtual del escritorio al terminar la sesión para evitar ventanas huérfanas.
        let _ = apply_display_mode(&self.device_wide, 0, 0, 0, 0, None);
    }
}

fn norm_to_screen_px(x_norm: u32, y_norm: u32, layout: DesktopLayout) -> (i32, i32) {
    let x = layout.virt_x
        + ((i64::from(x_norm.min(65535)) * i64::from((layout.virt_w - 1).max(1)) + 32767)
            / 65535) as i32;
    let y = layout.virt_y
        + ((i64::from(y_norm.min(65535)) * i64::from((layout.virt_h - 1).max(1)) + 32767)
            / 65535) as i32;
    (x, y)
}

fn px_to_virtual_desktop_abs(
    px: i32,
    py: i32,
    vs_x: i32,
    vs_y: i32,
    vs_w: i32,
    vs_h: i32,
) -> (i32, i32) {
    let w_span = (vs_w - 1).max(1) as i64;
    let h_span = (vs_h - 1).max(1) as i64;
    let ax = (((i64::from(px - vs_x) * 65535) + w_span / 2) / w_span).clamp(0, 65535) as i32;
    let ay = (((i64::from(py - vs_y) * 65535) + h_span / 2) / h_span).clamp(0, 65535) as i32;
    (ax, ay)
}

fn make_touch_contact(pointer_id: u32, x: i32, y: i32, flags: u32) -> POINTER_TYPE_INFO {
    let mut pt: POINTER_TOUCH_INFO = unsafe { zeroed() };
    pt.pointerInfo = POINTER_INFO {
        pointerType: PT_TOUCH,
        pointerId: pointer_id,
        frameId: 0,
        pointerFlags: flags,
        sourceDevice: null_mut(),
        hwndTarget: null_mut(),
        ptPixelLocation: POINT { x, y },
        ptHimetricLocation: POINT { x: 0, y: 0 },
        ptPixelLocationRaw: POINT { x, y },
        ptHimetricLocationRaw: POINT { x: 0, y: 0 },
        dwTime: 0,
        historyCount: 0,
        InputData: 0,
        dwKeyStates: 0,
        PerformanceCount: 0,
        ButtonChangeType: POINTER_CHANGE_NONE,
    };
    pt.touchFlags = TOUCH_FLAG_NONE;
    pt.touchMask = TOUCH_MASK_CONTACTAREA;
    pt.rcContact = RECT {
        left: x - 2,
        top: y - 2,
        right: x + 2,
        bottom: y + 2,
    };
    pt.rcContactRaw = pt.rcContact;

    POINTER_TYPE_INFO {
        r#type: PT_TOUCH,
        Anonymous: POINTER_TYPE_INFO_0 { touchInfo: pt },
    }
}

pub enum InputInjector {
    Touch {
        device: usize,
        layout: DesktopLayout,
        active: HashMap<u8, (i32, i32)>,
    },
    Pointer {
        layout: DesktopLayout,
    },
}

impl InputInjector {
    pub fn create(
        mode: InputMode,
        layout: DesktopLayout,
        _output_name: &str,
    ) -> Result<(Self, String), String> {
        match mode {
            InputMode::Touch => {
                let dev = unsafe {
                    CreateSyntheticPointerDevice(
                        PT_TOUCH,
                        MAX_TOUCH_CONTACTS as u32,
                        POINTER_FEEDBACK_DEFAULT,
                    )
                };
                if dev.is_null() {
                    return Err("CreateSyntheticPointerDevice(PT_TOUCH) devolvió NULL".to_string());
                }
                Ok((
                    Self::Touch {
                        device: dev as usize,
                        layout,
                        active: HashMap::new(),
                    },
                    "Windows InjectSyntheticPointerInput (Multitáctil)".to_string(),
                ))
            }
            InputMode::Pointer => Ok((
                Self::Pointer { layout },
                "Windows SendInput (Puntero absoluto)".to_string(),
            )),
        }
    }

    pub fn inject(&mut self, input: InputPayload) {
        match self {
            Self::Touch {
                device,
                layout,
                active,
            } => {
                let (px, py) = norm_to_screen_px(input.x_norm, input.y_norm, *layout);
                let mut is_new_down = false;
                let mut is_up = false;

                match input.action {
                    InputAction::Down => {
                        if !active.contains_key(&input.pointer_id)
                            && active.len() >= MAX_TOUCH_CONTACTS
                        {
                            return;
                        }
                        is_new_down = active.insert(input.pointer_id, (px, py)).is_none();
                    }
                    InputAction::Move => {
                        if let Some(pos) = active.get_mut(&input.pointer_id) {
                            *pos = (px, py);
                        } else if active.len() < MAX_TOUCH_CONTACTS {
                            active.insert(input.pointer_id, (px, py));
                            is_new_down = true;
                        } else {
                            return;
                        }
                    }
                    InputAction::Up => {
                        if !active.contains_key(&input.pointer_id) {
                            return;
                        }
                        active.insert(input.pointer_id, (px, py));
                        is_up = true;
                    }
                }

                let primary_id = active.keys().min().copied();
                let contacts: Vec<POINTER_TYPE_INFO> = active
                    .iter()
                    .map(|(&pid, &(cx, cy))| {
                        let mut flags = if pid == input.pointer_id {
                            if is_up {
                                POINTER_FLAG_UP
                            } else if is_new_down {
                                POINTER_FLAG_DOWN | POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT
                            } else {
                                POINTER_FLAG_UPDATE | POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT
                            }
                        } else {
                            POINTER_FLAG_UPDATE | POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT
                        };
                        if primary_id == Some(pid) {
                            flags |= POINTER_FLAG_PRIMARY;
                        }
                        make_touch_contact(u32::from(pid), cx, cy, flags)
                    })
                    .collect();

                if !contacts.is_empty() {
                    unsafe {
                        let _ = InjectSyntheticPointerInput(
                            *device as HSYNTHETICPOINTERDEVICE,
                            contacts.as_ptr(),
                            contacts.len() as u32,
                        );
                    }
                }
                if is_up {
                    active.remove(&input.pointer_id);
                }
            }
            Self::Pointer { layout } => {
                let (px, py) = norm_to_screen_px(input.x_norm, input.y_norm, *layout);
                let (vs_x, vs_y, vs_w, vs_h) = unsafe {
                    (
                        GetSystemMetrics(SM_XVIRTUALSCREEN),
                        GetSystemMetrics(SM_YVIRTUALSCREEN),
                        GetSystemMetrics(SM_CXVIRTUALSCREEN),
                        GetSystemMetrics(SM_CYVIRTUALSCREEN),
                    )
                };
                let (dx, dy) = px_to_virtual_desktop_abs(px, py, vs_x, vs_y, vs_w, vs_h);
                let mut flags = MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK;
                match input.action {
                    InputAction::Down => flags |= MOUSEEVENTF_LEFTDOWN,
                    InputAction::Up => flags |= MOUSEEVENTF_LEFTUP,
                    InputAction::Move => {}
                }
                let mi = INPUT {
                    r#type: INPUT_MOUSE,
                    Anonymous: INPUT_0 {
                        mi: MOUSEINPUT {
                            dx,
                            dy,
                            mouseData: 0,
                            dwFlags: flags,
                            time: 0,
                            dwExtraInfo: 0,
                        },
                    },
                };
                unsafe {
                    let _ = SendInput(1, &mi, size_of::<INPUT>() as i32);
                }
            }
        }
    }
}

impl Drop for InputInjector {
    fn drop(&mut self) {
        if let Self::Touch { device, .. } = self
            && *device != 0
        {
            unsafe {
                DestroySyntheticPointerDevice(*device as HSYNTHETICPOINTERDEVICE);
            }
        }
    }
}

fn strip_win32_verbatim_prefix(path: &Path) -> String {
    let s = path.to_string_lossy();
    s.strip_prefix(r"\\?\").unwrap_or(&s).to_string()
}

pub fn validate_vdd_inf_path(inf_path: &Path) -> Result<PathBuf, String> {
    let canonical = fs::canonicalize(inf_path)
        .map_err(|e| format!("ruta de INF inválida ({}): {e}", inf_path.display()))?;
    if !canonical.is_file() {
        return Err(format!("el INF no es un archivo regular: {}", canonical.display()));
    }
    let name_ok = canonical
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.eq_ignore_ascii_case("MttVDD.inf"));
    if !name_ok {
        return Err(format!(
            "solo se permite instalar MttVDD.inf (recibido: {})",
            canonical.display()
        ));
    }
    Ok(canonical)
}

fn multi_sz_contains_hwid(buf: &[u16], target: &str) -> bool {
    buf.split(|&c| c == 0)
        .filter(|part| !part.is_empty())
        .any(|part| String::from_utf16_lossy(part).eq_ignore_ascii_case(target))
}

fn device_has_mttvdd_hwid(
    dev_info: windows_sys::Win32::Devices::DeviceAndDriverInstallation::HDEVINFO,
    dev_data: &mut SP_DEVINFO_DATA,
) -> bool {
    let mut reg_type = 0u32;
    let mut required = 0u32;
    unsafe {
        let _ = SetupDiGetDeviceRegistryPropertyW(
            dev_info,
            dev_data,
            SPDRP_HARDWAREID,
            &mut reg_type,
            null_mut(),
            0,
            &mut required,
        );
    }
    if required == 0 {
        return false;
    }
    let mut bytes = vec![0u8; required as usize];
    let ok = unsafe {
        SetupDiGetDeviceRegistryPropertyW(
            dev_info,
            dev_data,
            SPDRP_HARDWAREID,
            &mut reg_type,
            bytes.as_mut_ptr(),
            required,
            &mut required,
        )
    };
    if ok == 0 {
        return false;
    }
    let wide: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&c| u16::from_le_bytes(c))
        .collect();
    multi_sz_contains_hwid(&wide, MTTVDD_HWID)
}

fn has_mttvdd_device_node() -> bool {
    let dev_info = unsafe { SetupDiGetClassDevsW(&GUID_DEVCLASS_DISPLAY, null(), null_mut(), 0) };
    if dev_info == INVALID_HANDLE_VALUE as isize {
        return false;
    }
    let mut idx = 0u32;
    let mut found = false;
    loop {
        let mut dev_data: SP_DEVINFO_DATA = unsafe { zeroed() };
        dev_data.cbSize = size_of::<SP_DEVINFO_DATA>() as u32;
        if unsafe { SetupDiEnumDeviceInfo(dev_info, idx, &mut dev_data) } == 0 {
            break;
        }
        if device_has_mttvdd_hwid(dev_info, &mut dev_data) {
            found = true;
            break;
        }
        idx += 1;
    }
    unsafe {
        SetupDiDestroyDeviceInfoList(dev_info);
    }
    found
}

/// Crea el nodo raíz `Root\MttVDD` (idempotente) e instala/actualiza el driver desde `MttVDD.inf`.
pub fn install_vdd_driver(inf_path: &Path) -> Result<(), String> {
    let canonical = validate_vdd_inf_path(inf_path)?;
    let inf_clean = strip_win32_verbatim_prefix(&canonical);

    if !has_mttvdd_device_node() {
        let dev_info = unsafe { SetupDiCreateDeviceInfoList(&GUID_DEVCLASS_DISPLAY, null_mut()) };
        if dev_info == INVALID_HANDLE_VALUE as isize {
            return Err(format!(
                "SetupDiCreateDeviceInfoList falló: código {}",
                unsafe { GetLastError() }
            ));
        }

        let class_name = to_wide_z("Display");
        let mut dev_data: SP_DEVINFO_DATA = unsafe { zeroed() };
        dev_data.cbSize = size_of::<SP_DEVINFO_DATA>() as u32;
        let created = unsafe {
            SetupDiCreateDeviceInfoW(
                dev_info,
                class_name.as_ptr(),
                &GUID_DEVCLASS_DISPLAY,
                null(),
                null_mut(),
                DICD_GENERATE_ID,
                &mut dev_data,
            )
        };
        if created == 0 {
            let err = unsafe { GetLastError() };
            unsafe { SetupDiDestroyDeviceInfoList(dev_info) };
            return Err(format!("SetupDiCreateDeviceInfoW falló: código {err}"));
        }

        // REG_MULTI_SZ requiere doble terminador nulo.
        let mut hwid_multi: Vec<u16> = MTTVDD_HWID.encode_utf16().collect();
        hwid_multi.push(0);
        hwid_multi.push(0);
        let prop_ok = unsafe {
            SetupDiSetDeviceRegistryPropertyW(
                dev_info,
                &mut dev_data,
                SPDRP_HARDWAREID,
                hwid_multi.as_ptr() as *const u8,
                (hwid_multi.len() * size_of::<u16>()) as u32,
            )
        };
        if prop_ok == 0 {
            let err = unsafe { GetLastError() };
            unsafe { SetupDiDestroyDeviceInfoList(dev_info) };
            return Err(format!("SetupDiSetDeviceRegistryPropertyW falló: código {err}"));
        }

        let reg_ok =
            unsafe { SetupDiCallClassInstaller(DIF_REGISTERDEVICE, dev_info, &dev_data) };
        let reg_err = if reg_ok == 0 { unsafe { GetLastError() } } else { 0 };
        unsafe { SetupDiDestroyDeviceInfoList(dev_info) };
        if reg_ok == 0 {
            return Err(format!("SetupDiCallClassInstaller(DIF_REGISTERDEVICE) falló: código {reg_err}"));
        }
    }

    let hwid_z = to_wide_z(MTTVDD_HWID);
    let inf_z = to_wide_z(&inf_clean);
    let mut reboot: BOOL = FALSE;
    let upd_ok = unsafe {
        UpdateDriverForPlugAndPlayDevicesW(
            null_mut(),
            hwid_z.as_ptr(),
            inf_z.as_ptr(),
            INSTALLFLAG_FORCE,
            &mut reboot,
        )
    };
    if upd_ok == 0 {
        return Err(format!(
            "UpdateDriverForPlugAndPlayDevicesW falló para {}: código 0x{:08X}",
            inf_clean,
            unsafe { GetLastError() }
        ));
    }
    Ok(())
}

/// Elimina todos los nodos raíz `Root\MttVDD` registrados en el sistema.
pub fn uninstall_vdd_driver() -> Result<(), String> {
    let dev_info = unsafe { SetupDiGetClassDevsW(&GUID_DEVCLASS_DISPLAY, null(), null_mut(), 0) };
    if dev_info == INVALID_HANDLE_VALUE as isize {
        return Err(format!(
            "SetupDiGetClassDevsW falló: código {}",
            unsafe { GetLastError() }
        ));
    }

    let mut idx = 0u32;
    let mut last_err: Option<u32> = None;
    loop {
        let mut dev_data: SP_DEVINFO_DATA = unsafe { zeroed() };
        dev_data.cbSize = size_of::<SP_DEVINFO_DATA>() as u32;
        if unsafe { SetupDiEnumDeviceInfo(dev_info, idx, &mut dev_data) } == 0 {
            break;
        }
        if device_has_mttvdd_hwid(dev_info, &mut dev_data)
            && unsafe { SetupDiCallClassInstaller(DIF_REMOVE, dev_info, &dev_data) } == 0
        {
            last_err = Some(unsafe { GetLastError() });
        }
        idx += 1;
    }
    unsafe { SetupDiDestroyDeviceInfoList(dev_info) };
    if let Some(err) = last_err {
        return Err(format!("SetupDiCallClassInstaller(DIF_REMOVE) falló: código {err}"));
    }
    Ok(())
}

pub fn format_autostart_command(exe_path: &Path) -> String {
    let clean = strip_win32_verbatim_prefix(exe_path);
    format!("\"{clean}\" --gui --minimized")
}

pub fn is_autostart_enabled() -> bool {
    let subkey = to_wide_z(AUTOSTART_REG_SUBKEY);
    let value_name = to_wide_z(AUTOSTART_VALUE_NAME);
    let mut hkey: HKEY = null_mut();
    let status = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            0,
            KEY_QUERY_VALUE,
            &mut hkey,
        )
    };
    if status != ERROR_SUCCESS {
        return false;
    }
    let mut data_type = 0u32;
    let mut data_len = 0u32;
    let query = unsafe {
        RegQueryValueExW(
            hkey,
            value_name.as_ptr(),
            null_mut(),
            &mut data_type,
            null_mut(),
            &mut data_len,
        )
    };
    unsafe { RegCloseKey(hkey) };
    query == ERROR_SUCCESS && data_type == REG_SZ && data_len > size_of::<u16>() as u32
}

pub fn set_autostart_enabled(enable: bool) -> Result<(), String> {
    let subkey = to_wide_z(AUTOSTART_REG_SUBKEY);
    let value_name = to_wide_z(AUTOSTART_VALUE_NAME);
    let mut hkey: HKEY = null_mut();
    let status = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            0,
            KEY_SET_VALUE,
            &mut hkey,
        )
    };
    if status != ERROR_SUCCESS {
        return Err(format!("No se pudo abrir HKCU\\...\\Run: código {status}"));
    }

    let res = if enable {
        let exe = env::current_exe()
            .and_then(fs::canonicalize)
            .map_err(|e| format!("No se pudo resolver el ejecutable actual: {e}"))?;
        let cmd = format_autostart_command(&exe);
        let wide = to_wide_z(&cmd);
        let rc = unsafe {
            RegSetValueExW(
                hkey,
                value_name.as_ptr(),
                0,
                REG_SZ,
                wide.as_ptr() as *const u8,
                (wide.len() * size_of::<u16>()) as u32,
            )
        };
        if rc == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(format!("RegSetValueExW falló: código {rc}"))
        }
    } else {
        let rc = unsafe { RegDeleteValueW(hkey, value_name.as_ptr()) };
        if rc == ERROR_SUCCESS || rc == ERROR_FILE_NOT_FOUND {
            Ok(())
        } else {
            Err(format!("RegDeleteValueW falló: código {rc}"))
        }
    };
    unsafe { RegCloseKey(hkey) };
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn norm_maps_into_virtual_monitor_bounds() {
        let layout = DesktopLayout {
            virt_x: 1920,
            virt_y: 0,
            virt_w: 1728,
            virt_h: 1080,
            total_w: 3648,
            total_h: 1080,
        };
        assert_eq!(norm_to_screen_px(0, 0, layout), (1920, 0));
        assert_eq!(norm_to_screen_px(65535, 65535, layout), (1920 + 1727, 1079));

        let neg_layout = DesktopLayout {
            virt_x: -1080,
            virt_y: 120,
            virt_w: 1080,
            virt_h: 1728,
            total_w: 1920,
            total_h: 1848,
        };
        assert_eq!(norm_to_screen_px(0, 0, neg_layout), (-1080, 120));
        assert_eq!(norm_to_screen_px(65535, 65535, neg_layout), (-1, 1847));
    }

    #[test]
    fn virtual_desktop_abs_maps_full_range() {
        assert_eq!(px_to_virtual_desktop_abs(0, 0, 0, 0, 3648, 1080), (0, 0));
        assert_eq!(
            px_to_virtual_desktop_abs(3647, 1079, 0, 0, 3648, 1080),
            (65535, 65535)
        );
        assert_eq!(
            px_to_virtual_desktop_abs(-1920, 0, -1920, 0, 3840, 1080),
            (0, 0)
        );
    }

    #[test]
    fn vdd_settings_insertion_is_idempotent() {
        let sample = r#"<?xml version="1.0" encoding="utf-8"?>
<vdd_settings>
  <monitors>
    <count>0</count>
  </monitors>
  <resolutions>
    <resolution>
      <width>1920</width>
      <height>1080</height>
      <refresh_rate>30</refresh_rate>
    </resolution>
  </resolutions>
</vdd_settings>"#;

        let updated =
            ensure_vdd_resolution(sample, 1728, 1080, 1).expect("should insert 1728x1080");
        assert!(updated.contains("<count>1</count>"));
        assert!(updated.contains("<width>1728</width>"));
        assert!(updated.contains("<height>1080</height>"));
        assert!(updated.contains("</resolutions>"));

        // Segunda pasada no debe modificar nada.
        assert!(ensure_vdd_resolution(&updated, 1728, 1080, 1).is_none());

        // Multi-dispositivo: min_count = 2 sube el contador a 2.
        let multi = ensure_vdd_resolution(&updated, 1728, 1080, 2).expect("should bump count");
        assert!(multi.contains("<count>2</count>"));
    }

    #[test]
    fn compute_layout_supports_all_positions() {
        let base = [(0, 0, 1920, 1080)];
        let right = compute_layout_from_rects(1728, 1080, DisplayPosition::Right, &base);
        assert_eq!((right.virt_x, right.virt_y), (1920, 0));

        let left = compute_layout_from_rects(1728, 1080, DisplayPosition::Left, &base);
        assert_eq!((left.virt_x, left.virt_y), (-1728, 0));

        let top = compute_layout_from_rects(1728, 1080, DisplayPosition::Top, &base);
        assert_eq!((top.virt_x, top.virt_y), (0, -1080));

        let bottom = compute_layout_from_rects(1728, 1080, DisplayPosition::Bottom, &base);
        assert_eq!((bottom.virt_x, bottom.virt_y), (0, 1080));
    }

    #[test]
    fn capture_source_desc_builds_valid_gst_pipelines() {
        let vm = VirtualDisplay {
            device_name: r"\\.\DISPLAY9".to_string(),
            device_wide: to_wide_z(r"\\.\DISPLAY9"),
            hmonitor: 131073,
            pos: DisplayPosition::Right,
            layout: DesktopLayout {
                virt_x: 1920,
                virt_y: 0,
                virt_w: 1736,
                virt_h: 1088,
                total_w: 3656,
                total_h: 1088,
            },
        };

        let landscape = vm.capture_source_desc(16, None, false, 1736, 1088);
        assert!(!landscape.contains("videoflip"));
        assert_eq!(landscape.matches("video/x-raw").count(), 1);

        let portrait = vm.capture_source_desc(16, None, true, 1736, 1088);
        assert!(portrait.contains("videoflip method=counterclockwise"));
        assert_eq!(portrait.matches("video/x-raw").count(), 2);

        // Evita que Drop llame a ChangeDisplaySettingsExW sobre un monitor real durante el test unitario.
        std::mem::forget(vm);

        if gstreamer::init().is_ok() {
            for src in [landscape, portrait] {
                let full = format!("{src} ! fakesink");
                assert!(
                    gstreamer::parse::launch(&full).is_ok(),
                    "pipeline GStreamer inválido: {full}"
                );
            }
        }
    }

    #[test]
    fn autostart_command_quotes_exe_and_passes_minimized() {
        let p = Path::new(r"\\?\C:\Program Files\JMultiDisplay\jmultidisplay-host.exe");
        assert_eq!(
            format_autostart_command(p),
            r#""C:\Program Files\JMultiDisplay\jmultidisplay-host.exe" --gui --minimized"#
        );
    }

    #[test]
    fn multi_sz_hwid_matching_is_case_insensitive() {
        let mut buf: Vec<u16> = "ROOT\\MTTVDD\0MttVDD\0\0".encode_utf16().collect();
        assert!(multi_sz_contains_hwid(&buf, MTTVDD_HWID));
        buf = "PCI\\VEN_10DE\0\0".encode_utf16().collect();
        assert!(!multi_sz_contains_hwid(&buf, MTTVDD_HWID));
    }

    #[test]
    fn validate_vdd_inf_rejects_wrong_name_and_missing_file() {
        assert!(validate_vdd_inf_path(Path::new(r"C:\nonexistent\MttVDD.inf")).is_err());
        let dir = env::temp_dir().join("jmd_test_vdd_inf");
        let _ = fs::create_dir_all(&dir);
        let bad = dir.join("other.inf");
        let good = dir.join("MttVDD.inf");
        fs::write(&bad, b"; test").unwrap();
        fs::write(&good, b"; test").unwrap();
        assert!(validate_vdd_inf_path(&bad).is_err());
        assert!(validate_vdd_inf_path(&good).is_ok());
        let _ = fs::remove_dir_all(&dir);
    }
}
