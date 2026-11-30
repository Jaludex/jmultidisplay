use std::env;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

use slint::ComponentHandle;

use crate::platform::InputMode;
use crate::{EncoderChoice, HostConfig, OrientationLock, PerfMode, StatusCallback, run_server};

slint::slint! {
    #[edition = "1.19"]
    import { Button, ComboBox, LineEdit, VerticalBox, HorizontalBox, GroupBox } from "std-widgets.slint";

    export component MainWindow inherits Window {
        title: "jmultidisplay — Pantalla secundaria USB";
        preferred-width: 480px;
        preferred-height: 500px;

        in-out property <bool> server-running: false;
        in-out property <string> usb-devices: "Buscando dispositivos Android...";
        in-out property <string> status-text: "Detenido";
        in-out property <string> telemetry-text: "0.0 fps | 0 kbps";
        in-out property <int> mode-index: 0;
        in-out property <int> orientation-index: 0;
        in-out property <int> input-index: 0;
        in-out property <int> encoder-index: 0;
        in-out property <string> bitrate-text: "";

        callback refresh-usb();
        callback prepare-usb();
        callback toggle-server();
        callback hide-to-tray();
        callback quit-app();

        VerticalBox {
            padding: 14px;
            spacing: 10px;

            GroupBox {
                title: "Dispositivos USB (ADB)";
                VerticalBox {
                    spacing: 6px;
                    Text {
                        text: root.usb-devices;
                        wrap: word-wrap;
                    }
                    HorizontalBox {
                        spacing: 8px;
                        Button {
                            text: "Refrescar USB";
                            clicked => { root.refresh-usb(); }
                        }
                        Button {
                            text: "Conectar USB ahora";
                            clicked => { root.prepare-usb(); }
                        }
                    }
                }
            }

            GroupBox {
                title: "Configuración";
                VerticalBox {
                    spacing: 8px;
                    HorizontalBox {
                        Text { text: "Modo:"; vertical-alignment: center; min-width: 110px; }
                        ComboBox {
                            model: [
                                "Calidad (1080p · 20 Mbps · 60 fps)",
                                "Equilibrado (900p · 12 Mbps · 60 fps)",
                                "Rendimiento (720p · 8 Mbps · 60+ fps)",
                            ];
                            current-index <=> root.mode-index;
                            enabled: !root.server-running;
                        }
                    }
                    HorizontalBox {
                        Text { text: "Orientación:"; vertical-alignment: center; min-width: 110px; }
                        ComboBox {
                            model: [
                                "Automática (según tablet)",
                                "Horizontal (apaisado)",
                                "Vertical (retrato)",
                            ];
                            current-index <=> root.orientation-index;
                            enabled: !root.server-running;
                        }
                    }
                    HorizontalBox {
                        Text { text: "Entrada táctil:"; vertical-alignment: center; min-width: 110px; }
                        ComboBox {
                            model: [
                                "Pantalla táctil nativa (Multitáctil)",
                                "Ratón / Puntero absoluto",
                            ];
                            current-index <=> root.input-index;
                            enabled: !root.server-running;
                        }
                    }
                    HorizontalBox {
                        Text { text: "Codificador:"; vertical-alignment: center; min-width: 110px; }
                        ComboBox {
                            model: [
                                "Automático (GPU)",
                                "NVIDIA NVENC",
                                "VA-API (Intel/AMD)",
                                "Intel QuickSync",
                                "OpenH264 (CPU)",
                            ];
                            current-index <=> root.encoder-index;
                            enabled: !root.server-running;
                        }
                    }
                    HorizontalBox {
                        Text { text: "Bitrate (kbps):"; vertical-alignment: center; min-width: 110px; }
                        LineEdit {
                            text <=> root.bitrate-text;
                            placeholder-text: "Automático según modo";
                            enabled: !root.server-running;
                        }
                    }
                }
            }

            GroupBox {
                title: "Estado";
                VerticalBox {
                    spacing: 4px;
                    Text {
                        text: root.status-text;
                        wrap: word-wrap;
                    }
                    Text {
                        text: "Telemetría: " + root.telemetry-text;
                    }
                }
            }

            HorizontalBox {
                spacing: 8px;
                Button {
                    text: root.server-running ? "Detener transmisión" : "Iniciar transmisión";
                    primary: true;
                    clicked => { root.toggle-server(); }
                }
                Button {
                    text: "Ocultar en bandeja";
                    clicked => { root.hide-to-tray(); }
                }
                Button {
                    text: "Salir";
                    clicked => { root.quit-app(); }
                }
            }
        }
    }
}

#[derive(Clone, Debug)]
struct AdbDevice {
    serial: String,
    state: String,
    model: String,
}

fn find_adb_binary() -> PathBuf {
    let adb_name = if cfg!(target_os = "windows") { "adb.exe" } else { "adb" };
    let probe = if cfg!(target_os = "windows") { "where" } else { "which" };
    if let Ok(out) = Command::new(probe).arg(adb_name).output() {
        if out.status.success() {
            if let Some(first) = String::from_utf8_lossy(&out.stdout).lines().next() {
                let s = first.trim();
                if !s.is_empty() {
                    return PathBuf::from(s);
                }
            }
        }
    }
    for var in ["ANDROID_HOME", "ANDROID_SDK_ROOT"] {
        if let Some(val) = env::var_os(var) {
            let p = PathBuf::from(val).join("platform-tools").join(adb_name);
            if p.exists() {
                return p;
            }
        }
    }
    if let Some(home) = env::var_os("HOME").or_else(|| env::var_os("LOCALAPPDATA")) {
        let p = PathBuf::from(home).join("Android/Sdk/platform-tools").join(adb_name);
        if p.exists() {
            return p;
        }
    }
    PathBuf::from(adb_name)
}

fn list_adb_devices() -> Result<Vec<AdbDevice>, String> {
    let adb = find_adb_binary();
    let out = Command::new(&adb)
        .args(["devices", "-l"])
        .output()
        .map_err(|e| format!("no se encontró adb ({}): {e}", adb.display()))?;
    if !out.status.success() {
        return Err("error ejecutando adb devices".to_string());
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut devices = Vec::new();
    for line in text.lines().skip(1) {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() < 2 {
            continue;
        }
        let serial = parts[0].to_string();
        let state = parts[1].to_string();
        let model = parts
            .iter()
            .find_map(|p| p.strip_prefix("model:"))
            .unwrap_or("Android")
            .to_string();
        devices.push(AdbDevice { serial, state, model });
    }
    Ok(devices)
}

fn format_adb_summary() -> String {
    match list_adb_devices() {
        Ok(devs) if devs.is_empty() => {
            "Ningún dispositivo detectado. Conecta Android por USB con Depuración USB.".to_string()
        }
        Ok(devs) => devs
            .into_iter()
            .map(|d| {
                if d.state == "device" {
                    format!("• {} ({}) — listo", d.model, d.serial)
                } else {
                    format!("• {} ({}) — {} (acepta el diálogo en pantalla)", d.model, d.serial, d.state)
                }
            })
            .collect::<Vec<_>>()
            .join("\n"),
        Err(e) => e,
    }
}

fn prepare_usb_devices(port: u16) -> String {
    let devs = match list_adb_devices() {
        Ok(d) => d,
        Err(e) => return e,
    };
    let ready: Vec<_> = devs.into_iter().filter(|d| d.state == "device").collect();
    if ready.is_empty() {
        return "Ningún dispositivo autorizado por ADB.".to_string();
    }
    let adb = find_adb_binary();
    let rev = format!("tcp:{port}");
    let mut notes = Vec::new();
    for d in ready {
        let rev_ok = Command::new(&adb)
            .args(["-s", &d.serial, "reverse", &rev, &rev])
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        let start_ok = Command::new(&adb)
            .args([
                "-s",
                &d.serial,
                "shell",
                "am",
                "start",
                "-n",
                "com.jaludex.jmultidisplay/.MainActivity",
            ])
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        notes.push(format!(
            "{}: reverse={}, app={}",
            d.model,
            if rev_ok { "OK" } else { "error" },
            if start_ok { "abierta" } else { "error" }
        ));
    }
    notes.join(" | ")
}

struct ServerState {
    base_cfg: HostConfig,
    stop_flag: Option<Arc<AtomicBool>>,
    handle: Option<JoinHandle<()>>,
}

impl ServerState {
    fn is_running(&self) -> bool {
        self.handle.is_some()
    }
}

/// Detiene el servidor liberando el Mutex antes de hacer join() para evitar deadlock con el hilo worker.
fn stop_server(state: &Arc<Mutex<ServerState>>) {
    let (flag, handle) = {
        let mut st = state.lock().unwrap();
        (st.stop_flag.take(), st.handle.take())
    };
    if let Some(flag) = flag {
        flag.store(true, Ordering::SeqCst);
    }
    if let Some(h) = handle {
        let _ = h.join();
    }
}

fn build_cfg_from_ui(win: &MainWindow, base: &HostConfig) -> HostConfig {
    let mut cfg = base.clone();
    cfg.mode = match win.get_mode_index() {
        1 => PerfMode::Balanced,
        2 => PerfMode::Performance,
        _ => PerfMode::Quality,
    };
    cfg.orientation = match win.get_orientation_index() {
        1 => OrientationLock::Landscape,
        2 => OrientationLock::Portrait,
        _ => OrientationLock::Auto,
    };
    cfg.input_mode = match win.get_input_index() {
        1 => InputMode::Pointer,
        _ => InputMode::Touch,
    };
    cfg.encoder = match win.get_encoder_index() {
        1 => EncoderChoice::Nvenc,
        2 => EncoderChoice::Vaapi,
        3 => EncoderChoice::Qsv,
        4 => EncoderChoice::Openh264,
        _ => EncoderChoice::Auto,
    };
    let br = win.get_bitrate_text();
    cfg.bitrate_override = br.trim().parse::<u32>().ok().filter(|&v| v > 0);
    cfg
}

fn toggle_server(win_weak: &slint::Weak<MainWindow>, state: &Arc<Mutex<ServerState>>) {
    if state.lock().unwrap().is_running() {
        stop_server(state);
        if let Some(w) = win_weak.upgrade() {
            w.set_server_running(false);
            w.set_status_text("Detenido".into());
            w.set_telemetry_text("0.0 fps | 0 kbps".into());
        }
        return;
    }

    let Some(w) = win_weak.upgrade() else {
        return;
    };
    let base_cfg = state.lock().unwrap().base_cfg.clone();
    let cfg = build_cfg_from_ui(&w, &base_cfg);
    w.set_server_running(true);
    w.set_status_text("Preparando conexión USB...".into());

    let usb_note = prepare_usb_devices(cfg.port);
    w.set_usb_devices(format_adb_summary().into());
    w.set_status_text(usb_note.into());

    let stop_flag = Arc::new(AtomicBool::new(false));
    let stop_worker = Arc::clone(&stop_flag);
    let weak_cb = win_weak.clone();
    let on_status: StatusCallback = Arc::new(move |status, tel| {
        let s = status.to_string();
        let t = tel.to_string();
        let _ = weak_cb.upgrade_in_event_loop(move |win| {
            win.set_status_text(s.into());
            win.set_telemetry_text(t.into());
        });
    });

    let weak_end = win_weak.clone();
    let state_end = Arc::clone(state);
    let handle = thread::spawn(move || {
        if let Err(e) = run_server(cfg, stop_worker, on_status) {
            let err_msg = format!("Error: {e}");
            let _ = weak_end.upgrade_in_event_loop(move |win| {
                win.set_status_text(err_msg.into());
                win.set_server_running(false);
            });
        } else {
            let _ = weak_end.upgrade_in_event_loop(move |win| {
                win.set_server_running(false);
            });
        }
        if let Ok(mut guard) = state_end.lock() {
            guard.stop_flag = None;
            guard.handle = None;
        }
    });

    let mut st = state.lock().unwrap();
    st.stop_flag = Some(stop_flag);
    st.handle = Some(handle);
}

#[cfg(target_os = "linux")]
fn spawn_linux_tray(
    win_weak: slint::Weak<MainWindow>,
    state: Arc<Mutex<ServerState>>,
    visible: Arc<AtomicBool>,
) {
    struct JmdTray {
        win_weak: slint::Weak<MainWindow>,
        state: Arc<Mutex<ServerState>>,
        visible: Arc<AtomicBool>,
    }

    impl ksni::Tray for JmdTray {
        fn id(&self) -> String {
            "jmultidisplay".into()
        }
        fn icon_name(&self) -> String {
            "video-display".into()
        }
        fn title(&self) -> String {
            "jmultidisplay".into()
        }
        fn activate(&mut self, _x: i32, _y: i32) {
            let show = !self.visible.load(Ordering::Relaxed);
            self.visible.store(show, Ordering::Relaxed);
            let w = self.win_weak.clone();
            let _ = w.upgrade_in_event_loop(move |win| {
                if show {
                    let _ = win.show();
                } else {
                    let _ = win.hide();
                }
            });
        }
        fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
            use ksni::menu::*;
            vec![
                StandardItem {
                    label: "Mostrar / Ocultar ventana".into(),
                    activate: Box::new(|tray: &mut Self| tray.activate(0, 0)),
                    ..Default::default()
                }
                .into(),
                StandardItem {
                    label: "Iniciar / Detener transmisión".into(),
                    activate: Box::new(|tray: &mut Self| {
                        let w = tray.win_weak.clone();
                        let s = Arc::clone(&tray.state);
                        let _ = slint::invoke_from_event_loop(move || toggle_server(&w, &s));
                    }),
                    ..Default::default()
                }
                .into(),
                MenuItem::Separator,
                StandardItem {
                    label: "Salir".into(),
                    activate: Box::new(|tray: &mut Self| {
                        stop_server(&tray.state);
                        let _ = slint::invoke_from_event_loop(|| {
                            let _ = slint::quit_event_loop();
                        });
                    }),
                    ..Default::default()
                }
                .into(),
            ]
        }
    }

    let tray = JmdTray {
        win_weak,
        state,
        visible,
    };
    let service = ksni::TrayService::new(tray);
    service.spawn();
}

#[cfg(target_os = "windows")]
fn spawn_windows_tray(
    win_weak: slint::Weak<MainWindow>,
    state: Arc<Mutex<ServerState>>,
    visible: Arc<AtomicBool>,
) {
    use tray_icon::menu::{Menu, MenuEvent, MenuItem};
    use tray_icon::{Icon, TrayIconBuilder, TrayIconEvent};

    // Icono RGBA mínimo 16x16 azul jmultidisplay (sin depender de archivos .ico externos).
    let rgba = [0x25u8, 0x63, 0xeb, 0xff].repeat(16 * 16);
    let Ok(icon) = Icon::from_rgba(rgba, 16, 16) else {
        return;
    };

    let show_item = MenuItem::new("Mostrar / Ocultar ventana", true, None);
    let toggle_item = MenuItem::new("Iniciar / Detener transmisión", true, None);
    let quit_item = MenuItem::new("Salir", true, None);
    let show_id = show_item.id().clone();
    let toggle_id = toggle_item.id().clone();
    let quit_id = quit_item.id().clone();

    let menu = Menu::new();
    let _ = menu.append_items(&[&show_item, &toggle_item, &quit_item]);

    let Ok(tray) = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip("jmultidisplay")
        .with_icon(icon)
        .build()
    else {
        return;
    };

    let w_ev = win_weak.clone();
    let vis_ev = Arc::clone(&visible);
    TrayIconEvent::set_event_handler(Some(move |ev: TrayIconEvent| {
        if matches!(ev, TrayIconEvent::Click { .. } | TrayIconEvent::DoubleClick { .. }) {
            let show = !vis_ev.load(Ordering::Relaxed);
            vis_ev.store(show, Ordering::Relaxed);
            let _ = w_ev.upgrade_in_event_loop(move |win| {
                if show { let _ = win.show(); } else { let _ = win.hide(); }
            });
        }
    }));

    MenuEvent::set_event_handler(Some(move |ev: MenuEvent| {
        if ev.id == show_id {
            let show = !visible.load(Ordering::Relaxed);
            visible.store(show, Ordering::Relaxed);
            let _ = win_weak.upgrade_in_event_loop(move |win| {
                if show { let _ = win.show(); } else { let _ = win.hide(); }
            });
        } else if ev.id == toggle_id {
            let w = win_weak.clone();
            let s = Arc::clone(&state);
            let _ = slint::invoke_from_event_loop(move || toggle_server(&w, &s));
        } else if ev.id == quit_id {
            stop_server(&state);
            let _ = slint::invoke_from_event_loop(|| {
                let _ = slint::quit_event_loop();
            });
        }
    }));

    // Mantiene el icono vivo hasta el fin del proceso.
    Box::leak(Box::new(tray));
}

pub fn run_gui(base_cfg: HostConfig, global_stop: &'static AtomicBool) -> Result<(), String> {
    let win = MainWindow::new().map_err(|e| format!("no se pudo crear ventana Slint: {e}"))?;
    win.set_usb_devices(format_adb_summary().into());
    let tray_visible = Arc::new(AtomicBool::new(true));

    let state = Arc::new(Mutex::new(ServerState {
        base_cfg: base_cfg.clone(),
        stop_flag: None,
        handle: None,
    }));

    let w_ref = win.as_weak();
    win.on_refresh_usb(move || {
        if let Some(w) = w_ref.upgrade() {
            w.set_usb_devices(format_adb_summary().into());
        }
    });

    let w_prep = win.as_weak();
    let port = base_cfg.port;
    win.on_prepare_usb(move || {
        if let Some(w) = w_prep.upgrade() {
            let note = prepare_usb_devices(port);
            w.set_usb_devices(format_adb_summary().into());
            w.set_status_text(note.into());
        }
    });

    let w_tog = win.as_weak();
    let st_tog = Arc::clone(&state);
    win.on_toggle_server(move || {
        toggle_server(&w_tog, &st_tog);
    });

    let w_hide = win.as_weak();
    let vis_hide = Arc::clone(&tray_visible);
    win.on_hide_to_tray(move || {
        vis_hide.store(false, Ordering::Relaxed);
        if let Some(w) = w_hide.upgrade() {
            let _ = w.hide();
        }
    });

    let st_quit = Arc::clone(&state);
    win.on_quit_app(move || {
        stop_server(&st_quit);
        let _ = slint::quit_event_loop();
    });

    let vis_close = Arc::clone(&tray_visible);
    win.window().on_close_requested(move || {
        vis_close.store(false, Ordering::Relaxed);
        slint::CloseRequestResponse::HideWindow
    });

    #[cfg(target_os = "linux")]
    spawn_linux_tray(win.as_weak(), Arc::clone(&state), Arc::clone(&tray_visible));
    #[cfg(target_os = "windows")]
    spawn_windows_tray(win.as_weak(), Arc::clone(&state), Arc::clone(&tray_visible));

    let timer = slint::Timer::default();
    let st_sig = Arc::clone(&state);
    timer.start(slint::TimerMode::Repeated, std::time::Duration::from_millis(250), move || {
        if global_stop.load(Ordering::Relaxed) {
            stop_server(&st_sig);
            let _ = slint::quit_event_loop();
        }
    });

    win.show().map_err(|e| format!("error mostrando ventana Slint: {e}"))?;
    slint::run_event_loop_until_quit()
        .map_err(|e| format!("error en bucle Slint: {e}"))?;
    stop_server(&state);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn stop_server_does_not_deadlock_when_worker_locks_state_on_exit() {
        let state = Arc::new(Mutex::new(ServerState {
            base_cfg: HostConfig::default(),
            stop_flag: None,
            handle: None,
        }));
        let flag = Arc::new(AtomicBool::new(false));
        let flag_w = Arc::clone(&flag);
        let state_w = Arc::clone(&state);
        let handle = thread::spawn(move || {
            while !flag_w.load(Ordering::Relaxed) {
                thread::sleep(Duration::from_millis(10));
            }
            if let Ok(mut g) = state_w.lock() {
                g.stop_flag = None;
                g.handle = None;
            }
        });
        {
            let mut st = state.lock().unwrap();
            st.stop_flag = Some(flag);
            st.handle = Some(handle);
        }
        stop_server(&state);
        assert!(!state.lock().unwrap().is_running());
    }
}
