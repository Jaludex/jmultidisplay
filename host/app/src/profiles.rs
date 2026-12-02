use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

const MODES: &[&str] = &["quality", "balanced", "performance"];
const ORIENTATIONS: &[&str] = &["auto", "landscape", "portrait"];
const INPUTS: &[&str] = &["touch", "pointer"];
const ENCODERS: &[&str] = &["auto", "nvenc", "vaapi", "qsv", "amf", "mf", "openh264"];
const POSITIONS: &[&str] = &["right", "left", "top", "bottom"];
const CODECS: &[&str] = &["auto", "h264", "hevc"];

fn index_to_key(table: &[&'static str], idx: i32) -> &'static str {
    usize::try_from(idx)
        .ok()
        .and_then(|i| table.get(i))
        .copied()
        .unwrap_or(table[0])
}

fn key_to_index(table: &[&str], key: &str) -> i32 {
    table
        .iter()
        .position(|&k| k.eq_ignore_ascii_case(key.trim()))
        .unwrap_or(0) as i32
}

pub fn mode_index_to_str(idx: i32) -> &'static str {
    index_to_key(MODES, idx)
}

pub fn mode_str_to_index(s: &str) -> i32 {
    key_to_index(MODES, s)
}

pub fn orientation_index_to_str(idx: i32) -> &'static str {
    index_to_key(ORIENTATIONS, idx)
}

pub fn orientation_str_to_index(s: &str) -> i32 {
    key_to_index(ORIENTATIONS, s)
}

pub fn input_index_to_str(idx: i32) -> &'static str {
    index_to_key(INPUTS, idx)
}

pub fn input_str_to_index(s: &str) -> i32 {
    key_to_index(INPUTS, s)
}

pub fn encoder_index_to_str(idx: i32) -> &'static str {
    index_to_key(ENCODERS, idx)
}

pub fn encoder_str_to_index(s: &str) -> i32 {
    key_to_index(ENCODERS, s)
}

pub fn position_index_to_str(idx: i32) -> &'static str {
    index_to_key(POSITIONS, idx)
}

pub fn position_str_to_index(s: &str) -> i32 {
    key_to_index(POSITIONS, s)
}

pub fn codec_index_to_str(idx: i32) -> &'static str {
    index_to_key(CODECS, idx)
}

pub fn codec_str_to_index(s: &str) -> i32 {
    key_to_index(CODECS, s)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceProfile {
    pub serial: String,
    pub model: String,
    pub mode: String,
    pub orientation: String,
    pub input: String,
    pub encoder: String,
    #[serde(default)]
    pub bitrate: String,
    #[serde(default)]
    pub position: String,
    #[serde(default)]
    pub codec: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileStore {
    #[serde(default)]
    pub profiles: BTreeMap<String, DeviceProfile>,
}

impl ProfileStore {
    pub fn default_path() -> Option<PathBuf> {
        #[cfg(target_os = "windows")]
        let base = env::var_os("APPDATA")
            .or_else(|| env::var_os("LOCALAPPDATA"))
            .map(PathBuf::from)?;
        #[cfg(not(target_os = "windows"))]
        let base = env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
        Some(base.join("jmultidisplay").join("profiles.json"))
    }

    pub fn load() -> Self {
        Self::default_path()
            .map(|p| Self::load_from(&p))
            .unwrap_or_default()
    }

    pub fn load_from(path: &Path) -> Self {
        let Ok(raw) = fs::read_to_string(path) else {
            return Self::default();
        };
        serde_json::from_str(&raw).unwrap_or_default()
    }

    pub fn save(&self) {
        if let Some(path) = Self::default_path()
            && let Err(e) = self.save_to(&path) {
                eprintln!("Aviso: no se pudieron guardar perfiles en {}: {e}", path.display());
            }
    }

    pub fn save_to(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, json)?;
        fs::rename(&tmp, path)
    }

    pub fn get(&self, serial: &str) -> Option<&DeviceProfile> {
        self.profiles.get(serial)
    }

    pub fn upsert(&mut self, profile: DeviceProfile) {
        if profile.serial.is_empty() {
            return;
        }
        self.profiles.insert(profile.serial.clone(), profile);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_profile_path(name: &str) -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        env::temp_dir()
            .join(format!("jmd_profiles_test_{nonce}_{}", std::process::id()))
            .join(name)
    }

    #[test]
    fn roundtrip_preserves_distinct_device_configs() {
        let path = temp_profile_path("profiles.json");
        let mut store = ProfileStore::default();

        store.upsert(DeviceProfile {
            serial: "G0011J061032072C".to_string(),
            model: "KFMAWI".to_string(),
            mode: mode_index_to_str(2).to_string(),               // performance
            orientation: orientation_index_to_str(1).to_string(), // landscape
            input: input_index_to_str(0).to_string(),             // touch
            encoder: encoder_index_to_str(1).to_string(),         // nvenc
            bitrate: "8000".to_string(),
            position: position_index_to_str(1).to_string(),       // left
            codec: codec_index_to_str(2).to_string(),             // hevc
        });
        store.upsert(DeviceProfile {
            serial: "c2a55d71".to_string(),
            model: "21121210G".to_string(),
            mode: mode_index_to_str(0).to_string(),               // quality
            orientation: orientation_index_to_str(2).to_string(), // portrait
            input: input_index_to_str(1).to_string(),             // pointer
            encoder: encoder_index_to_str(5).to_string(),         // mf
            bitrate: String::new(),
            position: position_index_to_str(3).to_string(),       // bottom
            codec: codec_index_to_str(0).to_string(),             // auto
        });

        store.save_to(&path).expect("save_to");
        let loaded = ProfileStore::load_from(&path);

        let fire = loaded.get("G0011J061032072C").expect("fire profile");
        assert_eq!(mode_str_to_index(&fire.mode), 2);
        assert_eq!(orientation_str_to_index(&fire.orientation), 1);
        assert_eq!(input_str_to_index(&fire.input), 0);
        assert_eq!(encoder_str_to_index(&fire.encoder), 1);
        assert_eq!(fire.bitrate, "8000");
        assert_eq!(position_str_to_index(&fire.position), 1);
        assert_eq!(codec_str_to_index(&fire.codec), 2);

        let poco = loaded.get("c2a55d71").expect("poco profile");
        assert_eq!(mode_str_to_index(&poco.mode), 0);
        assert_eq!(orientation_str_to_index(&poco.orientation), 2);
        assert_eq!(input_str_to_index(&poco.input), 1);
        assert_eq!(encoder_str_to_index(&poco.encoder), 5);
        assert_eq!(poco.bitrate, "");
        assert_eq!(position_str_to_index(&poco.position), 3);
        assert_eq!(codec_str_to_index(&poco.codec), 0);

        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn missing_or_corrupt_file_and_unknown_values_fallback_safely() {
        let path = temp_profile_path("corrupt.json");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "{not valid json").unwrap();

        let store = ProfileStore::load_from(&path);
        assert!(store.profiles.is_empty());
        assert_eq!(mode_str_to_index("unknown"), 0);
        assert_eq!(orientation_str_to_index(""), 0);
        assert_eq!(input_str_to_index("pen"), 0);
        assert_eq!(encoder_str_to_index("x264"), 0);

        let _ = fs::remove_dir_all(path.parent().unwrap());
    }
}
