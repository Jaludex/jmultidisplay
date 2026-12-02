use std::env;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use crate::platform::InputMode;
use crate::profiles::{
    DeviceProfile, ProfileStore, codec_index_to_str, codec_str_to_index, encoder_index_to_str,
    encoder_str_to_index, input_index_to_str, input_str_to_index, mode_index_to_str,
    mode_str_to_index, orientation_index_to_str, orientation_str_to_index, position_index_to_str,
    position_str_to_index,
};
use crate::{
    CodecChoice, DisplayPosition, EncoderChoice, HostConfig, OrientationLock, PerfMode,
    StatusCallback, run_server,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Lang {
    Es,
    En,
}

impl Lang {
    fn detect() -> Self {
        for var in ["LC_ALL", "LC_MESSAGES", "LANG"] {
            if let Ok(val) = env::var(var)
                && let Some(l) = Self::from_locale(&val) {
                    return l;
                }
        }
        Self::Es
    }

    fn from_locale(locale: &str) -> Option<Self> {
        let lower = locale.trim().to_ascii_lowercase();
        if lower.is_empty() || lower == "c" || lower == "posix" {
            return None;
        }
        if lower.starts_with("es") {
            Some(Self::Es)
        } else {
            Some(Self::En)
        }
    }

    fn from_index(idx: i32) -> Self {
        if idx == 1 { Self::En } else { Self::Es }
    }

    fn index(self) -> i32 {
        match self {
            Self::Es => 0,
            Self::En => 1,
        }
    }
}

struct Strings {
    window_title: &'static str,
    subtitle: &'static str,
    badge_running: &'static str,
    badge_stopped: &'static str,
    sec_usb: &'static str,
    onboarding_title: &'static str,
    onboarding_steps: &'static str,
    onboarding_dismiss: &'static str,
    lbl_profile: &'static str,
    profile_default: &'static str,
    profile_saved: &'static str,
    btn_refresh: &'static str,
    btn_connect: &'static str,
    btn_usb_guide: &'static str,
    usb_guide_title: &'static str,
    usb_guide_steps: &'static str,
    sec_wifi: &'static str,
    lbl_wifi_pin: &'static str,
    wifi_chk: &'static str,
    sec_config: &'static str,
    lbl_mode: &'static str,
    lbl_orientation: &'static str,
    lbl_position: &'static str,
    pos_pc: &'static str,
    pos_right: &'static str,
    pos_left: &'static str,
    pos_top: &'static str,
    pos_bottom: &'static str,
    lbl_input: &'static str,
    lbl_encoder: &'static str,
    lbl_codec: &'static str,
    lbl_bitrate: &'static str,
    bitrate_placeholder: &'static str,
    autostart_chk: &'static str,
    sec_status: &'static str,
    lbl_telemetry: &'static str,
    btn_start: &'static str,
    btn_stop: &'static str,
    btn_tray: &'static str,
    btn_quit: &'static str,
    stopped: &'static str,
    preparing_usb: &'static str,
    no_usb: &'static str,
    no_auth_usb: &'static str,
    usb_ready: &'static str,
    usb_unauth: &'static str,
    tray_toggle_win: &'static str,
    tray_toggle_srv: &'static str,
    tray_quit: &'static str,
    btn_about: &'static str,
    about_title: &'static str,
    about_desc: &'static str,
    about_author: &'static str,
    about_repo: &'static str,
    about_license: &'static str,
    about_credits_title: &'static str,
    about_credits_body: &'static str,
    btn_close: &'static str,
    modes: [&'static str; 3],
    orientations: [&'static str; 3],
    inputs: [&'static str; 2],
    encoders: [&'static str; 7],
    codecs: [&'static str; 3],
}

fn tr(lang: Lang) -> &'static Strings {
    match lang {
        Lang::Es => &Strings {
            window_title: "JMultiDisplay — Pantalla secundaria",
            subtitle: "Pantalla secundaria y táctil (USB / WiFi)",
            badge_running: "ACTIVO",
            badge_stopped: "DETENIDO",
            sec_usb: "Dispositivos USB (ADB)",
            onboarding_title: "Inicio rápido",
            onboarding_steps: "1. Conecta por USB (Depuración USB) o activa WiFi local · 2. Abre JMultiDisplay en Android · 3. Pulsa Iniciar transmisión",
            onboarding_dismiss: "Ocultar guía",
            lbl_profile: "Perfil:",
            profile_default: "Predeterminado (sin dispositivo)",
            profile_saved: "guardado",
            btn_refresh: "Refrescar USB",
            btn_connect: "Conectar USB ahora",
            btn_usb_guide: "¿Cómo activar USB?",
            usb_guide_title: "Activar Depuración USB en Android / Fire OS",
            usb_guide_steps: "1. Abre Ajustes -> Acerca del dispositivo (o Información de la tablet).\n2. Pulsa 7 veces en «Número de compilación» hasta ver Opciones de desarrollador.\n3. Entra en Opciones de desarrollador y activa «Depuración USB».\n4. Conecta el cable USB y pulsa Permitir en el aviso RSA.",
            sec_wifi: "Conexión WiFi (LAN)",
            lbl_wifi_pin: "PIN de emparejamiento",
            wifi_chk: "WiFi local (mDNS + TLS + PIN)",
            sec_config: "Configuración",
            lbl_mode: "Modo:",
            lbl_orientation: "Orientación:",
            lbl_position: "Posición:",
            pos_pc: "PC Principal",
            pos_right: "Derecha",
            pos_left: "Izquierda",
            pos_top: "Arriba",
            pos_bottom: "Abajo",
            lbl_input: "Entrada táctil:",
            lbl_encoder: "Codificador:",
            lbl_codec: "Códec:",
            lbl_bitrate: "Bitrate (kbps):",
            bitrate_placeholder: "Automático según modo",
            autostart_chk: "Iniciar con el sistema (en bandeja)",
            sec_status: "Estado y telemetría",
            lbl_telemetry: "Telemetría:",
            btn_start: "Iniciar transmisión",
            btn_stop: "Detener transmisión",
            btn_tray: "Ocultar",
            btn_quit: "Salir",
            stopped: "Detenido",
            preparing_usb: "Preparando conexión USB...",
            no_usb: "Ningún dispositivo detectado. Conecta Android por USB con Depuración USB.",
            no_auth_usb: "Ningún dispositivo autorizado por ADB.",
            usb_ready: "listo",
            usb_unauth: "acepta el diálogo en pantalla",
            tray_toggle_win: "Mostrar / Ocultar ventana",
            tray_toggle_srv: "Iniciar / Detener transmisión",
            tray_quit: "Salir",
            btn_about: "Acerca de",
            about_title: "Acerca de JMultiDisplay",
            about_desc: "Pantalla secundaria virtual y entrada multitáctil para dispositivos Android por USB o WiFi.",
            about_author: "Autor: Jaludex",
            about_repo: "Repositorio: https://github.com/Jaludex/jmultidisplay",
            about_license: "Licencia: GPL-3.0-or-later (LICENSE · THIRD_PARTY_LICENSES.md)",
            about_credits_title: "Créditos y tecnologías open-source",
            about_credits_body: "Rust · GStreamer · Slint · rustls · ring · zbus · ksni · tray-icon · MttVDD · Jetpack Compose",
            btn_close: "Cerrar",
            modes: [
                "Calidad (hasta 1440p · 20 Mbps · 60 fps)",
                "Equilibrado (900p · 12 Mbps · 60 fps)",
                "Rendimiento (720p · 8 Mbps · 60+ fps)",
            ],
            orientations: [
                "Automática (según tablet)",
                "Horizontal (apaisado)",
                "Vertical (retrato)",
            ],
            inputs: [
                "Pantalla táctil nativa (Multitáctil)",
                "Ratón / Puntero absoluto",
            ],
            encoders: [
                "Automático (GPU)",
                "NVIDIA NVENC",
                "VA-API (Intel/AMD)",
                "Intel QuickSync",
                "AMD AMF (Windows)",
                "Media Foundation (Windows)",
                "OpenH264 (CPU)",
            ],
            codecs: [
                "Automático (HEVC / H.264)",
                "H.264 (AVC)",
                "HEVC (H.265)",
            ],
        },
        Lang::En => &Strings {
            window_title: "JMultiDisplay — Secondary Display",
            subtitle: "Secondary display & touch (USB / WiFi)",
            badge_running: "ACTIVE",
            badge_stopped: "STOPPED",
            sec_usb: "USB Devices (ADB)",
            onboarding_title: "Quick start",
            onboarding_steps: "1. Connect via USB (USB Debugging) or enable local WiFi · 2. Open JMultiDisplay on Android · 3. Click Start streaming",
            onboarding_dismiss: "Dismiss",
            lbl_profile: "Profile:",
            profile_default: "Default (no device)",
            profile_saved: "saved",
            btn_refresh: "Refresh USB",
            btn_connect: "Connect USB now",
            btn_usb_guide: "USB Guide",
            usb_guide_title: "Enable USB Debugging on Android / Fire OS",
            usb_guide_steps: "1. Open Settings -> About phone / tablet.\n2. Tap \"Build number\" 7 times until Developer options unlocks.\n3. Open Developer options and enable \"USB debugging\".\n4. Plug in the USB cable and tap Allow on the RSA prompt.",
            sec_wifi: "WiFi Connection (LAN)",
            lbl_wifi_pin: "Pairing PIN",
            wifi_chk: "Local WiFi (mDNS + TLS + PIN)",
            sec_config: "Configuration",
            lbl_mode: "Mode:",
            lbl_orientation: "Orientation:",
            lbl_position: "Position:",
            pos_pc: "Main PC",
            pos_right: "Right",
            pos_left: "Left",
            pos_top: "Top",
            pos_bottom: "Bottom",
            lbl_input: "Touch input:",
            lbl_encoder: "Encoder:",
            lbl_codec: "Codec:",
            lbl_bitrate: "Bitrate (kbps):",
            bitrate_placeholder: "Auto by mode",
            autostart_chk: "Start with system (minimized)",
            sec_status: "Status & telemetry",
            lbl_telemetry: "Telemetry:",
            btn_start: "Start streaming",
            btn_stop: "Stop streaming",
            btn_tray: "Hide",
            btn_quit: "Quit",
            stopped: "Stopped",
            preparing_usb: "Preparing USB connection...",
            no_usb: "No device detected. Connect Android over USB with USB Debugging enabled.",
            no_auth_usb: "No authorized ADB device found.",
            usb_ready: "ready",
            usb_unauth: "accept the prompt on device",
            tray_toggle_win: "Show / Hide window",
            tray_toggle_srv: "Start / Stop streaming",
            tray_quit: "Quit",
            btn_about: "About",
            about_title: "About JMultiDisplay",
            about_desc: "Virtual secondary display and multitouch extender for Android devices over USB or WiFi.",
            about_author: "Author: Jaludex",
            about_repo: "Repository: https://github.com/Jaludex/jmultidisplay",
            about_license: "License: GPL-3.0-or-later (LICENSE · THIRD_PARTY_LICENSES.md)",
            about_credits_title: "Open-source credits & technologies",
            about_credits_body: "Rust · GStreamer · Slint · rustls · ring · zbus · ksni · tray-icon · MttVDD · Jetpack Compose",
            btn_close: "Close",
            modes: [
                "Quality (up to 1440p · 20 Mbps · 60 fps)",
                "Balanced (900p · 12 Mbps · 60 fps)",
                "Performance (720p · 8 Mbps · 60+ fps)",
            ],
            orientations: [
                "Auto (follow device)",
                "Landscape",
                "Portrait",
            ],
            inputs: [
                "Native touchscreen (Multitouch)",
                "Mouse / Absolute pointer",
            ],
            encoders: [
                "Auto (GPU)",
                "NVIDIA NVENC",
                "VA-API (Intel/AMD)",
                "Intel QuickSync",
                "AMD AMF (Windows)",
                "Media Foundation (Windows)",
                "OpenH264 (CPU)",
            ],
            codecs: [
                "Auto (HEVC / H.264)",
                "H.264 (AVC)",
                "HEVC (H.265)",
            ],
        },
    }
}

fn str_model<S: AsRef<str>>(items: &[S]) -> ModelRc<SharedString> {
    let vec: Vec<SharedString> = items.iter().map(|s| SharedString::from(s.as_ref())).collect();
    ModelRc::new(VecModel::from(vec))
}

slint::slint! {
    #[edition = "1.19"]
    import { Button, CheckBox, ComboBox, LineEdit, VerticalBox, HorizontalBox, GroupBox, ScrollView } from "std-widgets.slint";

    export component MainWindow inherits Window {
        title: root.t-window-title;
        icon: @image-url("assets/logo-128.png");
        preferred-width: 780px;
        preferred-height: 480px;
        min-width: 680px;
        min-height: 420px;

        in-out property <bool> server-running: false;
        in-out property <bool> onboarding-visible: false;
        in-out property <bool> about-visible: false;
        in-out property <string> about-version: "";
        in-out property <bool> usb-guide-visible: false;
        in-out property <bool> wifi-mode: false;
        in-out property <int> lang-index: 0;
        in-out property <string> usb-devices: "";
        in-out property <string> wifi-pin: "";
        in-out property <string> wifi-pairing-text: "";
        in-out property <string> status-text: "";
        in-out property <string> telemetry-text: "0.0 fps | 0 kbps";
        in-out property <int> device-index: 0;
        in-out property <int> mode-index: 0;
        in-out property <int> orientation-index: 0;
        in-out property <int> position-index: 0;
        in-out property <int> input-index: 0;
        in-out property <int> encoder-index: 0;
        in-out property <int> codec-index: 0;
        in-out property <string> bitrate-text: "";

        // Traducciones dinámicas
        in-out property <string> t-window-title: "JMultiDisplay";
        in-out property <string> t-subtitle: "";
        in-out property <string> t-badge-running: "ACTIVE";
        in-out property <string> t-badge-stopped: "STOPPED";
        in-out property <string> t-onboarding-title: "Quick start";
        in-out property <string> t-onboarding-steps: "";
        in-out property <string> t-onboarding-dismiss: "Dismiss";
        in-out property <string> t-sec-usb: "USB";
        in-out property <string> t-lbl-profile: "Profile:";
        in-out property <string> t-btn-refresh: "Refresh";
        in-out property <string> t-btn-connect: "Connect";
        in-out property <string> t-btn-usb-guide: "USB Guide";
        in-out property <string> t-usb-guide-title: "";
        in-out property <string> t-usb-guide-steps: "";
        in-out property <string> t-sec-wifi: "WiFi";
        in-out property <string> t-lbl-wifi-pin: "Pairing PIN";
        in-out property <string> t-wifi-chk: "WiFi (TLS)";
        in-out property <string> t-sec-config: "Config";
        in-out property <string> t-lbl-mode: "Mode:";
        in-out property <string> t-lbl-orientation: "Orientation:";
        in-out property <string> t-lbl-position: "Position:";
        in-out property <string> t-pos-pc: "Main PC";
        in-out property <string> t-pos-right: "Right";
        in-out property <string> t-pos-left: "Left";
        in-out property <string> t-pos-top: "Top";
        in-out property <string> t-pos-bottom: "Bottom";
        in-out property <string> t-lbl-input: "Input:";
        in-out property <string> t-lbl-encoder: "Encoder:";
        in-out property <string> t-lbl-codec: "Codec:";
        in-out property <string> t-lbl-bitrate: "Bitrate:";
        in-out property <string> t-bitrate-placeholder: "";
        in-out property <string> t-autostart-chk: "Start with system";
        in-out property <bool> autostart-enabled: false;
        in-out property <string> t-sec-status: "Status";
        in-out property <string> t-lbl-telemetry: "Telemetry:";
        in-out property <string> t-btn-start: "Start";
        in-out property <string> t-btn-stop: "Stop";
        in-out property <string> t-btn-tray: "Hide";
        in-out property <string> t-btn-quit: "Quit";
        in-out property <string> t-btn-about: "About";
        in-out property <string> t-about-title: "About JMultiDisplay";
        in-out property <string> t-about-desc: "";
        in-out property <string> t-about-author: "";
        in-out property <string> t-about-repo: "";
        in-out property <string> t-about-license: "";
        in-out property <string> t-about-credits-title: "";
        in-out property <string> t-about-credits-body: "";
        in-out property <string> t-btn-close: "Close";
        in-out property <[string]> m-devices: [];
        in-out property <[string]> m-modes: [];
        in-out property <[string]> m-orientations: [];
        in-out property <[string]> m-inputs: [];
        in-out property <[string]> m-encoders: [];
        in-out property <[string]> m-codecs: [];

        callback lang-changed(int);
        callback device-changed(int);
        callback config-changed();
        callback autostart-toggled(bool);
        callback dismiss-onboarding();
        callback refresh-usb();
        callback prepare-usb();
        callback toggle-server();
        callback hide-to-tray();
        callback quit-app();

        VerticalBox {
            padding: 12px;
            spacing: 8px;

            // Cabecera compacta con insignia de estado y selector de idioma
            HorizontalBox {
                padding: 0px;
                spacing: 10px;
                HorizontalLayout {
                    spacing: 8px;
                    horizontal-stretch: 1;
                    Image {
                        source: @image-url("assets/logo-128.png");
                        width: 26px;
                        height: 26px;
                        image-fit: contain;
                    }
                    Text {
                        text: "JMultiDisplay";
                        font-size: 17px;
                        font-weight: 700;
                        vertical-alignment: center;
                    }
                    Text {
                        text: "· " + root.t-subtitle;
                        font-size: 12px;
                        opacity: 0.72;
                        vertical-alignment: center;
                    }
                }
                Rectangle {
                    border-radius: 10px;
                    background: root.server-running ? #16a34a : #64748b;
                    height: 24px;
                    min-width: 82px;
                    Text {
                        text: root.server-running ? root.t-badge-running : root.t-badge-stopped;
                        color: #ffffff;
                        font-size: 11px;
                        font-weight: 700;
                        horizontal-alignment: center;
                        vertical-alignment: center;
                    }
                }
                Button {
                    text: root.t-btn-about;
                    clicked => { root.about-visible = !root.about-visible; }
                }
                ComboBox {
                    model: ["ES", "EN"];
                    current-index <=> root.lang-index;
                    width: 66px;
                    selected => { root.lang-changed(root.lang-index); }
                }
            }

            if root.about-visible : Rectangle {
                border-radius: 6px;
                background: #f8fafc;
                border-width: 1px;
                border-color: #cbd5e1;
                HorizontalBox {
                    padding: 10px;
                    spacing: 12px;
                    Image {
                        source: @image-url("assets/logo-128.png");
                        width: 48px;
                        height: 48px;
                        image-fit: contain;
                    }
                    VerticalLayout {
                        horizontal-stretch: 1;
                        spacing: 3px;
                        Text {
                            text: root.t-about-title + " — JMultiDisplay v" + root.about-version;
                            color: #0f172a;
                            font-size: 12px;
                            font-weight: 700;
                        }
                        Text {
                            text: root.t-about-desc;
                            color: #334155;
                            font-size: 11px;
                            wrap: word-wrap;
                        }
                        Text {
                            text: root.t-about-author + "  ·  " + root.t-about-repo;
                            color: #475569;
                            font-size: 10px;
                            wrap: word-wrap;
                        }
                        Text {
                            text: root.t-about-license;
                            color: #475569;
                            font-size: 10px;
                            wrap: word-wrap;
                        }
                        Text {
                            text: root.t-about-credits-title + ": " + root.t-about-credits-body;
                            color: #475569;
                            font-size: 10px;
                            wrap: word-wrap;
                        }
                    }
                    Button {
                        text: root.t-btn-close;
                        clicked => { root.about-visible = false; }
                    }
                }
            }

            if root.onboarding-visible : Rectangle {
                border-radius: 6px;
                background: #eff6ff;
                border-width: 1px;
                border-color: #93c5fd;
                HorizontalBox {
                    padding: 6px;
                    spacing: 8px;
                    Text {
                        horizontal-stretch: 1;
                        text: root.t-onboarding-title + ": " + root.t-onboarding-steps;
                        color: #1e40af;
                        font-size: 11px;
                        wrap: word-wrap;
                        vertical-alignment: center;
                    }
                    Button {
                        text: root.t-onboarding-dismiss;
                        clicked => { root.dismiss-onboarding(); }
                    }
                }
            }

            // Cuerpo principal en 2 columnas dentro de ScrollView para pantallas de poca altura
            ScrollView {
                vertical-stretch: 1;
                HorizontalLayout {
                    spacing: 10px;
                    alignment: stretch;

                    // Columna izquierda: USB + Estado/telemetría
                    VerticalLayout {
                        horizontal-stretch: 1;
                        spacing: 8px;

                        GroupBox {
                            title: root.t-sec-usb;
                            VerticalBox {
                                spacing: 6px;
                                Text {
                                    text: root.usb-devices;
                                    wrap: word-wrap;
                                    font-size: 12px;
                                }
                                HorizontalBox {
                                    padding: 0px;
                                    Text { text: root.t-lbl-profile; vertical-alignment: center; min-width: 64px; }
                                    ComboBox {
                                        model: root.m-devices;
                                        current-index <=> root.device-index;
                                        enabled: !root.server-running;
                                        selected => { root.device-changed(root.device-index); }
                                    }
                                }
                                HorizontalBox {
                                    padding: 0px;
                                    spacing: 6px;
                                    Button {
                                        text: root.t-btn-refresh;
                                        clicked => { root.refresh-usb(); }
                                    }
                                    Button {
                                        text: root.t-btn-connect;
                                        clicked => { root.prepare-usb(); }
                                    }
                                    Button {
                                        text: root.t-btn-usb-guide;
                                        clicked => { root.usb-guide-visible = !root.usb-guide-visible; }
                                    }
                                }
                                if root.usb-guide-visible : Rectangle {
                                    border-radius: 6px;
                                    background: #f8fafc;
                                    border-width: 1px;
                                    border-color: #cbd5e1;
                                    VerticalLayout {
                                        padding: 8px;
                                        spacing: 3px;
                                        Text {
                                            text: root.t-usb-guide-title;
                                            color: #0f172a;
                                            font-size: 11px;
                                            font-weight: 700;
                                        }
                                        Text {
                                            text: root.t-usb-guide-steps;
                                            color: #334155;
                                            font-size: 11px;
                                            wrap: word-wrap;
                                        }
                                    }
                                }
                            }
                        }

                        GroupBox {
                            title: root.t-sec-wifi;
                            VerticalBox {
                                spacing: 6px;
                                CheckBox {
                                    text: root.t-wifi-chk;
                                    checked <=> root.wifi-mode;
                                    enabled: !root.server-running;
                                }
                                if root.wifi-pin != "" : Rectangle {
                                    border-radius: 6px;
                                    background: #eff6ff;
                                    border-width: 1px;
                                    border-color: #93c5fd;
                                    VerticalLayout {
                                        padding: 8px;
                                        spacing: 2px;
                                        Text {
                                            text: root.t-lbl-wifi-pin;
                                            color: #1e40af;
                                            font-size: 11px;
                                            font-weight: 600;
                                        }
                                        Text {
                                            text: root.wifi-pin;
                                            color: #1d4ed8;
                                            font-size: 24px;
                                            font-weight: 800;
                                        }
                                        if root.wifi-pairing-text != "" : Text {
                                            text: root.wifi-pairing-text;
                                            color: #1e3a8a;
                                            font-size: 11px;
                                            wrap: word-wrap;
                                        }
                                    }
                                }
                            }
                        }

                        GroupBox {
                            title: root.t-sec-status;
                            vertical-stretch: 1;
                            VerticalBox {
                                spacing: 4px;
                                Text {
                                    text: root.status-text;
                                    wrap: word-wrap;
                                    font-size: 12px;
                                }
                                Text {
                                    text: root.t-lbl-telemetry + " " + root.telemetry-text;
                                    font-weight: 600;
                                    font-size: 12px;
                                }
                            }
                        }
                    }

                    // Columna derecha: Posición de pantallas + parámetros de transmisión
                    GroupBox {
                        horizontal-stretch: 1;
                        title: root.t-sec-config;
                        VerticalBox {
                            spacing: 6px;
                            // Vista previa interactiva compacta (posiciones: 0=Der, 1=Izq, 2=Arr, 3=Abajo)
                            HorizontalBox {
                                padding: 0px;
                                Text { text: root.t-lbl-position; vertical-alignment: center; min-width: 96px; }
                                VerticalLayout {
                                    spacing: 3px;
                                    alignment: center;
                                    HorizontalBox {
                                        padding: 0px;
                                        alignment: center;
                                        Rectangle {
                                            width: 72px;
                                            height: 20px;
                                            border-radius: 4px;
                                            background: root.position-index == 2 ? rgb(37, 99, 235) : #e2e8f0;
                                            Text {
                                                text: root.t-pos-top;
                                                color: root.position-index == 2 ? #ffffff : #334155;
                                                font-size: 10px;
                                                font-weight: 600;
                                                horizontal-alignment: center;
                                                vertical-alignment: center;
                                            }
                                            TouchArea {
                                                enabled: !root.server-running;
                                                clicked => { root.position-index = 2; root.config-changed(); }
                                            }
                                        }
                                    }
                                    HorizontalBox {
                                        padding: 0px;
                                        spacing: 3px;
                                        alignment: center;
                                        Rectangle {
                                            width: 66px;
                                            height: 30px;
                                            border-radius: 4px;
                                            background: root.position-index == 1 ? rgb(37, 99, 235) : #e2e8f0;
                                            Text {
                                                text: root.t-pos-left;
                                                color: root.position-index == 1 ? #ffffff : #334155;
                                                font-size: 10px;
                                                font-weight: 600;
                                                horizontal-alignment: center;
                                                vertical-alignment: center;
                                            }
                                            TouchArea {
                                                enabled: !root.server-running;
                                                clicked => { root.position-index = 1; root.config-changed(); }
                                            }
                                        }
                                        Rectangle {
                                            width: 84px;
                                            height: 30px;
                                            border-radius: 4px;
                                            background: #1e293b;
                                            Text {
                                                text: root.t-pos-pc;
                                                color: #f8fafc;
                                                font-size: 10px;
                                                font-weight: 700;
                                                horizontal-alignment: center;
                                                vertical-alignment: center;
                                            }
                                        }
                                        Rectangle {
                                            width: 66px;
                                            height: 30px;
                                            border-radius: 4px;
                                            background: root.position-index == 0 ? rgb(37, 99, 235) : #e2e8f0;
                                            Text {
                                                text: root.t-pos-right;
                                                color: root.position-index == 0 ? #ffffff : #334155;
                                                font-size: 10px;
                                                font-weight: 600;
                                                horizontal-alignment: center;
                                                vertical-alignment: center;
                                            }
                                            TouchArea {
                                                enabled: !root.server-running;
                                                clicked => { root.position-index = 0; root.config-changed(); }
                                            }
                                        }
                                    }
                                    HorizontalBox {
                                        padding: 0px;
                                        alignment: center;
                                        Rectangle {
                                            width: 72px;
                                            height: 20px;
                                            border-radius: 4px;
                                            background: root.position-index == 3 ? rgb(37, 99, 235) : #e2e8f0;
                                            Text {
                                                text: root.t-pos-bottom;
                                                color: root.position-index == 3 ? #ffffff : #334155;
                                                font-size: 10px;
                                                font-weight: 600;
                                                horizontal-alignment: center;
                                                vertical-alignment: center;
                                            }
                                            TouchArea {
                                                enabled: !root.server-running;
                                                clicked => { root.position-index = 3; root.config-changed(); }
                                            }
                                        }
                                    }
                                }
                            }
                            HorizontalBox {
                                padding: 0px;
                                Text { text: root.t-lbl-mode; vertical-alignment: center; min-width: 96px; }
                                ComboBox {
                                    model: root.m-modes;
                                    current-index <=> root.mode-index;
                                    enabled: !root.server-running;
                                    selected => { root.config-changed(); }
                                }
                            }
                            HorizontalBox {
                                padding: 0px;
                                Text { text: root.t-lbl-orientation; vertical-alignment: center; min-width: 96px; }
                                ComboBox {
                                    model: root.m-orientations;
                                    current-index <=> root.orientation-index;
                                    enabled: !root.server-running;
                                    selected => { root.config-changed(); }
                                }
                            }
                            HorizontalBox {
                                padding: 0px;
                                Text { text: root.t-lbl-input; vertical-alignment: center; min-width: 96px; }
                                ComboBox {
                                    model: root.m-inputs;
                                    current-index <=> root.input-index;
                                    enabled: !root.server-running;
                                    selected => { root.config-changed(); }
                                }
                            }
                            HorizontalBox {
                                padding: 0px;
                                Text { text: root.t-lbl-encoder; vertical-alignment: center; min-width: 96px; }
                                ComboBox {
                                    model: root.m-encoders;
                                    current-index <=> root.encoder-index;
                                    enabled: !root.server-running;
                                    selected => { root.config-changed(); }
                                }
                            }
                            HorizontalBox {
                                padding: 0px;
                                Text { text: root.t-lbl-codec; vertical-alignment: center; min-width: 96px; }
                                ComboBox {
                                    model: root.m-codecs;
                                    current-index <=> root.codec-index;
                                    enabled: !root.server-running;
                                    selected => { root.config-changed(); }
                                }
                            }
                            HorizontalBox {
                                padding: 0px;
                                Text { text: root.t-lbl-bitrate; vertical-alignment: center; min-width: 96px; }
                                LineEdit {
                                    text <=> root.bitrate-text;
                                    placeholder-text: root.t-bitrate-placeholder;
                                    enabled: !root.server-running;
                                    edited => { root.config-changed(); }
                                }
                            }
                            CheckBox {
                                text: root.t-autostart-chk;
                                checked <=> root.autostart-enabled;
                                toggled => { root.autostart-toggled(self.checked); }
                            }
                        }
                    }
                }
            }

            // Barra inferior fija de acciones
            HorizontalBox {
                padding: 0px;
                spacing: 8px;
                Button {
                    horizontal-stretch: 1;
                    text: root.server-running ? root.t-btn-stop : root.t-btn-start;
                    primary: true;
                    clicked => { root.toggle-server(); }
                }
                Button {
                    text: root.t-btn-tray;
                    clicked => { root.hide-to-tray(); }
                }
                Button {
                    text: root.t-btn-quit;
                    clicked => { root.quit-app(); }
                }
            }
        }
    }
}

fn apply_lang(win: &MainWindow, lang: Lang) {
    let s = tr(lang);
    win.set_lang_index(lang.index());
    win.set_t_window_title(s.window_title.into());
    win.set_t_subtitle(s.subtitle.into());
    win.set_t_badge_running(s.badge_running.into());
    win.set_t_badge_stopped(s.badge_stopped.into());
    win.set_t_onboarding_title(s.onboarding_title.into());
    win.set_t_onboarding_steps(s.onboarding_steps.into());
    win.set_t_onboarding_dismiss(s.onboarding_dismiss.into());
    win.set_t_sec_usb(s.sec_usb.into());
    win.set_t_lbl_profile(s.lbl_profile.into());
    win.set_t_btn_refresh(s.btn_refresh.into());
    win.set_t_btn_connect(s.btn_connect.into());
    win.set_t_btn_usb_guide(s.btn_usb_guide.into());
    win.set_t_usb_guide_title(s.usb_guide_title.into());
    win.set_t_usb_guide_steps(s.usb_guide_steps.into());
    win.set_t_sec_wifi(s.sec_wifi.into());
    win.set_t_lbl_wifi_pin(s.lbl_wifi_pin.into());
    win.set_t_wifi_chk(s.wifi_chk.into());
    win.set_t_sec_config(s.sec_config.into());
    win.set_t_lbl_mode(s.lbl_mode.into());
    win.set_t_lbl_orientation(s.lbl_orientation.into());
    win.set_t_lbl_position(s.lbl_position.into());
    win.set_t_pos_pc(s.pos_pc.into());
    win.set_t_pos_right(s.pos_right.into());
    win.set_t_pos_left(s.pos_left.into());
    win.set_t_pos_top(s.pos_top.into());
    win.set_t_pos_bottom(s.pos_bottom.into());
    win.set_t_lbl_input(s.lbl_input.into());
    win.set_t_lbl_encoder(s.lbl_encoder.into());
    win.set_t_lbl_codec(s.lbl_codec.into());
    win.set_t_lbl_bitrate(s.lbl_bitrate.into());
    win.set_t_bitrate_placeholder(s.bitrate_placeholder.into());
    win.set_t_autostart_chk(s.autostart_chk.into());
    win.set_t_sec_status(s.sec_status.into());
    win.set_t_lbl_telemetry(s.lbl_telemetry.into());
    win.set_t_btn_start(s.btn_start.into());
    win.set_t_btn_stop(s.btn_stop.into());
    win.set_t_btn_tray(s.btn_tray.into());
    win.set_t_btn_quit(s.btn_quit.into());
    win.set_t_btn_about(s.btn_about.into());
    win.set_t_about_title(s.about_title.into());
    win.set_t_about_desc(s.about_desc.into());
    win.set_t_about_author(s.about_author.into());
    win.set_t_about_repo(s.about_repo.into());
    win.set_t_about_license(s.about_license.into());
    win.set_t_about_credits_title(s.about_credits_title.into());
    win.set_t_about_credits_body(s.about_credits_body.into());
    win.set_t_btn_close(s.btn_close.into());
    win.set_m_modes(str_model(&s.modes));
    win.set_m_orientations(str_model(&s.orientations));
    win.set_m_inputs(str_model(&s.inputs));
    win.set_m_encoders(str_model(&s.encoders));
    win.set_m_codecs(str_model(&s.codecs));
    if !win.get_server_running() {
        win.set_status_text(s.stopped.into());
    }
}

#[derive(Clone, Debug)]
struct AdbDevice {
    serial: String,
    state: String,
    model: String,
}

fn is_valid_adb_serial(serial: &str) -> bool {
    !serial.is_empty()
        && serial.len() <= 128
        && !serial.starts_with('-')
        && serial
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b':' | b'_' | b'-'))
}

fn hidden_command(program: impl AsRef<std::ffi::OsStr>) -> Command {
    #[allow(unused_mut)]
    let mut cmd = Command::new(program);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        // Evita parpadeos de consola al ejecutar `where` o `adb.exe` desde el binario GUI en Windows.
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

fn find_adb_binary() -> PathBuf {
    let adb_name = if cfg!(target_os = "windows") { "adb.exe" } else { "adb" };
    let probe = if cfg!(target_os = "windows") { "where" } else { "which" };
    if let Ok(out) = hidden_command(probe).arg(adb_name).output()
        && out.status.success()
            && let Some(first) = String::from_utf8_lossy(&out.stdout).lines().next() {
                let s = first.trim();
                if !s.is_empty() {
                    return PathBuf::from(s);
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

fn is_bundled_adb(adb_path: &std::path::Path, exe_path: &std::path::Path) -> bool {
    let Some(exe_dir) = exe_path.parent().filter(|p| !p.as_os_str().is_empty()) else {
        return false;
    };
    let adb_canon = std::fs::canonicalize(adb_path).unwrap_or_else(|_| adb_path.to_path_buf());
    let dir_canon = std::fs::canonicalize(exe_dir).unwrap_or_else(|_| exe_dir.to_path_buf());
    adb_canon.starts_with(&dir_canon)
}

/// Detiene el demonio `adb` al salir solo si corresponde al binario empaquetado junto al host.
fn stop_bundled_adb() {
    let adb = find_adb_binary();
    if let Ok(exe) = env::current_exe()
        && is_bundled_adb(&adb, &exe)
    {
        let _ = hidden_command(&adb).arg("kill-server").output();
    }
}

fn list_adb_devices() -> Result<Vec<AdbDevice>, String> {
    let adb = find_adb_binary();
    let out = hidden_command(&adb)
        .args(["devices", "-l"])
        .output()
        .map_err(|e| format!("adb not found ({}): {e}", adb.display()))?;
    if !out.status.success() {
        return Err("error running adb devices".to_string());
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut devices = Vec::new();
    for line in text.lines().skip(1) {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() < 2 {
            continue;
        }
        let serial = parts[0].to_string();
        if !is_valid_adb_serial(&serial) {
            continue;
        }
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

fn format_adb_summary(res: &Result<Vec<AdbDevice>, String>, lang: Lang) -> String {
    let s = tr(lang);
    match res {
        Ok(devs) if devs.is_empty() => s.no_usb.to_string(),
        Ok(devs) => devs
            .iter()
            .map(|d| {
                if d.state == "device" {
                    format!("• {} ({}) — {}", d.model, d.serial, s.usb_ready)
                } else {
                    format!("• {} ({}) — {} ({})", d.model, d.serial, d.state, s.usb_unauth)
                }
            })
            .collect::<Vec<_>>()
            .join("\n"),
        Err(e) => e.clone(),
    }
}

fn prepare_usb_devices(port: u16, lang: Lang, target_serial: Option<&str>) -> String {
    let s = tr(lang);
    let devs = match list_adb_devices() {
        Ok(d) => d,
        Err(e) => return e,
    };
    let mut ready: Vec<_> = devs.into_iter().filter(|d| d.state == "device").collect();
    if let Some(sel) = target_serial.filter(|s| !s.is_empty())
        && ready.iter().any(|d| d.serial == sel) {
            ready.retain(|d| d.serial == sel);
        }
    if ready.is_empty() {
        return s.no_auth_usb.to_string();
    }
    let adb = find_adb_binary();
    let rev = format!("tcp:{port}");
    let mut notes = Vec::new();
    for d in ready {
        let rev_ok = hidden_command(&adb)
            .args(["-s", &d.serial, "reverse", &rev, &rev])
            .status()
            .map(|st| st.success())
            .unwrap_or(false);
        let start_ok = hidden_command(&adb)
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
            .map(|st| st.success())
            .unwrap_or(false);
        notes.push(format!(
            "{}: reverse={}, app={}",
            d.model,
            if rev_ok { "OK" } else { "ERR" },
            if start_ok { "OK" } else { "ERR" }
        ));
    }
    notes.join(" | ")
}

#[derive(Clone, Debug)]
struct DeviceEntry {
    serial: String,
    model: String,
    connected: bool,
    ready: bool,
}

struct ServerState {
    base_cfg: HostConfig,
    lang: Lang,
    profiles: ProfileStore,
    devices: Vec<DeviceEntry>,
    selected_serial: Option<String>,
    onboarding_dismissed: bool,
    stop_flag: Option<Arc<AtomicBool>>,
    handle: Option<JoinHandle<()>>,
}

impl ServerState {
    fn is_running(&self) -> bool {
        self.handle.is_some()
    }
}

fn apply_profile_to_ui(win: &MainWindow, p: &DeviceProfile) {
    win.set_mode_index(mode_str_to_index(&p.mode));
    win.set_orientation_index(orientation_str_to_index(&p.orientation));
    win.set_position_index(position_str_to_index(&p.position));
    win.set_input_index(input_str_to_index(&p.input));
    win.set_encoder_index(encoder_str_to_index(&p.encoder));
    win.set_codec_index(codec_str_to_index(&p.codec));
    win.set_bitrate_text(p.bitrate.as_str().into());
}

fn profile_from_ui(win: &MainWindow, serial: &str, model: &str) -> DeviceProfile {
    DeviceProfile {
        serial: serial.to_string(),
        model: model.to_string(),
        mode: mode_index_to_str(win.get_mode_index()).to_string(),
        orientation: orientation_index_to_str(win.get_orientation_index()).to_string(),
        input: input_index_to_str(win.get_input_index()).to_string(),
        encoder: encoder_index_to_str(win.get_encoder_index()).to_string(),
        bitrate: win.get_bitrate_text().trim().to_string(),
        position: position_index_to_str(win.get_position_index()).to_string(),
        codec: codec_index_to_str(win.get_codec_index()).to_string(),
    }
}

fn save_current_device_profile(win: &MainWindow, state: &Arc<Mutex<ServerState>>) {
    let mut st = state.lock().unwrap();
    let Some(serial) = st.selected_serial.clone().filter(|s| !s.is_empty()) else {
        return;
    };
    let model = st
        .devices
        .iter()
        .find(|d| d.serial == serial)
        .map(|d| d.model.clone())
        .unwrap_or_else(|| "Android".to_string());
    let profile = profile_from_ui(win, &serial, &model);
    st.profiles.upsert(profile);
    st.profiles.save();
}

fn refresh_usb_and_profiles(win: &MainWindow, state: &Arc<Mutex<ServerState>>) {
    let adb_res = list_adb_devices();
    let connected = adb_res.as_ref().ok().cloned().unwrap_or_default();

    let (lang, labels, chosen_idx, profile_to_apply, show_onboarding) = {
        let mut st = state.lock().unwrap();
        let lang = st.lang;
        let s = tr(lang);

        let mut entries = vec![DeviceEntry {
            serial: String::new(),
            model: String::new(),
            connected: false,
            ready: false,
        }];
        let mut seen = std::collections::HashSet::new();
        for d in &connected {
            if seen.insert(d.serial.clone()) {
                entries.push(DeviceEntry {
                    serial: d.serial.clone(),
                    model: d.model.clone(),
                    connected: true,
                    ready: d.state == "device",
                });
            }
        }
        for p in st.profiles.profiles.values() {
            if seen.insert(p.serial.clone()) {
                entries.push(DeviceEntry {
                    serial: p.serial.clone(),
                    model: p.model.clone(),
                    connected: false,
                    ready: false,
                });
            }
        }

        let prev_serial = st.selected_serial.clone();
        let chosen_idx = prev_serial
            .as_deref()
            .filter(|sel| !sel.is_empty())
            .and_then(|sel| entries.iter().position(|e| e.serial == sel))
            .or_else(|| entries.iter().position(|e| e.connected && e.ready))
            .or_else(|| entries.iter().position(|e| e.connected))
            .unwrap_or(0);

        let chosen_serial = (!entries[chosen_idx].serial.is_empty())
            .then(|| entries[chosen_idx].serial.clone());
        let apply_profile = if chosen_serial != prev_serial {
            chosen_serial
                .as_deref()
                .and_then(|ser| st.profiles.get(ser))
                .cloned()
        } else {
            None
        };

        let labels: Vec<String> = entries
            .iter()
            .map(|e| {
                if e.serial.is_empty() {
                    s.profile_default.to_string()
                } else if e.connected {
                    format!(
                        "{} ({}) — {}",
                        e.model,
                        e.serial,
                        if e.ready { s.usb_ready } else { s.usb_unauth }
                    )
                } else {
                    format!("{} ({}) — {}", e.model, e.serial, s.profile_saved)
                }
            })
            .collect();

        let show_onboarding = !st.onboarding_dismissed && connected.is_empty();
        st.devices = entries;
        st.selected_serial = chosen_serial;
        (lang, labels, chosen_idx, apply_profile, show_onboarding)
    };

    win.set_onboarding_visible(show_onboarding);
    win.set_usb_devices(format_adb_summary(&adb_res, lang).into());
    win.set_m_devices(str_model(&labels));
    win.set_device_index(chosen_idx as i32);
    if let Some(p) = profile_to_apply {
        apply_profile_to_ui(win, &p);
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

fn encoder_from_index(idx: i32) -> EncoderChoice {
    match idx {
        1 => EncoderChoice::Nvenc,
        2 => EncoderChoice::Vaapi,
        3 => EncoderChoice::Qsv,
        4 => EncoderChoice::Amf,
        5 => EncoderChoice::Mf,
        6 => EncoderChoice::Openh264,
        _ => EncoderChoice::Auto,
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
    cfg.position = match win.get_position_index() {
        1 => DisplayPosition::Left,
        2 => DisplayPosition::Top,
        3 => DisplayPosition::Bottom,
        _ => DisplayPosition::Right,
    };
    cfg.input_mode = match win.get_input_index() {
        1 => InputMode::Pointer,
        _ => InputMode::Touch,
    };
    cfg.encoder = encoder_from_index(win.get_encoder_index());
    cfg.codec = match win.get_codec_index() {
        1 => CodecChoice::H264,
        2 => CodecChoice::Hevc,
        _ => CodecChoice::Auto,
    };
    let br = win.get_bitrate_text();
    cfg.bitrate_override = br
        .trim()
        .parse::<u32>()
        .ok()
        .filter(|v| (500..=100_000).contains(v));
    if win.get_wifi_mode() {
        cfg.wifi_mode = true;
        cfg.host = "0.0.0.0".to_string();
    }
    cfg
}

fn toggle_server(win_weak: &slint::Weak<MainWindow>, state: &Arc<Mutex<ServerState>>) {
    let (running, lang) = {
        let st = state.lock().unwrap();
        (st.is_running(), st.lang)
    };
    let s = tr(lang);

    if running {
        stop_server(state);
        if let Some(w) = win_weak.upgrade() {
            w.set_server_running(false);
            w.set_wifi_pin("".into());
            w.set_wifi_pairing_text("".into());
            w.set_status_text(s.stopped.into());
            w.set_telemetry_text("0.0 fps | 0 kbps".into());
        }
        return;
    }

    let Some(w) = win_weak.upgrade() else {
        return;
    };
    save_current_device_profile(&w, state);
    let base_cfg = state.lock().unwrap().base_cfg.clone();
    let mut cfg = build_cfg_from_ui(&w, &base_cfg);
    w.set_server_running(true);
    if cfg.wifi_mode {
        let pin = cfg
            .pairing_pin
            .clone()
            .unwrap_or_else(crate::wifi::generate_ephemeral_pin);
        cfg.pairing_pin = Some(pin.clone());
        let formatted_pin = if pin.len() == 6 {
            format!("{} {}", &pin[..3], &pin[3..])
        } else {
            pin.clone()
        };
        let ip = crate::wifi::detect_local_ipv4();
        let fp_short = crate::wifi::load_or_generate_tls_identity(&ip)
            .map(|id| id.fingerprint_hex[..12].to_string())
            .unwrap_or_else(|_| "tls".to_string());
        w.set_wifi_pin(formatted_pin.into());
        w.set_wifi_pairing_text(format!("{ip}:{} · FP: {fp_short}...", cfg.port).into());
        w.set_status_text(format!("WiFi TLS {ip}:{}", cfg.port).into());
    } else {
        w.set_wifi_pin("".into());
        w.set_wifi_pairing_text("".into());
        w.set_status_text(s.preparing_usb.into());
        let usb_note = prepare_usb_devices(cfg.port, lang, None);
        refresh_usb_and_profiles(&w, state);
        w.set_status_text(usb_note.into());
    }

    let stop_flag = Arc::new(AtomicBool::new(false));
    let stop_worker = Arc::clone(&stop_flag);
    let weak_cb = win_weak.clone();
    let on_status: StatusCallback = Arc::new(move |status, tel| {
        let st_txt = status.to_string();
        let tl_txt = tel.to_string();
        let _ = weak_cb.upgrade_in_event_loop(move |win| {
            win.set_status_text(st_txt.into());
            win.set_telemetry_text(tl_txt.into());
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
                win.set_wifi_pin("".into());
                win.set_wifi_pairing_text("".into());
            });
        } else {
            let _ = weak_end.upgrade_in_event_loop(move |win| {
                win.set_server_running(false);
                win.set_wifi_pin("".into());
                win.set_wifi_pairing_text("".into());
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
            String::new()
        }
        fn icon_pixmap(&self) -> Vec<ksni::Icon> {
            vec![ksni::Icon {
                width: 32,
                height: 32,
                data: include_bytes!("../assets/tray-32.argb").to_vec(),
            }]
        }
        fn title(&self) -> String {
            "JMultiDisplay".into()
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
            let lang = self.state.lock().map(|s| s.lang).unwrap_or(Lang::Es);
            let s = tr(lang);
            vec![
                StandardItem {
                    label: s.tray_toggle_win.into(),
                    activate: Box::new(|tray: &mut Self| tray.activate(0, 0)),
                    ..Default::default()
                }
                .into(),
                StandardItem {
                    label: s.tray_toggle_srv.into(),
                    activate: Box::new(|tray: &mut Self| {
                        let w = tray.win_weak.clone();
                        let st = Arc::clone(&tray.state);
                        let _ = slint::invoke_from_event_loop(move || toggle_server(&w, &st));
                    }),
                    ..Default::default()
                }
                .into(),
                MenuItem::Separator,
                StandardItem {
                    label: s.tray_quit.into(),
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
) -> Option<tray_icon::TrayIcon> {
    use tray_icon::menu::{Menu, MenuEvent, MenuItem};
    use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

    let Ok(icon) = Icon::from_rgba(include_bytes!("../assets/tray-32.rgba").to_vec(), 32, 32)
    else {
        return None;
    };

    let lang = state.lock().map(|s| s.lang).unwrap_or(Lang::Es);
    let s = tr(lang);
    let show_item = MenuItem::new(s.tray_toggle_win, true, None);
    let toggle_item = MenuItem::new(s.tray_toggle_srv, true, None);
    let quit_item = MenuItem::new(s.tray_quit, true, None);
    let show_id = show_item.id().clone();
    let toggle_id = toggle_item.id().clone();
    let quit_id = quit_item.id().clone();

    let menu = Menu::new();
    let _ = menu.append_items(&[&show_item, &toggle_item, &quit_item]);

    let Ok(tray) = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .with_tooltip("JMultiDisplay")
        .with_icon(icon)
        .build()
    else {
        return None;
    };

    let w_ev = win_weak.clone();
    let vis_ev = Arc::clone(&visible);
    TrayIconEvent::set_event_handler(Some(move |ev: TrayIconEvent| {
        if matches!(
            ev,
            TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            }
        ) {
            let show = !vis_ev.load(Ordering::Relaxed);
            vis_ev.store(show, Ordering::Relaxed);
            let _ = w_ev.upgrade_in_event_loop(move |win| {
                if show { let _ = win.show(); } else { let _ = win.hide(); }
            });
        }
    }));

    MenuEvent::set_event_handler(Some(Arc::new(move |ev: MenuEvent| {
        if ev.id == show_id {
            let show = !visible.load(Ordering::Relaxed);
            visible.store(show, Ordering::Relaxed);
            let _ = win_weak.upgrade_in_event_loop(move |win| {
                if show { let _ = win.show(); } else { let _ = win.hide(); }
            });
        } else if ev.id == toggle_id {
            let w = win_weak.clone();
            let st = Arc::clone(&state);
            let _ = slint::invoke_from_event_loop(move || toggle_server(&w, &st));
        } else if ev.id == quit_id {
            stop_server(&state);
            let _ = slint::invoke_from_event_loop(|| {
                let _ = slint::quit_event_loop();
            });
        }
    })));

    Some(tray)
}

pub fn run_gui(
    base_cfg: HostConfig,
    global_stop: &'static AtomicBool,
    start_minimized: bool,
) -> Result<(), String> {
    let win = MainWindow::new().map_err(|e| format!("no se pudo crear ventana Slint: {e}"))?;
    win.set_about_version(env!("CARGO_PKG_VERSION").into());
    let initial_lang = Lang::detect();
    apply_lang(&win, initial_lang);
    win.set_autostart_enabled(crate::platform::is_autostart_enabled());
    let tray_visible = Arc::new(AtomicBool::new(!start_minimized));

    let state = Arc::new(Mutex::new(ServerState {
        base_cfg: base_cfg.clone(),
        lang: initial_lang,
        profiles: ProfileStore::load(),
        devices: Vec::new(),
        selected_serial: None,
        onboarding_dismissed: false,
        stop_flag: None,
        handle: None,
    }));
    refresh_usb_and_profiles(&win, &state);

    let w_onb = win.as_weak();
    let st_onb = Arc::clone(&state);
    win.on_dismiss_onboarding(move || {
        if let Ok(mut g) = st_onb.lock() {
            g.onboarding_dismissed = true;
        }
        if let Some(w) = w_onb.upgrade() {
            w.set_onboarding_visible(false);
        }
    });

    let w_lang = win.as_weak();
    let st_lang = Arc::clone(&state);
    win.on_lang_changed(move |idx| {
        let lang = Lang::from_index(idx);
        if let Ok(mut guard) = st_lang.lock() {
            guard.lang = lang;
        }
        if let Some(w) = w_lang.upgrade() {
            apply_lang(&w, lang);
            refresh_usb_and_profiles(&w, &st_lang);
        }
    });

    let w_dev = win.as_weak();
    let st_dev = Arc::clone(&state);
    win.on_device_changed(move |idx| {
        let profile = {
            let mut st = st_dev.lock().unwrap();
            let chosen = usize::try_from(idx)
                .ok()
                .and_then(|i| st.devices.get(i))
                .and_then(|e| (!e.serial.is_empty()).then(|| e.serial.clone()));
            st.selected_serial = chosen.clone();
            chosen.as_deref().and_then(|ser| st.profiles.get(ser)).cloned()
        };
        if let (Some(w), Some(p)) = (w_dev.upgrade(), profile) {
            apply_profile_to_ui(&w, &p);
        }
    });

    let w_cfg = win.as_weak();
    let st_cfg = Arc::clone(&state);
    win.on_config_changed(move || {
        if let Some(w) = w_cfg.upgrade() {
            save_current_device_profile(&w, &st_cfg);
        }
    });

    let w_auto = win.as_weak();
    win.on_autostart_toggled(move |enabled| {
        if let Err(e) = crate::platform::set_autostart_enabled(enabled) {
            eprintln!("Aviso: no se pudo cambiar inicio automático: {e}");
            if let Some(w) = w_auto.upgrade() {
                w.set_autostart_enabled(crate::platform::is_autostart_enabled());
                w.set_status_text(e.into());
            }
        }
    });

    let w_ref = win.as_weak();
    let st_ref = Arc::clone(&state);
    win.on_refresh_usb(move || {
        if let Some(w) = w_ref.upgrade() {
            refresh_usb_and_profiles(&w, &st_ref);
        }
    });

    let w_prep = win.as_weak();
    let st_prep = Arc::clone(&state);
    let port = base_cfg.port;
    win.on_prepare_usb(move || {
        let lang = st_prep.lock().map(|s| s.lang).unwrap_or(Lang::Es);
        if let Some(w) = w_prep.upgrade() {
            let note = prepare_usb_devices(port, lang, None);
            refresh_usb_and_profiles(&w, &st_prep);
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
    let st_close = Arc::clone(&state);
    win.window().on_close_requested(move || {
        vis_close.store(false, Ordering::Relaxed);
        stop_server(&st_close);
        let _ = slint::quit_event_loop();
        slint::CloseRequestResponse::HideWindow
    });

    #[cfg(target_os = "linux")]
    spawn_linux_tray(win.as_weak(), Arc::clone(&state), Arc::clone(&tray_visible));
    #[cfg(target_os = "windows")]
    let _win_tray = spawn_windows_tray(win.as_weak(), Arc::clone(&state), Arc::clone(&tray_visible));

    let timer = slint::Timer::default();
    let st_sig = Arc::clone(&state);
    timer.start(slint::TimerMode::Repeated, std::time::Duration::from_millis(250), move || {
        if global_stop.load(Ordering::Relaxed) {
            stop_server(&st_sig);
            let _ = slint::quit_event_loop();
        }
    });

    if !start_minimized {
        win.show()
            .map_err(|e| format!("error mostrando ventana Slint: {e}"))?;
    }
    let loop_res = slint::run_event_loop_until_quit()
        .map_err(|e| format!("error en bucle Slint: {e}"));
    #[cfg(target_os = "windows")]
    drop(_win_tray);
    stop_server(&state);
    stop_bundled_adb();
    loop_res
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn stop_server_does_not_deadlock_when_worker_locks_state_on_exit() {
        let state = Arc::new(Mutex::new(ServerState {
            base_cfg: HostConfig::default(),
            lang: Lang::Es,
            profiles: ProfileStore::default(),
            devices: Vec::new(),
            selected_serial: None,
            onboarding_dismissed: false,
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

    #[test]
    fn locale_detection_and_adb_serial_validation() {
        assert_eq!(Lang::from_locale("es_ES.UTF-8"), Some(Lang::Es));
        assert_eq!(Lang::from_locale("en_US.UTF-8"), Some(Lang::En));
        assert_eq!(Lang::from_locale("C"), None);

        assert!(is_valid_adb_serial("G0W123456789"));
        assert!(is_valid_adb_serial("192.168.1.10:5555"));
        assert!(!is_valid_adb_serial("-d"));
        assert!(!is_valid_adb_serial("abc;rm -rf /"));
    }

    #[test]
    fn bundled_adb_detection_matches_only_install_tree() {
        let base = env::temp_dir().join("jmd_test_install");
        let exe = base.join("jmultidisplay-host");
        let bundled = base.join("adb").join("adb");
        let external = env::temp_dir().join("android_sdk").join("platform-tools").join("adb");
        assert!(is_bundled_adb(&bundled, &exe));
        assert!(!is_bundled_adb(&external, &exe));
    }
}
