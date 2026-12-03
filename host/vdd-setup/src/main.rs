use std::fs;
use std::path::{Path, PathBuf};

const PE_MACHINE_AMD64: u16 = 0x8664;

fn is_amd64_pe_bytes(data: &[u8]) -> bool {
    if data.len() < 0x40 || &data[0..2] != b"MZ" {
        return false;
    }
    let pe_off = u32::from_le_bytes([data[0x3c], data[0x3d], data[0x3e], data[0x3f]]) as usize;
    if pe_off + 6 > data.len() || &data[pe_off..pe_off + 4] != b"PE\0\0" {
        return false;
    }
    let machine = u16::from_le_bytes([data[pe_off + 4], data[pe_off + 5]]);
    machine == PE_MACHINE_AMD64
}

fn decode_inf_bytes(bytes: &[u8]) -> String {
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        let u16s: Vec<u16> = rest
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&c| u16::from_le_bytes(c))
            .collect();
        String::from_utf16_lossy(&u16s)
    } else if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        let u16s: Vec<u16> = rest
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&c| u16::from_be_bytes(c))
            .collect();
        String::from_utf16_lossy(&u16s)
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    }
}

fn inf_supports_amd64(content: &str) -> bool {
    content.to_ascii_lowercase().contains("ntamd64")
}

fn validate_vdd_inf_path(inf_path: &Path) -> Result<PathBuf, String> {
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

    let inf_bytes = fs::read(&canonical)
        .map_err(|e| format!("no se pudo leer {}: {e}", canonical.display()))?;
    let inf_text = decode_inf_bytes(&inf_bytes);
    if !inf_supports_amd64(&inf_text) {
        return Err(format!(
            "{} no declara soporte NTamd64 (posible driver ARM64 incompatible con Windows x64)",
            canonical.display()
        ));
    }

    let dll_path = canonical
        .parent()
        .map(|d| d.join("MttVDD.dll"))
        .ok_or_else(|| "no se pudo resolver la carpeta de MttVDD.inf".to_string())?;
    let dll_bytes = fs::read(&dll_path)
        .map_err(|e| format!("no se pudo leer {}: {e}", dll_path.display()))?;
    if !is_amd64_pe_bytes(&dll_bytes) {
        return Err(format!(
            "{} no es un binario PE AMD64/x64 válido",
            dll_path.display()
        ));
    }

    Ok(canonical)
}

#[cfg(target_os = "windows")]
mod win {
    use std::mem::{size_of, zeroed};
    use std::path::Path;
    use std::ptr::{null, null_mut};

    use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
        CM_Enable_DevNode, CM_Get_DevNode_Status, CR_SUCCESS, DICD_GENERATE_ID,
        DIF_REGISTERDEVICE, DIF_REMOVE, DIGCF_PRESENT, DN_STARTED, HDEVINFO, INSTALLFLAG_FORCE,
        INSTALLFLAG_NONINTERACTIVE, SP_DEVINFO_DATA, SPDRP_HARDWAREID, SetupDiCallClassInstaller,
        SetupDiCreateDeviceInfoList, SetupDiCreateDeviceInfoW, SetupDiDestroyDeviceInfoList,
        SetupDiEnumDeviceInfo, SetupDiGetClassDevsW, SetupDiGetDeviceRegistryPropertyW,
        SetupDiSetDeviceRegistryPropertyW, UpdateDriverForPlugAndPlayDevicesW,
    };
    use windows_sys::Win32::Foundation::{BOOL, FALSE, GetLastError, INVALID_HANDLE_VALUE};
    use windows_sys::core::GUID;

    use crate::validate_vdd_inf_path;

    const MTTVDD_HWID: &str = r"Root\MttVDD";
    const CM_PROB_DISABLED: u32 = 22;
    const GUID_DEVCLASS_DISPLAY: GUID = GUID {
        data1: 0x4d36_e968,
        data2: 0xe325,
        data3: 0x11ce,
        data4: [0xbf, 0xc1, 0x08, 0x00, 0x2b, 0xe1, 0x03, 0x18],
    };

    fn to_wide_z(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn strip_win32_verbatim_prefix(path: &Path) -> String {
        let s = path.to_string_lossy();
        s.strip_prefix(r"\\?\").unwrap_or(&s).to_string()
    }

    pub(crate) fn multi_sz_contains_hwid(buf: &[u16], target: &str) -> bool {
        buf.split(|&c| c == 0)
            .filter(|part| !part.is_empty())
            .any(|part| String::from_utf16_lossy(part).eq_ignore_ascii_case(target))
    }

    fn device_has_mttvdd_hwid(dev_info: HDEVINFO, dev_data: &mut SP_DEVINFO_DATA) -> bool {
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

    /// Devuelve `(status, problem, devinst)` del primer nodo `Root\MttVDD` activo (`DIGCF_PRESENT`).
    fn find_present_mttvdd_node() -> Option<(u32, u32, u32)> {
        let dev_info =
            unsafe { SetupDiGetClassDevsW(&GUID_DEVCLASS_DISPLAY, null(), null_mut(), DIGCF_PRESENT) };
        if dev_info == INVALID_HANDLE_VALUE as isize {
            return None;
        }
        let mut idx = 0u32;
        let mut found = None;
        loop {
            let mut dev_data: SP_DEVINFO_DATA = unsafe { zeroed() };
            dev_data.cbSize = size_of::<SP_DEVINFO_DATA>() as u32;
            if unsafe { SetupDiEnumDeviceInfo(dev_info, idx, &mut dev_data) } == 0 {
                break;
            }
            if device_has_mttvdd_hwid(dev_info, &mut dev_data) {
                let mut status = 0u32;
                let mut problem = 0u32;
                let cr = unsafe { CM_Get_DevNode_Status(&mut status, &mut problem, dev_data.DevInst, 0) };
                if cr == CR_SUCCESS {
                    found = Some((status, problem, dev_data.DevInst));
                } else {
                    found = Some((0, u32::MAX, dev_data.DevInst));
                }
                break;
            }
            idx += 1;
        }
        unsafe { SetupDiDestroyDeviceInfoList(dev_info) };
        found
    }

    pub fn install(inf_path: &Path) -> Result<(), String> {
        let canonical = validate_vdd_inf_path(inf_path)?;
        let inf_clean = strip_win32_verbatim_prefix(&canonical);

        if find_present_mttvdd_node().is_none() {
            // Limpia nodos fantasma/desconectados antes de registrar un nodo raíz nuevo.
            let _ = uninstall();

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
                return Err(format!(
                    "SetupDiCallClassInstaller(DIF_REGISTERDEVICE) falló: código {reg_err}"
                ));
            }
            println!("Nodo raíz {MTTVDD_HWID} creado.");
        } else {
            println!("Nodo raíz {MTTVDD_HWID} ya presente; actualizando driver.");
        }

        let hwid_z = to_wide_z(MTTVDD_HWID);
        let inf_z = to_wide_z(&inf_clean);
        let mut reboot: BOOL = FALSE;
        let upd_ok = unsafe {
            UpdateDriverForPlugAndPlayDevicesW(
                null_mut(),
                hwid_z.as_ptr(),
                inf_z.as_ptr(),
                INSTALLFLAG_FORCE | INSTALLFLAG_NONINTERACTIVE,
                &mut reboot,
            )
        };
        if upd_ok == 0 {
            return Err(format!(
                "UpdateDriverForPlugAndPlayDevicesW falló para {inf_clean}: código 0x{:08X}",
                unsafe { GetLastError() }
            ));
        }

        if let Some((status, problem, devinst)) = find_present_mttvdd_node() {
            if problem == CM_PROB_DISABLED {
                let _ = unsafe { CM_Enable_DevNode(devinst, 0) };
            }
            let started = (status & DN_STARTED) != 0;
            println!(
                "MttVDD instalado desde {inf_clean} (started={started}, problem={problem}, status=0x{status:08X}, reboot={reboot})."
            );
            if !started && problem != 0 && problem != CM_PROB_DISABLED {
                return Err(format!(
                    "MttVDD se instaló pero no inició (problem={problem}, status=0x{status:08X})"
                ));
            }
        } else {
            return Err("MttVDD no aparece como dispositivo presente tras la instalación".to_string());
        }
        Ok(())
    }

    pub fn uninstall() -> Result<(), String> {
        let dev_info = unsafe { SetupDiGetClassDevsW(&GUID_DEVCLASS_DISPLAY, null(), null_mut(), 0) };
        if dev_info == INVALID_HANDLE_VALUE as isize {
            return Err(format!(
                "SetupDiGetClassDevsW falló: código {}",
                unsafe { GetLastError() }
            ));
        }

        let mut idx = 0u32;
        let mut removed = 0u32;
        let mut last_err: Option<u32> = None;
        loop {
            let mut dev_data: SP_DEVINFO_DATA = unsafe { zeroed() };
            dev_data.cbSize = size_of::<SP_DEVINFO_DATA>() as u32;
            if unsafe { SetupDiEnumDeviceInfo(dev_info, idx, &mut dev_data) } == 0 {
                break;
            }
            if device_has_mttvdd_hwid(dev_info, &mut dev_data) {
                if unsafe { SetupDiCallClassInstaller(DIF_REMOVE, dev_info, &dev_data) } == 0 {
                    last_err = Some(unsafe { GetLastError() });
                } else {
                    removed += 1;
                }
            }
            idx += 1;
        }
        unsafe { SetupDiDestroyDeviceInfoList(dev_info) };
        if let Some(err) = last_err {
            return Err(format!("SetupDiCallClassInstaller(DIF_REMOVE) falló: código {err}"));
        }
        println!("Nodos {MTTVDD_HWID} eliminados: {removed}.");
        Ok(())
    }

    pub fn status() -> Result<(), String> {
        match find_present_mttvdd_node() {
            Some((st, prob, _)) => {
                println!("present started={} problem={prob} status=0x{st:08X}", (st & DN_STARTED) != 0);
                Ok(())
            }
            None => {
                println!("missing");
                Err("Root\\MttVDD no está presente".to_string())
            }
        }
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let Some(cmd) = args.next() else {
        eprintln!("Uso: jmultidisplay-vdd <install <ruta_MttVDD.inf> | uninstall | status>");
        std::process::exit(2);
    };

    #[cfg(target_os = "windows")]
    let res = match cmd.as_str() {
        "install" => match args.next() {
            Some(inf) => win::install(Path::new(&inf)),
            None => Err("falta la ruta a MttVDD.inf".to_string()),
        },
        "uninstall" => win::uninstall(),
        "status" => win::status(),
        other => Err(format!("comando desconocido: {other}")),
    };

    #[cfg(not(target_os = "windows"))]
    let res: Result<(), String> = {
        let _ = (cmd, args, validate_vdd_inf_path);
        Err("jmultidisplay-vdd solo aplica en Windows".to_string())
    };

    if let Err(e) = res {
        eprintln!("Error: {e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_pe(machine: u16) -> Vec<u8> {
        let mut buf = vec![0u8; 0x80];
        buf[0..2].copy_from_slice(b"MZ");
        buf[0x3c..0x40].copy_from_slice(&0x40u32.to_le_bytes());
        buf[0x40..0x44].copy_from_slice(b"PE\0\0");
        buf[0x44..0x46].copy_from_slice(&machine.to_le_bytes());
        buf
    }

    #[test]
    fn pe_arch_check_accepts_only_amd64() {
        assert!(is_amd64_pe_bytes(&fake_pe(0x8664)));
        assert!(!is_amd64_pe_bytes(&fake_pe(0xaa64))); // ARM64
        assert!(!is_amd64_pe_bytes(&fake_pe(0x014c))); // x86 32-bit
        assert!(!is_amd64_pe_bytes(b"not a PE"));
    }

    #[test]
    fn validate_inf_rejects_arm64_and_accepts_amd64() {
        let dir = std::env::temp_dir().join("jmd_vdd_setup_test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let inf = dir.join("MttVDD.inf");
        let dll = dir.join("MttVDD.dll");

        // Rechaza INF ARM64 aunque el archivo se llame MttVDD.inf
        fs::write(&inf, "[Standard.NTARM64]\n").unwrap();
        fs::write(&dll, fake_pe(0xaa64)).unwrap();
        assert!(validate_vdd_inf_path(&inf).is_err());

        // Rechaza INF NTamd64 si la DLL es ARM64
        fs::write(&inf, "[Standard.NTamd64]\n").unwrap();
        assert!(validate_vdd_inf_path(&inf).is_err());

        // Acepta INF NTamd64 en UTF-8 y en UTF-16 LE con BOM (formato real de MttVDD.inf) + DLL AMD64
        fs::write(&dll, fake_pe(0x8664)).unwrap();
        assert!(validate_vdd_inf_path(&inf).is_ok());

        let mut utf16_le = vec![0xFFu8, 0xFEu8];
        for cu in "[Standard.NTamd64]\r\n".encode_utf16() {
            utf16_le.extend_from_slice(&cu.to_le_bytes());
        }
        fs::write(&inf, &utf16_le).unwrap();
        assert!(validate_vdd_inf_path(&inf).is_ok());

        // Rechaza otro nombre de INF
        let other = dir.join("evil.inf");
        fs::write(&other, "[Standard.NTamd64]\n").unwrap();
        assert!(validate_vdd_inf_path(&other).is_err());

        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn multi_sz_hwid_matching_is_case_insensitive() {
        let buf: Vec<u16> = "ROOT\\MTTVDD\0MttVDD\0\0".encode_utf16().collect();
        assert!(win::multi_sz_contains_hwid(&buf, r"Root\MttVDD"));
        let other: Vec<u16> = "PCI\\VEN_10DE\0\0".encode_utf16().collect();
        assert!(!win::multi_sz_contains_hwid(&other, r"Root\MttVDD"));
    }
}
