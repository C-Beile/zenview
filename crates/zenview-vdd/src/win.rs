//! Windows-Teil: Treiber ansprechen, installieren, entfernen, virtuelle Monitore erkennen.

use crate::xml::{self, Mode};
use crate::{Status, CONF_DIR, CONF_FILE, DEVICE_NAME, HWID, PIPE};
use anyhow::{anyhow, bail, Context, Result};
use std::io::Write;
use std::path::{Path, PathBuf};
use windows::core::PCWSTR;
use windows::Win32::Devices::DeviceAndDriverInstallation::*;
use windows::Win32::Graphics::Gdi::*;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn conf_path() -> PathBuf {
    Path::new(CONF_DIR).join(CONF_FILE)
}

/// Ordner mit dem mitgelieferten Treiberpaket (`vdd` neben der Zenview.exe); per `ZENVIEW_VDD_DIR` überschreibbar.
pub fn bundle_dir() -> Option<PathBuf> {
    let dir = std::env::var_os("ZENVIEW_VDD_DIR").map(PathBuf::from).or_else(|| std::env::current_exe().ok().and_then(|e| e.parent().map(|p| p.join("vdd"))))?;
    dir.join("MttVDD.inf").is_file().then_some(dir)
}

// ---------------------------------------------------------------------------
// Befehle an den Treiber

/// Schickt einen Befehl an die Pipe des Treibers (UTF-16, ohne Abschluss – so erwartet er es).
pub fn send(cmd: &str) -> Result<()> {
    let mut f = std::fs::OpenOptions::new().read(true).write(true).open(PIPE).map_err(|e| anyhow!("Treiber-Pipe nicht erreichbar: {e}"))?;
    let bytes: Vec<u8> = cmd.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
    f.write_all(&bytes)?;
    Ok(())
}

pub fn pipe_alive() -> bool {
    std::fs::OpenOptions::new().read(true).write(true).open(PIPE).is_ok()
}

/// Ist das Treibergerät (Hardware-ID `Root\MttVDD`) eingerichtet?
pub fn installed() -> bool {
    find_device(false).is_some()
}

pub fn status() -> Status {
    if pipe_alive() {
        Status::Ready
    } else if installed() {
        Status::NotResponding
    } else {
        Status::NotInstalled { bundled: bundle_dir().is_some() }
    }
}

/// Setzt Anzahl und Modi: schreibt die Einstellungsdatei und lässt den Treiber neu laden.
pub fn apply(count: u8, modes: &[Mode]) -> Result<()> {
    if count > crate::MAX_VIRTUAL {
        bail!("höchstens {} virtuelle Monitore", crate::MAX_VIRTUAL);
    }
    let modes: Vec<Mode> = modes.iter().map(|m| crate::validate_mode(*m)).collect::<std::result::Result<_, _>>().map_err(|e| anyhow!(e))?;
    let path = conf_path();
    let existing = std::fs::read_to_string(&path).unwrap_or_default();
    let patched = xml::patch_settings(&existing, count, &modes);
    if patched != existing {
        std::fs::create_dir_all(CONF_DIR).ok();
        std::fs::write(&path, patched).with_context(|| format!("Einstellungen konnten nicht nach {} geschrieben werden (Einrichtung erneut ausführen?)", path.display()))?;
    }
    // Der Treiber schreibt die Anzahl selbst und lädt danach neu (liest dabei auch die geänderten Modi).
    send(&format!("SETDISPLAYCOUNT {count}"))
}

/// Aktuell eingetragene Anzahl und Modi.
pub fn current() -> (u8, Vec<Mode>) {
    let x = std::fs::read_to_string(conf_path()).unwrap_or_default();
    (xml::read_count(&x).unwrap_or(0), xml::read_modes(&x))
}

// ---------------------------------------------------------------------------
// Erkennen und Moduswahl

/// Gehört der Windows-Anzeigename (z. B. `\\.\DISPLAY7`) zu einem virtuellen Monitor des Treibers?
pub fn is_virtual_display(device_name: &str) -> bool {
    virtual_displays().iter().any(|n| n.eq_ignore_ascii_case(device_name))
}

/// Alle Anzeigenamen, die zum Treiber gehören.
pub fn virtual_displays() -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0;
    loop {
        let mut dd = DISPLAY_DEVICEW { cb: std::mem::size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
        if !unsafe { EnumDisplayDevicesW(PCWSTR::null(), i, &mut dd, 0) }.as_bool() {
            break;
        }
        i += 1;
        let s = |a: &[u16]| {
            let e = a.iter().position(|&c| c == 0).unwrap_or(a.len());
            String::from_utf16_lossy(&a[..e])
        };
        let (name, desc, id) = (s(&dd.DeviceName), s(&dd.DeviceString), s(&dd.DeviceID));
        if desc.contains(DEVICE_NAME) || id.to_lowercase().contains("mttvdd") {
            out.push(name);
        }
    }
    out
}

/// Stellt einen Monitor (Windows-Anzeigename) auf Auflösung und Bildrate.
pub fn set_mode(device_name: &str, m: Mode) -> Result<()> {
    let name = wide(device_name);
    let mut dm = DEVMODEW { dmSize: std::mem::size_of::<DEVMODEW>() as u16, ..Default::default() };
    dm.dmPelsWidth = m.width;
    dm.dmPelsHeight = m.height;
    dm.dmDisplayFrequency = m.hz;
    dm.dmFields = DM_PELSWIDTH | DM_PELSHEIGHT | DM_DISPLAYFREQUENCY;
    let r = unsafe { ChangeDisplaySettingsExW(PCWSTR(name.as_ptr()), Some(&dm), None, CDS_UPDATEREGISTRY, None) };
    if r != DISP_CHANGE_SUCCESSFUL {
        bail!("Windows hat {m} für {device_name} abgelehnt (Code {})", r.0);
    }
    Ok(())
}

/// Aktuelle Auflösung/Bildrate eines Monitors (Windows-Anzeigename), falls lesbar.
pub fn current_mode(device_name: &str) -> Option<Mode> {
    let name = wide(device_name);
    let mut dm = DEVMODEW { dmSize: std::mem::size_of::<DEVMODEW>() as u16, ..Default::default() };
    if unsafe { EnumDisplaySettingsW(PCWSTR(name.as_ptr()), ENUM_CURRENT_SETTINGS, &mut dm) }.as_bool() && dm.dmPelsWidth > 0 {
        Some(Mode { width: dm.dmPelsWidth, height: dm.dmPelsHeight, hz: dm.dmDisplayFrequency.max(1) })
    } else {
        None
    }
}

/// Alle virtuellen Monitore mit ihrem Anzeigenamen und der aktuellen Auflösung, in Treiber-Reihenfolge.
pub fn virtual_display_modes() -> Vec<(String, Option<Mode>)> {
    virtual_displays().into_iter().map(|n| { let m = current_mode(&n); (n, m) }).collect()
}

/// Wartet, bis genau `n` virtuelle Monitore sichtbar sind (nach `apply`).
pub fn wait_for_count(n: usize, timeout: std::time::Duration) -> bool {
    let start = std::time::Instant::now();
    while start.elapsed() < timeout {
        if virtual_displays().len() == n {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    virtual_displays().len() == n
}

// ---------------------------------------------------------------------------
// Einrichtung (Administrator)

struct DevSet(HDEVINFO);
impl Drop for DevSet {
    fn drop(&mut self) {
        unsafe {
            let _ = SetupDiDestroyDeviceInfoList(self.0);
        }
    }
}

const GUID_DISPLAY: windows::core::GUID = windows::core::GUID::from_u128(0x4D36E968_E325_11CE_BFC1_08002BE10318);

/// Sucht das Treibergerät; `Some((Menge, Daten))`.
fn find_device(present_only: bool) -> Option<(DevSet, SP_DEVINFO_DATA)> {
    unsafe {
        let flags = if present_only { DIGCF_PRESENT } else { SETUP_DI_GET_CLASS_DEVS_FLAGS(0) };
        let set = SetupDiGetClassDevsW(Some(&GUID_DISPLAY), PCWSTR::null(), None, flags).ok()?;
        let set = DevSet(set);
        let want = HWID.to_lowercase();
        let mut i = 0;
        loop {
            let mut data = SP_DEVINFO_DATA { cbSize: std::mem::size_of::<SP_DEVINFO_DATA>() as u32, ..Default::default() };
            if SetupDiEnumDeviceInfo(set.0, i, &mut data).is_err() {
                return None;
            }
            i += 1;
            let mut buf = vec![0u8; 1024];
            if SetupDiGetDeviceRegistryPropertyW(set.0, &data, SPDRP_HARDWAREID, None, Some(&mut buf), None).is_ok() {
                let u16s: Vec<u16> = buf.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
                let text = String::from_utf16_lossy(&u16s);
                if text.split('\0').any(|h| h.to_lowercase() == want) {
                    return Some((set, data));
                }
            }
        }
    }
}

fn run(cmd: &str, args: &[&str]) -> Result<String> {
    let out = std::process::Command::new(cmd).args(args).env_remove("PSModulePath").output().with_context(|| format!("{cmd} konnte nicht gestartet werden"))?;
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    if !out.status.success() {
        bail!("{cmd} {}: {}", args.join(" "), text.trim());
    }
    Ok(text)
}

/// Einmalige Einrichtung (Administrator): Einstellungsordner, Zertifikat des Herausgebers, Treibergerät + Treiber.
pub fn install_work() -> Result<()> {
    let dir = bundle_dir().ok_or_else(|| anyhow!("Das Treiberpaket (Ordner 'vdd' neben der Zenview.exe) fehlt"))?;
    let inf = dir.join("MttVDD.inf");

    // 1) Einstellungsordner: der Treiber liest hier; Benutzer dürfen ihn ändern, damit Zenview ohne Admin Monitore anlegen kann.
    std::fs::create_dir_all(CONF_DIR)?;
    let conf = conf_path();
    if !conf.exists() {
        let seed = std::fs::read_to_string(dir.join(CONF_FILE)).unwrap_or_default();
        // Anfangs keine virtuellen Monitore: erst anlegen, wenn jemand sie wirklich möchte.
        std::fs::write(&conf, xml::patch_settings(&seed, 0, &xml::read_modes(&seed)))?;
    }
    let _ = run("icacls", &[CONF_DIR, "/grant", "*S-1-5-32-545:(OI)(CI)M", "/T", "/C"]);

    // 2) Herausgeber-Zertifikat (aus der Signatur des Treiberkatalogs) als vertrauenswürdig eintragen,
    //    damit Windows nicht mit einer Rückfrage-Box mitten in der Einrichtung hängt.
    let cat = dir.join("MttVDD.cat");
    let ps = format!(
        "$s = Get-AuthenticodeSignature -LiteralPath '{}'; if ($s.Status -ne 'Valid') {{ throw ('Signatur ungültig: ' + $s.Status) }}; \
         if ($s.SignerCertificate.Subject -notmatch 'SignPath Foundation') {{ throw ('unerwarteter Herausgeber: ' + $s.SignerCertificate.Subject) }}; \
         $t = Join-Path $env:TEMP 'zenview-vdd-signer.cer'; Export-Certificate -Cert $s.SignerCertificate -FilePath $t | Out-Null; \
         Import-Certificate -FilePath $t -CertStoreLocation Cert:\\LocalMachine\\TrustedPublisher | Out-Null; Remove-Item $t",
        cat.display()
    );
    run("powershell", &["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", &ps])?;

    // 3) Treiberpaket in den Treiberspeicher …
    run("pnputil", &["/add-driver", &inf.to_string_lossy(), "/install"]).context("Treiberpaket konnte nicht hinzugefügt werden")?;

    // 4) … und das (Root-)Gerät dafür anlegen, falls es noch fehlt.
    if find_device(false).is_none() {
        create_device(&inf)?;
    }
    log::info!("virtuelle Monitore: Treiber eingerichtet");
    Ok(())
}

fn create_device(inf: &Path) -> Result<()> {
    unsafe {
        let set = SetupDiCreateDeviceInfoList(Some(&GUID_DISPLAY), None).context("SetupDiCreateDeviceInfoList")?;
        let set = DevSet(set);
        let mut data = SP_DEVINFO_DATA { cbSize: std::mem::size_of::<SP_DEVINFO_DATA>() as u32, ..Default::default() };
        let class = wide("Display");
        SetupDiCreateDeviceInfoW(set.0, PCWSTR(class.as_ptr()), &GUID_DISPLAY, PCWSTR::null(), None, DICD_GENERATE_ID, Some(&mut data)).context("SetupDiCreateDeviceInfoW")?;
        // Hardware-ID als REG_MULTI_SZ (doppelt abgeschlossen)
        let mut hw: Vec<u8> = Vec::new();
        for u in HWID.encode_utf16().chain([0, 0]) {
            hw.extend_from_slice(&u.to_le_bytes());
        }
        SetupDiSetDeviceRegistryPropertyW(set.0, &mut data, SPDRP_HARDWAREID, Some(&hw)).context("Hardware-ID setzen")?;
        SetupDiCallClassInstaller(DIF_REGISTERDEVICE, set.0, Some(&data)).context("Gerät registrieren")?;
        let inf_w = wide(&inf.to_string_lossy());
        let hw_w = wide(HWID);
        let mut reboot = windows::core::BOOL(0);
        UpdateDriverForPlugAndPlayDevicesW(None, PCWSTR(hw_w.as_ptr()), PCWSTR(inf_w.as_ptr()), INSTALLFLAG_FORCE, Some(&mut reboot as *mut _)).context("Treiber dem Gerät zuordnen")?;
    }
    Ok(())
}

/// Entfernt das Treibergerät (Administrator). Das Paket im Treiberspeicher bleibt, schadet aber nicht.
pub fn uninstall_work() -> Result<()> {
    // erst alle virtuellen Monitore abschalten, falls der Treiber noch läuft
    if pipe_alive() {
        let _ = send("SETDISPLAYCOUNT 0");
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
    while let Some((set, data)) = find_device(false) {
        unsafe {
            SetupDiCallClassInstaller(DIF_REMOVE, set.0, Some(&data)).context("Gerät entfernen")?;
        }
        drop(set);
    }
    log::info!("virtuelle Monitore: Treiber entfernt");
    Ok(())
}
