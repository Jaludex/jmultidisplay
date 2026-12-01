use std::fmt;

pub mod fec;

pub const HEADER_SIZE: usize = 13;
pub const HELLO_SIZE: usize = 16;
pub const HELLO_EXT_SIZE: usize = 24;
pub const HELLO_V2_SIZE: usize = 28;
pub const CONFIG_SIZE: usize = 12;
pub const CONFIG_V2_SIZE: usize = 16;
pub const INPUT_SIZE: usize = 10;
pub const FEEDBACK_SIZE: usize = 8;
pub const CODEC_FLAG_H264: u32 = 1 << 0;
pub const CODEC_FLAG_HEVC: u32 = 1 << 1;
pub const MAX_FRAME_PAYLOAD: u32 = 16 * 1024 * 1024;
const QUALITY_MAX_W: u32 = 2560;
const QUALITY_MAX_H: u32 = 1440;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum VideoCodec {
    H264 = 0,
    Hevc = 1,
}

impl TryFrom<u32> for VideoCodec {
    type Error = ProtocolError;

    fn try_from(value: u32) -> Result<Self, Self::Error> {
        match value {
            0 => Ok(Self::H264),
            1 => Ok(Self::Hevc),
            other => Err(ProtocolError::UnknownVideoCodec(other)),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum FrameType {
    Hello = 1,
    Config = 2,
    Video = 3,
    Input = 4,
    Ping = 5,
    Pong = 6,
    Auth = 7,
    AuthResult = 8,
    Feedback = 9,
    UdpSetup = 10,
    RequestIdr = 11,
}

impl TryFrom<u8> for FrameType {
    type Error = ProtocolError;

    fn try_from(value: u8) -> Result<Self, Self::Error> {
        match value {
            1 => Ok(Self::Hello),
            2 => Ok(Self::Config),
            3 => Ok(Self::Video),
            4 => Ok(Self::Input),
            5 => Ok(Self::Ping),
            6 => Ok(Self::Pong),
            7 => Ok(Self::Auth),
            8 => Ok(Self::AuthResult),
            9 => Ok(Self::Feedback),
            10 => Ok(Self::UdpSetup),
            11 => Ok(Self::RequestIdr),
            other => Err(ProtocolError::UnknownFrameType(other)),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameHeader {
    pub frame_type: FrameType,
    pub payload_len: u32,
    pub pts_us: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HelloPayload {
    pub width: u32,
    pub height: u32,
    pub dpi: u32,
    pub refresh_mhz: u32,
    /// Límites máximos del decodificador HW del cliente (0 = desconocido, usa tope del host).
    pub max_codec_w: u32,
    pub max_codec_h: u32,
    /// Máscara de códecs soportados por el cliente (`CODEC_FLAG_*`).
    pub codec_flags: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConfigPayload {
    pub width: u32,
    pub height: u32,
    pub rotation_deg: u32,
    pub codec: VideoCodec,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisplayPlan {
    pub virtual_width: u32,
    pub virtual_height: u32,
    pub config: ConfigPayload,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum InputAction {
    Down = 0,
    Move = 1,
    Up = 2,
}

impl TryFrom<u8> for InputAction {
    type Error = ProtocolError;

    fn try_from(value: u8) -> Result<Self, Self::Error> {
        match value {
            0 => Ok(Self::Down),
            1 => Ok(Self::Move),
            2 => Ok(Self::Up),
            other => Err(ProtocolError::UnknownInputAction(other)),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InputPayload {
    pub action: InputAction,
    pub pointer_id: u8,
    pub x_norm: u32,
    pub y_norm: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProtocolError {
    UnknownFrameType(u8),
    UnknownInputAction(u8),
    UnknownVideoCodec(u32),
    InvalidLength { expected: usize, actual: usize },
}

impl fmt::Display for ProtocolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownFrameType(v) => write!(f, "unknown frame type: {v}"),
            Self::UnknownInputAction(v) => write!(f, "unknown input action: {v}"),
            Self::UnknownVideoCodec(v) => write!(f, "unknown video codec: {v}"),
            Self::InvalidLength { expected, actual } => {
                write!(f, "invalid length: expected {expected}, got {actual}")
            }
        }
    }
}

impl std::error::Error for ProtocolError {}

impl FrameHeader {
    pub fn encode(self) -> [u8; HEADER_SIZE] {
        let mut buf = [0u8; HEADER_SIZE];
        buf[0] = self.frame_type as u8;
        buf[1..5].copy_from_slice(&self.payload_len.to_be_bytes());
        buf[5..13].copy_from_slice(&self.pts_us.to_be_bytes());
        buf
    }

    pub fn decode(buf: &[u8]) -> Result<Self, ProtocolError> {
        if buf.len() != HEADER_SIZE {
            return Err(ProtocolError::InvalidLength {
                expected: HEADER_SIZE,
                actual: buf.len(),
            });
        }
        let frame_type = FrameType::try_from(buf[0])?;
        let payload_len = u32::from_be_bytes(buf[1..5].try_into().unwrap());
        let pts_us = u64::from_be_bytes(buf[5..13].try_into().unwrap());
        Ok(Self {
            frame_type,
            payload_len,
            pts_us,
        })
    }
}

impl HelloPayload {
    pub fn encode(self) -> [u8; HELLO_SIZE] {
        let mut buf = [0u8; HELLO_SIZE];
        buf[0..4].copy_from_slice(&self.width.to_be_bytes());
        buf[4..8].copy_from_slice(&self.height.to_be_bytes());
        buf[8..12].copy_from_slice(&self.dpi.to_be_bytes());
        buf[12..16].copy_from_slice(&self.refresh_mhz.to_be_bytes());
        buf
    }

    pub fn encode_ext(self) -> [u8; HELLO_EXT_SIZE] {
        let mut buf = [0u8; HELLO_EXT_SIZE];
        buf[0..16].copy_from_slice(&self.encode());
        buf[16..20].copy_from_slice(&self.max_codec_w.to_be_bytes());
        buf[20..24].copy_from_slice(&self.max_codec_h.to_be_bytes());
        buf
    }

    pub fn encode_v2(self) -> [u8; HELLO_V2_SIZE] {
        let mut buf = [0u8; HELLO_V2_SIZE];
        buf[0..24].copy_from_slice(&self.encode_ext());
        buf[24..28].copy_from_slice(&self.codec_flags.to_be_bytes());
        buf
    }

    pub fn decode(buf: &[u8]) -> Result<Self, ProtocolError> {
        if buf.len() != HELLO_SIZE && buf.len() != HELLO_EXT_SIZE && buf.len() != HELLO_V2_SIZE {
            return Err(ProtocolError::InvalidLength {
                expected: HELLO_SIZE,
                actual: buf.len(),
            });
        }
        let (max_codec_w, max_codec_h) = if buf.len() >= HELLO_EXT_SIZE {
            (
                u32::from_be_bytes(buf[16..20].try_into().unwrap()),
                u32::from_be_bytes(buf[20..24].try_into().unwrap()),
            )
        } else {
            (0, 0)
        };
        let codec_flags = if buf.len() == HELLO_V2_SIZE {
            u32::from_be_bytes(buf[24..28].try_into().unwrap())
        } else {
            CODEC_FLAG_H264
        };
        Ok(Self {
            width: u32::from_be_bytes(buf[0..4].try_into().unwrap()),
            height: u32::from_be_bytes(buf[4..8].try_into().unwrap()),
            dpi: u32::from_be_bytes(buf[8..12].try_into().unwrap()),
            refresh_mhz: u32::from_be_bytes(buf[12..16].try_into().unwrap()),
            max_codec_w,
            max_codec_h,
            codec_flags,
        })
    }
}

impl ConfigPayload {
    pub fn encode(self) -> [u8; CONFIG_SIZE] {
        let mut buf = [0u8; CONFIG_SIZE];
        buf[0..4].copy_from_slice(&self.width.to_be_bytes());
        buf[4..8].copy_from_slice(&self.height.to_be_bytes());
        buf[8..12].copy_from_slice(&self.rotation_deg.to_be_bytes());
        buf
    }

    pub fn encode_v2(self) -> [u8; CONFIG_V2_SIZE] {
        let mut buf = [0u8; CONFIG_V2_SIZE];
        buf[0..12].copy_from_slice(&self.encode());
        buf[12..16].copy_from_slice(&(self.codec as u32).to_be_bytes());
        buf
    }

    pub fn decode(buf: &[u8]) -> Result<Self, ProtocolError> {
        if buf.len() != CONFIG_SIZE && buf.len() != CONFIG_V2_SIZE {
            return Err(ProtocolError::InvalidLength {
                expected: CONFIG_SIZE,
                actual: buf.len(),
            });
        }
        let codec = if buf.len() == CONFIG_V2_SIZE {
            VideoCodec::try_from(u32::from_be_bytes(buf[12..16].try_into().unwrap()))?
        } else {
            VideoCodec::H264
        };
        Ok(Self {
            width: u32::from_be_bytes(buf[0..4].try_into().unwrap()),
            height: u32::from_be_bytes(buf[4..8].try_into().unwrap()),
            rotation_deg: u32::from_be_bytes(buf[8..12].try_into().unwrap()),
            codec,
        })
    }
}

impl InputPayload {
    pub fn encode(self) -> [u8; INPUT_SIZE] {
        let mut buf = [0u8; INPUT_SIZE];
        buf[0] = self.action as u8;
        buf[1] = self.pointer_id;
        buf[2..6].copy_from_slice(&self.x_norm.to_be_bytes());
        buf[6..10].copy_from_slice(&self.y_norm.to_be_bytes());
        buf
    }

    pub fn decode(buf: &[u8]) -> Result<Self, ProtocolError> {
        if buf.len() != INPUT_SIZE {
            return Err(ProtocolError::InvalidLength {
                expected: INPUT_SIZE,
                actual: buf.len(),
            });
        }
        Ok(Self {
            action: InputAction::try_from(buf[0])?,
            pointer_id: buf[1],
            x_norm: u32::from_be_bytes(buf[2..6].try_into().unwrap()),
            y_norm: u32::from_be_bytes(buf[6..10].try_into().unwrap()),
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FeedbackPayload {
    pub rtt_us: u32,
    pub loss_permille: u16,
    pub rx_fps_x10: u16,
}

impl FeedbackPayload {
    pub fn encode(self) -> [u8; FEEDBACK_SIZE] {
        let mut buf = [0u8; FEEDBACK_SIZE];
        buf[0..4].copy_from_slice(&self.rtt_us.to_be_bytes());
        buf[4..6].copy_from_slice(&self.loss_permille.to_be_bytes());
        buf[6..8].copy_from_slice(&self.rx_fps_x10.to_be_bytes());
        buf
    }

    pub fn decode(buf: &[u8]) -> Result<Self, ProtocolError> {
        if buf.len() != FEEDBACK_SIZE {
            return Err(ProtocolError::InvalidLength {
                expected: FEEDBACK_SIZE,
                actual: buf.len(),
            });
        }
        Ok(Self {
            rtt_us: u32::from_be_bytes(buf[0..4].try_into().unwrap()),
            loss_permille: u16::from_be_bytes(buf[4..6].try_into().unwrap()),
            rx_fps_x10: u16::from_be_bytes(buf[6..8].try_into().unwrap()),
        })
    }
}

/// Controlador AIMD de bitrate para WiFi local: recorta 25% ante congestión/pérdida
/// y recupera +1000 kbps tras 3 ventanas sanas consecutivas.
#[derive(Debug, Clone)]
pub struct AdaptiveBitrateController {
    min_kbps: u32,
    max_kbps: u32,
    current_kbps: u32,
    healthy_streak: u32,
}

impl AdaptiveBitrateController {
    pub fn new(initial_kbps: u32, min_kbps: u32, max_kbps: u32) -> Self {
        let min_k = min_kbps.max(500);
        let max_k = max_kbps.max(min_k);
        Self {
            min_kbps: min_k,
            max_kbps: max_k,
            current_kbps: initial_kbps.clamp(min_k, max_k),
            healthy_streak: 0,
        }
    }

    pub fn current_kbps(&self) -> u32 {
        self.current_kbps
    }

    /// Evalúa una ventana de telemetría y devuelve `Some(nuevo_bitrate_kbps)` si cambió.
    pub fn update(&mut self, rtt_us: u32, loss_permille: u16) -> Option<u32> {
        let prev = self.current_kbps;
        let rtt_ms = rtt_us as f64 / 1000.0;
        if loss_permille >= 20 || rtt_ms > 45.0 {
            self.healthy_streak = 0;
            self.current_kbps = ((self.current_kbps * 3) / 4).max(self.min_kbps);
        } else if loss_permille == 0 && rtt_ms < 20.0 {
            self.healthy_streak += 1;
            if self.healthy_streak >= 3 {
                self.healthy_streak = 0;
                self.current_kbps = (self.current_kbps + 1000).min(self.max_kbps);
            }
        } else {
            self.healthy_streak = 0;
        }
        (self.current_kbps != prev).then_some(self.current_kbps)
    }
}

fn fit_aligned(w: u32, h: u32, max_w: u32, max_h: u32) -> (u32, u32) {
    if w == 0 || h == 0 {
        return (max_w.min(1280), max_h.min(720));
    }
    let scale = (max_w as f64 / w as f64)
        .min(max_h as f64 / h as f64)
        .min(1.0);
    let sw = (((w as f64 * scale).round() as u32) / 8 * 8).clamp(64, max_w);
    let sh = (((h as f64 * scale).round() as u32) / 8 * 8).clamp(64, max_h);
    (sw, sh)
}

/// Negocia el tamaño del monitor virtual y del stream H.264 dentro de `max_enc_w x max_enc_h`.
/// Si el cliente anuncia sus límites HW (`max_codec_w`, `max_codec_h`), los respeta y en modo
/// calidad (>=1080p) permite escalar hasta `QUALITY_MAX_W x QUALITY_MAX_H` si el decodificador lo soporta.
/// En orientación vertical el stream se rota 90° a apaisado para respetar límites HW (ej. 2048x1088).
pub fn plan_display(hello: HelloPayload, max_enc_w: u32, max_enc_h: u32) -> DisplayPlan {
    let (eff_w, eff_h) = if hello.max_codec_w > 0 && hello.max_codec_h > 0 {
        let codec_long = hello.max_codec_w.max(hello.max_codec_h);
        let codec_short = hello.max_codec_w.min(hello.max_codec_h);
        let (cap_w, cap_h) = if max_enc_w >= 1920 && max_enc_h >= 1080 {
            (QUALITY_MAX_W, QUALITY_MAX_H)
        } else {
            (max_enc_w, max_enc_h)
        };
        (cap_w.min(codec_long).max(64), cap_h.min(codec_short).max(64))
    } else {
        (max_enc_w, max_enc_h)
    };

    if hello.width >= hello.height {
        let (enc_w, enc_h) = fit_aligned(hello.width, hello.height, eff_w, eff_h);
        DisplayPlan {
            virtual_width: enc_w,
            virtual_height: enc_h,
            config: ConfigPayload {
                width: enc_w,
                height: enc_h,
                rotation_deg: 0,
                codec: VideoCodec::H264,
            },
        }
    } else {
        let (virt_w, virt_h) = fit_aligned(hello.width, hello.height, eff_h, eff_w);
        DisplayPlan {
            virtual_width: virt_w,
            virtual_height: virt_h,
            config: ConfigPayload {
                width: virt_h,
                height: virt_w,
                rotation_deg: 90,
                codec: VideoCodec::H264,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEST_VECTOR_HELLO: [u8; HEADER_SIZE + HELLO_SIZE] = [
        0x01, 0x00, 0x00, 0x00, 0x10, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x00, 0x00,
        0x07, 0x80, 0x00, 0x00, 0x04, 0xb0, 0x00, 0x00, 0x00, 0xe0, 0x00, 0x00, 0xea, 0x60,
    ];

    const TEST_VECTOR_CONFIG: [u8; HEADER_SIZE + CONFIG_SIZE] = [
        0x02, 0x00, 0x00, 0x00, 0x0c, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x06, 0xc0, 0x00, 0x00, 0x04, 0x38, 0x00, 0x00, 0x00, 0x5a,
    ];

    const TEST_VECTOR_INPUT: [u8; HEADER_SIZE + INPUT_SIZE] = [
        0x04, 0x00, 0x00, 0x00, 0x0a, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x80, 0x00, 0x00, 0x00, 0x40, 0x00,
    ];

    #[test]
    fn hello_roundtrip_matches_shared_vector() {
        let header = FrameHeader {
            frame_type: FrameType::Hello,
            payload_len: HELLO_SIZE as u32,
            pts_us: 0x0102030405060708,
        };
        let payload = HelloPayload {
            width: 1920,
            height: 1200,
            dpi: 224,
            refresh_mhz: 60000,
            max_codec_w: 0,
            max_codec_h: 0,
            codec_flags: CODEC_FLAG_H264,
        };

        let mut encoded = Vec::with_capacity(HEADER_SIZE + HELLO_SIZE);
        encoded.extend_from_slice(&header.encode());
        encoded.extend_from_slice(&payload.encode());
        assert_eq!(encoded.as_slice(), &TEST_VECTOR_HELLO);

        assert_eq!(FrameHeader::decode(&TEST_VECTOR_HELLO[..HEADER_SIZE]), Ok(header));
        assert_eq!(HelloPayload::decode(&TEST_VECTOR_HELLO[HEADER_SIZE..]), Ok(payload));
    }

    #[test]
    fn config_roundtrip_matches_shared_vector() {
        let header = FrameHeader {
            frame_type: FrameType::Config,
            payload_len: CONFIG_SIZE as u32,
            pts_us: 0,
        };
        let payload = ConfigPayload {
            width: 1728,
            height: 1080,
            rotation_deg: 90,
            codec: VideoCodec::H264,
        };

        let mut encoded = Vec::with_capacity(HEADER_SIZE + CONFIG_SIZE);
        encoded.extend_from_slice(&header.encode());
        encoded.extend_from_slice(&payload.encode());
        assert_eq!(encoded.as_slice(), &TEST_VECTOR_CONFIG);

        assert_eq!(FrameHeader::decode(&TEST_VECTOR_CONFIG[..HEADER_SIZE]), Ok(header));
        assert_eq!(ConfigPayload::decode(&TEST_VECTOR_CONFIG[HEADER_SIZE..]), Ok(payload));
    }

    #[test]
    fn input_roundtrip_matches_shared_vector() {
        let header = FrameHeader {
            frame_type: FrameType::Input,
            payload_len: INPUT_SIZE as u32,
            pts_us: 0,
        };
        let payload = InputPayload {
            action: InputAction::Down,
            pointer_id: 0,
            x_norm: 32768,
            y_norm: 16384,
        };

        let mut encoded = Vec::with_capacity(HEADER_SIZE + INPUT_SIZE);
        encoded.extend_from_slice(&header.encode());
        encoded.extend_from_slice(&payload.encode());
        assert_eq!(encoded.as_slice(), &TEST_VECTOR_INPUT);

        assert_eq!(FrameHeader::decode(&TEST_VECTOR_INPUT[..HEADER_SIZE]), Ok(header));
        assert_eq!(InputPayload::decode(&TEST_VECTOR_INPUT[HEADER_SIZE..]), Ok(payload));
    }

    #[test]
    fn plan_display_handles_landscape_and_portrait() {
        let landscape = plan_display(
            HelloPayload {
                width: 1920,
                height: 1200,
                dpi: 240,
                refresh_mhz: 60000,
                max_codec_w: 0,
                max_codec_h: 0,
                codec_flags: CODEC_FLAG_H264,
            },
            1920,
            1080,
        );
        assert_eq!(
            landscape,
            DisplayPlan {
                virtual_width: 1728,
                virtual_height: 1080,
                config: ConfigPayload {
                    width: 1728,
                    height: 1080,
                    rotation_deg: 0,
                    codec: VideoCodec::H264,
                },
            }
        );

        let portrait = plan_display(
            HelloPayload {
                width: 1200,
                height: 1920,
                dpi: 240,
                refresh_mhz: 60000,
                max_codec_w: 0,
                max_codec_h: 0,
                codec_flags: CODEC_FLAG_H264,
            },
            1920,
            1080,
        );
        assert_eq!(
            portrait,
            DisplayPlan {
                virtual_width: 1080,
                virtual_height: 1728,
                config: ConfigPayload {
                    width: 1728,
                    height: 1080,
                    rotation_deg: 90,
                    codec: VideoCodec::H264,
                },
            }
        );
    }

    #[test]
    fn hello_ext_and_codec_cap_negotiation() {
        let poco = HelloPayload {
            width: 2400,
            height: 1080,
            dpi: 395,
            refresh_mhz: 120000,
            max_codec_w: 4096,
            max_codec_h: 2160,
            codec_flags: CODEC_FLAG_H264,
        };
        let raw = poco.encode_ext();
        assert_eq!(HelloPayload::decode(&raw), Ok(poco));

        // En modo calidad, un decodificador 4K aprovecha la resolución nativa 2400x1080.
        let poco_plan = plan_display(poco, 1920, 1080);
        assert_eq!(poco_plan.virtual_width, 2400);
        assert_eq!(poco_plan.virtual_height, 1080);

        // En modo rendimiento, sigue respetando el tope 1280x720.
        let poco_perf = plan_display(poco, 1280, 720);
        assert_eq!(poco_perf.virtual_width, 1280);
        assert_eq!(poco_perf.virtual_height, 576);

        // Fire HD 10 (mt8183) anuncia 2048x1088: nunca excede 1088 de alto.
        let fire = HelloPayload {
            width: 1920,
            height: 1200,
            dpi: 240,
            refresh_mhz: 59800,
            max_codec_w: 2048,
            max_codec_h: 1088,
            codec_flags: CODEC_FLAG_H264,
        };
        let fire_plan = plan_display(fire, 1920, 1080);
        assert!(fire_plan.config.width <= 2048 && fire_plan.config.height <= 1088);
    }

    #[test]
    fn hello_v2_and_config_v2_hevc_roundtrip() {
        let hello = HelloPayload {
            width: 2400,
            height: 1080,
            dpi: 395,
            refresh_mhz: 120000,
            max_codec_w: 4096,
            max_codec_h: 2160,
            codec_flags: CODEC_FLAG_H264 | CODEC_FLAG_HEVC,
        };
        let raw_h = hello.encode_v2();
        assert_eq!(HelloPayload::decode(&raw_h), Ok(hello));

        let cfg = ConfigPayload {
            width: 2400,
            height: 1080,
            rotation_deg: 0,
            codec: VideoCodec::Hevc,
        };
        let raw_c = cfg.encode_v2();
        assert_eq!(ConfigPayload::decode(&raw_c), Ok(cfg));
    }

    #[test]
    fn rejects_unknown_frame_type_and_bad_length() {
        let mut bad = TEST_VECTOR_HELLO[..HEADER_SIZE].to_vec();
        bad[0] = 99;
        assert_eq!(FrameHeader::decode(&bad), Err(ProtocolError::UnknownFrameType(99)));
        assert!(matches!(
            FrameHeader::decode(&bad[..5]),
            Err(ProtocolError::InvalidLength { expected: 13, actual: 5 })
        ));
    }

    #[test]
    fn auth_and_feedback_roundtrip_and_aimd_controller() {
        let auth_hdr = FrameHeader {
            frame_type: FrameType::Auth,
            payload_len: 6,
            pts_us: 0,
        };
        assert_eq!(FrameHeader::decode(&auth_hdr.encode()), Ok(auth_hdr));
        assert_eq!(FrameType::try_from(8), Ok(FrameType::AuthResult));
        assert_eq!(FrameType::try_from(10), Ok(FrameType::UdpSetup));
        assert_eq!(FrameType::try_from(11), Ok(FrameType::RequestIdr));

        let fb = FeedbackPayload {
            rtt_us: 12_500,
            loss_permille: 0,
            rx_fps_x10: 598,
        };
        assert_eq!(FeedbackPayload::decode(&fb.encode()), Ok(fb));

        let mut aimd = AdaptiveBitrateController::new(12_000, 3_000, 20_000);
        // Congestión por RTT > 45 ms reduce 25% -> 9000 kbps.
        assert_eq!(aimd.update(60_000, 0), Some(9_000));
        // Pérdida >= 2% reduce otro 25% -> 6750 kbps.
        assert_eq!(aimd.update(10_000, 30), Some(6_750));
        // 3 ventanas sanas seguidas incrementan +1000 kbps -> 7750 kbps.
        assert_eq!(aimd.update(8_000, 0), None);
        assert_eq!(aimd.update(8_000, 0), None);
        assert_eq!(aimd.update(8_000, 0), Some(7_750));
    }
}
