use std::sync::atomic::AtomicBool;

use protocol::InputPayload;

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

pub fn install_signal_handlers(_stop: &'static AtomicBool) {}

pub struct VirtualDisplay {
    pub layout: DesktopLayout,
}

impl VirtualDisplay {
    pub fn spawn(_width: u32, _height: u32) -> Result<Self, String> {
        Err("backend de Windows (VDD + DXGI) pendiente para F3".to_string())
    }

    pub fn capture_source_desc(&self, _keepalive_ms: u32, _download_format: Option<&str>, _rotate_90: bool) -> String {
        String::new()
    }

    pub fn pw_serial(&self) -> u64 {
        0
    }

    pub fn align_and_wake(&self) {}
}

pub enum InputInjector {
    Stub,
}

impl InputInjector {
    pub fn create(_mode: InputMode, _layout: DesktopLayout) -> Result<(Self, String), String> {
        Err("inyección de input en Windows pendiente para F3".to_string())
    }

    pub fn inject(&mut self, _input: InputPayload) {}
}
