use std::collections::HashMap;
use std::env;
use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpStream, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use mdns_sd::{ServiceDaemon, ServiceInfo};
use protocol::fec::encode_block_interleaved;
use protocol::{FrameHeader, FrameType, HEADER_SIZE, MAX_FRAME_PAYLOAD};
use qrcode::QrCode;
use qrcode::render::unicode;
use rcgen::generate_simple_self_signed;
use ring::aead::{AES_128_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use ring::rand::{SecureRandom, SystemRandom};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::{ServerConfig, ServerConnection, StreamOwned};
use sha2::{Digest, Sha256};

const MAX_PIN_ATTEMPTS: u32 = 5;
const LOCKOUT_DURATION: Duration = Duration::from_secs(60);
const MDNS_SERVICE_TYPE: &str = "_jmultidisplay._tcp.local.";

pub struct TlsIdentity {
    pub server_config: Arc<ServerConfig>,
    pub fingerprint_hex: String,
    #[allow(dead_code)]
    pub key_path: PathBuf,
}

fn config_dir() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    let base = env::var_os("APPDATA").map(PathBuf::from);
    #[cfg(not(target_os = "windows"))]
    let base = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")));
    base.map(|b| b.join("jmultidisplay"))
}

fn write_secret_file(path: &Path, data: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        let mut f = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(path)?;
        f.write_all(data)
    }
    #[cfg(not(unix))]
    {
        let mut f = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(path)?;
        f.write_all(data)
    }
}

pub fn cert_fingerprint_hex(cert_der: &[u8]) -> String {
    let digest = Sha256::digest(cert_der);
    let mut out = String::with_capacity(digest.len() * 2);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

pub fn load_or_generate_tls_identity_in(dir: &Path, local_ip: &str) -> Result<TlsIdentity, String> {
    let cert_path = dir.join("tls_cert.pem");
    let key_path = dir.join("tls_key.pem");

    let (cert_pem, key_pem) = if cert_path.exists() && key_path.exists() {
        let c = fs::read(&cert_path).map_err(|e| format!("error leyendo tls_cert.pem: {e}"))?;
        let k = fs::read(&key_path).map_err(|e| format!("error leyendo tls_key.pem: {e}"))?;
        (c, k)
    } else {
        let mut sans = vec!["localhost".to_string(), "127.0.0.1".to_string()];
        if !local_ip.is_empty() && !sans.iter().any(|s| s == local_ip) {
            sans.push(local_ip.to_string());
        }
        let ck = generate_simple_self_signed(sans)
            .map_err(|e| format!("error generando certificado TLS: {e}"))?;
        let c = ck.cert.pem().into_bytes();
        let k = ck.key_pair.serialize_pem().into_bytes();
        write_secret_file(&cert_path, &c)
            .map_err(|e| format!("error guardando tls_cert.pem: {e}"))?;
        write_secret_file(&key_path, &k)
            .map_err(|e| format!("error guardando tls_key.pem: {e}"))?;
        (c, k)
    };

    let cert = CertificateDer::from_pem_slice(&cert_pem)
        .map_err(|e| format!("certificado PEM inválido: {e}"))?;
    let key = PrivateKeyDer::from_pem_slice(&key_pem)
        .map_err(|e| format!("clave privada PEM inválida: {e}"))?;
    let fingerprint_hex = cert_fingerprint_hex(cert.as_ref());

    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let cfg = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| format!("error configurando TLS: {e}"))?
        .with_no_client_auth()
        .with_single_cert(vec![cert], key)
        .map_err(|e| format!("error cargando cert/clave TLS: {e}"))?;

    Ok(TlsIdentity {
        server_config: Arc::new(cfg),
        fingerprint_hex,
        key_path,
    })
}

pub fn load_or_generate_tls_identity(local_ip: &str) -> Result<TlsIdentity, String> {
    let dir = config_dir().ok_or("no se pudo determinar directorio de configuración")?;
    load_or_generate_tls_identity_in(&dir, local_ip)
}

pub fn generate_ephemeral_pin() -> String {
    let mut bytes = [0u8; 4];
    if SystemRandom::new().fill(&mut bytes).is_ok() {
        let n = u32::from_le_bytes(bytes) % 1_000_000;
        return format!("{n:06}");
    }
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let mixed = nanos ^ (u64::from(std::process::id()) << 16);
    format!("{:06}", mixed % 1_000_000)
}

pub fn verify_pin_ct(expected: &str, provided: &[u8]) -> bool {
    let exp = expected.as_bytes();
    if exp.is_empty() || exp.len() != provided.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&a, &b) in exp.iter().zip(provided.iter()) {
        diff |= a ^ b;
    }
    diff == 0
}

#[derive(Default)]
pub struct PinRateLimiter {
    failures: HashMap<IpAddr, (u32, Instant)>,
}

impl PinRateLimiter {
    pub fn is_blocked(&mut self, ip: IpAddr) -> bool {
        if let Some((count, last)) = self.failures.get(&ip).copied() {
            if last.elapsed() >= LOCKOUT_DURATION {
                self.failures.remove(&ip);
                return false;
            }
            return count >= MAX_PIN_ATTEMPTS;
        }
        false
    }

    pub fn record_failure(&mut self, ip: IpAddr) -> u32 {
        let now = Instant::now();
        if self.failures.len() > 256 {
            self.failures.retain(|_, (_, last)| last.elapsed() < LOCKOUT_DURATION);
        }
        let entry = self.failures.entry(ip).or_insert((0, now));
        if entry.1.elapsed() >= LOCKOUT_DURATION {
            *entry = (1, now);
        } else {
            entry.0 = entry.0.saturating_add(1);
            entry.1 = now;
        }
        entry.0
    }

    pub fn record_success(&mut self, ip: IpAddr) {
        self.failures.remove(&ip);
    }
}

pub fn detect_local_ipv4() -> String {
    if let Ok(sock) = UdpSocket::bind("0.0.0.0:0")
        && sock.connect("8.8.8.8:80").is_ok()
            && let Ok(addr) = sock.local_addr()
                && !addr.ip().is_loopback() {
                    return addr.ip().to_string();
                }
    "127.0.0.1".to_string()
}

pub fn build_pairing_uri(ip: &str, port: u16, pin: &str, fingerprint_hex: &str) -> String {
    format!("jmd://{ip}:{port}?pin={pin}&fp={fingerprint_hex}")
}

pub fn render_qr_ascii(uri: &str) -> String {
    match QrCode::new(uri.as_bytes()) {
        Ok(code) => code
            .render::<unicode::Dense1x2>()
            .dark_color(unicode::Dense1x2::Light)
            .light_color(unicode::Dense1x2::Dark)
            .quiet_zone(true)
            .build(),
        Err(_) => uri.to_string(),
    }
}

pub struct MdnsAdvertiser {
    daemon: ServiceDaemon,
    fullname: String,
}

impl MdnsAdvertiser {
    pub fn start(port: u16, ip: &str, fingerprint_hex: &str) -> Result<Self, String> {
        let daemon = ServiceDaemon::new()
            .map_err(|e| format!("error iniciando mDNS daemon: {e}"))?;
        let host_label = env::var("HOSTNAME")
            .or_else(|_| env::var("COMPUTERNAME"))
            .unwrap_or_else(|_| "JMultiDisplay".to_string());
        let instance = format!("JMultiDisplay ({host_label})");
        let host_fqdn = format!(
            "{}.local.",
            host_label
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '-' })
                .collect::<String>()
        );
        let props = [
            ("fp", fingerprint_hex),
            ("tls", "1"),
            ("ver", "2"),
        ];
        let mut info = ServiceInfo::new(
            MDNS_SERVICE_TYPE,
            &instance,
            &host_fqdn,
            ip,
            port,
            &props[..],
        )
        .map_err(|e| format!("error construyendo ServiceInfo mDNS: {e}"))?;
        if ip == "127.0.0.1" || ip == "0.0.0.0" {
            info = info.enable_addr_auto();
        }
        let fullname = info.get_fullname().to_string();
        daemon
            .register(info)
            .map_err(|e| format!("error registrando servicio mDNS: {e}"))?;
        Ok(Self { daemon, fullname })
    }
}

impl Drop for MdnsAdvertiser {
    fn drop(&mut self) {
        let _ = self.daemon.unregister(&self.fullname);
        let _ = self.daemon.shutdown();
    }
}

#[derive(Clone)]
pub enum TransportWriter {
    Plain(Arc<Mutex<TcpStream>>),
    Tls(Arc<Mutex<StreamOwned<ServerConnection, TcpStream>>>),
}

impl TransportWriter {
    pub fn write_frame(
        &self,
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
        match self {
            Self::Plain(m) => {
                let mut s = m.lock().unwrap_or_else(|e| e.into_inner());
                s.write_all(&header)?;
                if !payload.is_empty() {
                    s.write_all(payload)?;
                }
                Ok(())
            }
            Self::Tls(m) => {
                let mut s = m.lock().unwrap_or_else(|e| e.into_inner());
                s.write_all(&header)?;
                if !payload.is_empty() {
                    s.write_all(payload)?;
                }
                s.flush()?;
                Ok(())
            }
        }
    }

    pub fn shutdown(&self) {
        match self {
            Self::Plain(m) => {
                if let Ok(s) = m.lock() {
                    let _ = s.shutdown(std::net::Shutdown::Both);
                }
            }
            Self::Tls(m) => {
                if let Ok(s) = m.lock() {
                    let _ = s.sock.shutdown(std::net::Shutdown::Both);
                }
            }
        }
    }
}

/// Lector incremental compatible con `Plain` y `Tls` con timeout corto para no bloquear `write_frame`.
pub struct TransportReader {
    writer: TransportWriter,
    rx_buf: Vec<u8>,
}

impl TransportReader {
    pub fn new(writer: TransportWriter) -> Self {
        Self {
            writer,
            rx_buf: Vec::with_capacity(4096),
        }
    }

    fn try_pop_frame(&mut self) -> std::io::Result<Option<(FrameHeader, Vec<u8>)>> {
        if self.rx_buf.len() < HEADER_SIZE {
            return Ok(None);
        }
        let header = FrameHeader::decode(&self.rx_buf[..HEADER_SIZE])
            .map_err(|e| std::io::Error::new(ErrorKind::InvalidData, e.to_string()))?;
        if header.payload_len > MAX_FRAME_PAYLOAD.min(64 * 1024) {
            return Err(std::io::Error::new(
                ErrorKind::InvalidData,
                format!("payload demasiado grande: {} bytes", header.payload_len),
            ));
        }
        let total = HEADER_SIZE + header.payload_len as usize;
        if self.rx_buf.len() < total {
            return Ok(None);
        }
        let payload = self.rx_buf[HEADER_SIZE..total].to_vec();
        self.rx_buf.drain(..total);
        Ok(Some((header, payload)))
    }

    fn poll_once(&mut self) -> std::io::Result<usize> {
        let mut tmp = [0u8; 2048];
        // Lectura no-bloqueante puntual para no retener el Mutex frente a write_frame.
        let res = match &self.writer {
            TransportWriter::Plain(m) => {
                let mut s = m.lock().unwrap_or_else(|e| e.into_inner());
                let _ = s.set_nonblocking(true);
                let r = s.read(&mut tmp);
                let _ = s.set_nonblocking(false);
                r
            }
            TransportWriter::Tls(m) => {
                let mut s = m.lock().unwrap_or_else(|e| e.into_inner());
                let _ = s.sock.set_nonblocking(true);
                let r = s.read(&mut tmp);
                let _ = s.sock.set_nonblocking(false);
                r
            }
        };
        match res {
            Ok(0) => Err(std::io::Error::new(ErrorKind::UnexpectedEof, "EOF")),
            Ok(n) => {
                self.rx_buf.extend_from_slice(&tmp[..n]);
                Ok(n)
            }
            Err(e) => Err(e),
        }
    }

    pub fn read_frame_blocking(&mut self, timeout: Duration) -> std::io::Result<(FrameHeader, Vec<u8>)> {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(frame) = self.try_pop_frame()? {
                return Ok(frame);
            }
            match self.poll_once() {
                Ok(_) => continue,
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                    if Instant::now() >= deadline {
                        return Err(std::io::Error::new(ErrorKind::TimedOut, "read timeout"));
                    }
                    std::thread::sleep(Duration::from_millis(2));
                }
                Err(e) => return Err(e),
            }
        }
    }

    pub fn read_frame_poll(&mut self) -> std::io::Result<Option<(FrameHeader, Vec<u8>)>> {
        if let Some(frame) = self.try_pop_frame()? {
            return Ok(Some(frame));
        }
        match self.poll_once() {
            Ok(_) => self.try_pop_frame(),
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => Ok(None),
            Err(e) => Err(e),
        }
    }
}

pub fn accept_tls_and_authenticate(
    stream: TcpStream,
    tls_cfg: &Arc<ServerConfig>,
    expected_pin: &str,
    peer_ip: IpAddr,
    limiter: &Arc<Mutex<PinRateLimiter>>,
) -> Result<(TransportWriter, TransportReader), String> {
    if limiter.lock().unwrap_or_else(|e| e.into_inner()).is_blocked(peer_ip) {
        return Err(format!("IP bloqueada temporalmente por demasiados PIN inválidos: {peer_ip}"));
    }

    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let conn = ServerConnection::new(Arc::clone(tls_cfg))
        .map_err(|e| format!("error creando ServerConnection TLS: {e}"))?;
    let mut tls_stream = StreamOwned::new(conn, stream);
    // Completa handshake TLS explícitamente antes de leer AUTH.
    tls_stream
        .conn
        .complete_io(&mut tls_stream.sock)
        .map_err(|e| format!("handshake TLS fallido (¿cliente sin TLS?): {e}"))?;

    // Lecturas usan non-blocking puntual en poll_once; escrituras permanecen bloqueantes sin timeout corto.
    let _ = tls_stream.sock.set_read_timeout(None);
    let writer = TransportWriter::Tls(Arc::new(Mutex::new(tls_stream)));
    let mut reader = TransportReader::new(writer.clone());

    let (hdr, payload) = reader
        .read_frame_blocking(Duration::from_secs(5))
        .map_err(|e| format!("error leyendo AUTH: {e}"))?;
    if hdr.frame_type != FrameType::Auth {
        let _ = writer.write_frame(FrameType::AuthResult, 0, &[0]);
        return Err(format!("se esperaba AUTH tras TLS, llegó {:?}", hdr.frame_type));
    }

    if !verify_pin_ct(expected_pin, &payload) {
        let count = limiter.lock().unwrap_or_else(|e| e.into_inner()).record_failure(peer_ip);
        let _ = writer.write_frame(FrameType::AuthResult, 0, &[0]);
        writer.shutdown();
        return Err(format!("PIN inválido desde {peer_ip} (intento {count}/{MAX_PIN_ATTEMPTS})"));
    }

    limiter.lock().unwrap_or_else(|e| e.into_inner()).record_success(peer_ip);
    writer
        .write_frame(FrameType::AuthResult, 0, &[1])
        .map_err(|e| format!("error enviando AUTH_RESULT: {e}"))?;
    Ok((writer, reader))
}

pub struct UdpVideoSender {
    sock: UdpSocket,
    aead: LessSafeKey,
    next_block_id: AtomicU32,
}

impl UdpVideoSender {
    pub fn new(peer_ip: IpAddr, client_port: u16) -> Result<(Self, [u8; 16]), String> {
        let mut key = [0u8; 16];
        SystemRandom::new()
            .fill(&mut key)
            .map_err(|_| "error generando clave UDP AES-GCM".to_string())?;
        let unbound = UnboundKey::new(&AES_128_GCM, &key)
            .map_err(|_| "clave AES-128-GCM inválida".to_string())?;
        let bind_addr = if peer_ip.is_ipv6() { "[::]:0" } else { "0.0.0.0:0" };
        let sock = UdpSocket::bind(bind_addr)
            .map_err(|e| format!("error abriendo socket UDP de video: {e}"))?;
        sock.connect(SocketAddr::new(peer_ip, client_port))
            .map_err(|e| format!("error conectando socket UDP a {peer_ip}:{client_port}: {e}"))?;
        let sock_ref = socket2::SockRef::from(&sock);
        let _ = sock_ref.set_send_buffer_size(256 * 1024);
        if peer_ip.is_ipv4() {
            let _ = sock_ref.set_tos(0x88); // DSCP AF41 / WMM AC_VI (Video)
        }
        Ok((
            Self {
                sock,
                aead: LessSafeKey::new(unbound),
                next_block_id: AtomicU32::new(1),
            },
            key,
        ))
    }

    pub fn send_au(&self, pts_us: u64, au: &[u8]) -> std::io::Result<()> {
        let block_id = self.next_block_id.fetch_add(1, Ordering::Relaxed);
        let mut pkt = Vec::with_capacity(8 + au.len());
        pkt.extend_from_slice(&pts_us.to_be_bytes());
        pkt.extend_from_slice(au);

        let k = (4 + pkt.len()).div_ceil(1200).clamp(1, 256) as u16;
        let p = if k >= 12 { 4 } else if k >= 4 { 2 } else { 1 };
        let shards = encode_block_interleaved(block_id, &pkt, k, p);
        let groups = shards.len().saturating_sub(1) / 3;
        let step_us = if shards.len() > 4 {
            (6_000 / groups.max(1)).clamp(150, 350) as u64
        } else {
            0
        };

        let bid_bytes = block_id.to_be_bytes();
        for (idx, shard) in shards.iter().enumerate() {
            let sid_bytes = shard.shard_idx.to_be_bytes();
            let nonce_bytes = [
                0, 0, 0, 0,
                bid_bytes[0], bid_bytes[1], bid_bytes[2], bid_bytes[3],
                sid_bytes[0], sid_bytes[1],
                0, 0,
            ];
            let plain = shard.encode();
            let mut wire = Vec::with_capacity(12 + plain.len() + AES_128_GCM.tag_len());
            wire.extend_from_slice(&nonce_bytes);
            wire.extend_from_slice(&plain);

            let (nonce_slice, payload_slice) = wire.split_at_mut(12);
            let tag = self
                .aead
                .seal_in_place_separate_tag(
                    Nonce::try_assume_unique_for_key(nonce_slice)
                        .map_err(|_| std::io::Error::other("nonce inválido"))?,
                    Aad::empty(),
                    payload_slice,
                )
                .map_err(|_| std::io::Error::other("error cifrando fragmento UDP"))?;
            wire.extend_from_slice(tag.as_ref());

            self.sock.send(&wire)?;
            if step_us > 0 && idx + 1 < shards.len() && idx % 3 == 2 {
                std::thread::sleep(Duration::from_micros(step_us));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn tls_identity_persists_with_0600_perms_and_pin_verifier_is_strict() {
        let dir = env::temp_dir().join(format!("jmd_tls_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let id1 = load_or_generate_tls_identity_in(&dir, "192.168.0.10").unwrap();
        let id2 = load_or_generate_tls_identity_in(&dir, "192.168.0.10").unwrap();
        assert_eq!(id1.fingerprint_hex, id2.fingerprint_hex);
        assert_eq!(id1.fingerprint_hex.len(), 64);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&id1.key_path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }

        assert!(verify_pin_ct("123456", b"123456"));
        assert!(!verify_pin_ct("123456", b"123457"));
        assert!(!verify_pin_ct("123456", b"12345"));
        let pin = generate_ephemeral_pin();
        assert_eq!(pin.len(), 6);
        assert!(pin.bytes().all(|b| b.is_ascii_digit()));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn tls_rejects_plaintext_and_rate_limits_wrong_pin() {
        let dir = env::temp_dir().join(format!("jmd_tls_sec_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let id = load_or_generate_tls_identity_in(&dir, "127.0.0.1").unwrap();
        let limiter = Arc::new(Mutex::new(PinRateLimiter::default()));

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        // 1) Cliente en texto plano debe fallar el handshake TLS.
        let srv_cfg = Arc::clone(&id.server_config);
        let lim_clone = Arc::clone(&limiter);
        let h1 = std::thread::spawn(move || {
            let (sock, peer) = listener.accept().unwrap();
            let res = accept_tls_and_authenticate(sock, &srv_cfg, "654321", peer.ip(), &lim_clone);
            assert!(res.is_err());

            // 2) Simula 5 intentos fallidos de rate limiting sobre la misma IP.
            let mut l = lim_clone.lock().unwrap();
            for _ in 0..5 {
                l.record_failure(peer.ip());
            }
            assert!(l.is_blocked(peer.ip()));
        });

        let mut plain = TcpStream::connect(addr).unwrap();
        let _ = plain.write_all(&FrameHeader {
            frame_type: FrameType::Hello,
            payload_len: 0,
            pts_us: 0,
        }.encode());
        h1.join().unwrap();

        let uri = build_pairing_uri("192.168.0.239", 27183, "654321", &id.fingerprint_hex);
        assert!(uri.starts_with("jmd://192.168.0.239:27183?pin=654321&fp="));
        assert!(render_qr_ascii(&uri).contains('█') || render_qr_ascii(&uri).contains('▀'));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn poll_reader_does_not_block_writer_when_idle() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let client = TcpStream::connect(addr).unwrap();
        let (server, _) = listener.accept().unwrap();
        let _ = client;

        let writer = TransportWriter::Plain(Arc::new(Mutex::new(server)));
        let mut reader = TransportReader::new(writer.clone());

        let t0 = Instant::now();
        assert!(reader.read_frame_poll().unwrap().is_none());
        assert!(t0.elapsed() < Duration::from_millis(50));
        writer.write_frame(FrameType::Pong, 42, b"ok").unwrap();
    }

    #[test]
    fn udp_sender_aes_gcm_and_fec_recovers_dropped_shard() {
        use protocol::fec::{FecDecoder, FecShard};

        let rx = UdpSocket::bind("127.0.0.1:0").unwrap();
        rx.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
        let port = rx.local_addr().unwrap().port();
        let (tx, key) = UdpVideoSender::new("127.0.0.1".parse().unwrap(), port).unwrap();

        let payload: Vec<u8> = (0..3100usize).map(|i| ((i * 17) % 251) as u8).collect();
        tx.send_au(987_654, &payload).unwrap();

        let open_key = LessSafeKey::new(UnboundKey::new(&AES_128_GCM, &key).unwrap());
        let mut decoder = FecDecoder::new(8);
        let mut recovered = None;
        let mut pkt = [0u8; 2048];
        // Con ~3108 B -> k=3 + 1 paridad = 4 datagramas; descartamos el primero (#0).
        for idx in 0..4 {
            let n = rx.recv(&mut pkt).unwrap();
            if idx == 0 {
                continue;
            }
            let nonce = Nonce::try_assume_unique_for_key(&pkt[..12]).unwrap();
            let mut body = pkt[12..n].to_vec();
            let plain = open_key.open_in_place(nonce, Aad::empty(), &mut body).unwrap();
            let shard = FecShard::decode(plain).unwrap();
            if let Some(full) = decoder.push_shard(shard) {
                recovered = Some(full);
            }
        }
        let recovered = recovered.expect("FEC debe recuperar AU tras perder 1 datagrama");
        assert_eq!(&recovered[..8], &987_654u64.to_be_bytes());
        assert_eq!(&recovered[8..], payload.as_slice());

        // Con ~4908 B -> k=5, p=2 => 7 datagramas; perdemos ráfaga de 2 consecutivos (#1 y #2).
        let burst_payload: Vec<u8> = (0..4900usize).map(|i| ((i * 23) % 251) as u8).collect();
        tx.send_au(123_456, &burst_payload).unwrap();
        let mut burst_rec = None;
        for idx in 0..7 {
            let n = rx.recv(&mut pkt).unwrap();
            if idx == 1 || idx == 2 {
                continue;
            }
            let nonce = Nonce::try_assume_unique_for_key(&pkt[..12]).unwrap();
            let mut body = pkt[12..n].to_vec();
            let plain = open_key.open_in_place(nonce, Aad::empty(), &mut body).unwrap();
            let shard = FecShard::decode(plain).unwrap();
            if let Some(full) = decoder.push_shard(shard) {
                burst_rec = Some(full);
            }
        }
        let burst_rec = burst_rec.expect("FEC intercalado debe recuperar ráfaga de 2 pérdidas");
        assert_eq!(&burst_rec[..8], &123_456u64.to_be_bytes());
        assert_eq!(&burst_rec[8..], burst_payload.as_slice());
    }
}
