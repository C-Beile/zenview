//! Host-Seite der virtuellen Kamera „Zenview Kamera“.
//!
//! * Die eigentliche Kamera ist die kleine DLL `zenview-vcam.dll` (Media-Foundation-Quelle), die Windows' „Frame Server“
//!   lädt. Sie liest Bilder aus `%ProgramData%\Zenview\vcam.frame`.
//! * `VirtualCamera::start` legt die Kamera mit `MFCreateVirtualCamera` an (nur Windows 11, dynamisch geladen, damit das
//!   Programm auch unter Windows 10 startet) und beschreibt die Austauschdatei.
//! * Die DLL muss **einmalig** mit Administratorrechten registriert werden (`zenview.exe vcam-install`, optional).

use crate::mapfile::Mapped;
use anyhow::{anyhow, bail, Context, Result};
use std::ffi::c_void;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};
use windows::core::{GUID, HRESULT, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
use windows::Win32::System::Registry::*;
use zenview_proto::camera::{self, FrameWriter};

/// `{E5323777-F976-4f5b-9B55-B94699C46E44}` = KSCATEGORY_VIDEO_CAMERA
const KSCATEGORY_VIDEO_CAMERA: GUID = GUID::from_u128(0xE5323777_F976_4f5b_9B55_B94699C46E44);

fn env_dir(var: &str, fallback: &str) -> PathBuf {
    PathBuf::from(std::env::var_os(var).unwrap_or_else(|| fallback.into())).join("Zenview")
}
/// `%ProgramData%\Zenview` – Austauschdatei (für alle Benutzer beschreibbar eingerichtet)
pub fn data_dir() -> PathBuf {
    env_dir("ProgramData", "C:\\ProgramData")
}
/// `%ProgramFiles%\Zenview` – DLL (nur Administratoren dürfen schreiben)
pub fn install_dir() -> PathBuf {
    env_dir("ProgramFiles", "C:\\Program Files")
}
pub fn installed_dll() -> PathBuf {
    install_dir().join(crate::DLL_NAME)
}
pub fn frame_path() -> PathBuf {
    data_dir().join(camera::FILE_NAME)
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

type CreateFn = unsafe extern "system" fn(
    MFVirtualCameraType,
    MFVirtualCameraLifetime,
    MFVirtualCameraAccess,
    PCWSTR,
    PCWSTR,
    *const GUID,
    u32,
    *mut *mut c_void,
) -> HRESULT;

/// Kann dieses Windows virtuelle Kameras (Windows 11, Build 22000+)?
pub fn os_supported() -> bool {
    unsafe {
        match libloading::Library::new("mfsensorgroup.dll") {
            Ok(lib) => lib.get::<CreateFn>(b"MFCreateVirtualCamera\0").is_ok(),
            Err(_) => false,
        }
    }
}

fn key_path() -> String {
    format!("Software\\Classes\\CLSID\\{}\\InprocServer32", crate::SOURCE_CLSID)
}

/// Pfad der registrierten DLL (HKLM), falls vorhanden.
pub fn registered_dll() -> Option<PathBuf> {
    unsafe {
        let mut key = HKEY::default();
        let p = wide(&key_path());
        if RegOpenKeyExW(HKEY_LOCAL_MACHINE, PCWSTR(p.as_ptr()), None, KEY_READ, &mut key).is_err() {
            return None;
        }
        let mut buf = vec![0u16; 520];
        let mut len = (buf.len() * 2) as u32;
        let r = RegQueryValueExW(key, PCWSTR::null(), None, None, Some(buf.as_mut_ptr() as *mut u8), Some(&mut len));
        let _ = RegCloseKey(key);
        if r.is_err() {
            return None;
        }
        let n = (len as usize / 2).min(buf.len());
        let s = String::from_utf16_lossy(&buf[..n]);
        let s = s.trim_end_matches('\0').trim();
        (!s.is_empty()).then(|| PathBuf::from(s))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// Windows 10 o. Ä.
    Unsupported,
    /// Einmalige Einrichtung (Administrator) fehlt.
    NotInstalled,
    Ready,
}

pub fn status() -> Status {
    if !os_supported() {
        Status::Unsupported
    } else if registered_dll().map(|p| p.exists()).unwrap_or(false) {
        Status::Ready
    } else {
        Status::NotInstalled
    }
}

pub fn status_text(s: Status) -> &'static str {
    match s {
        Status::Unsupported => "Virtuelle Kameras brauchen Windows 11.",
        Status::NotInstalled => "Einmalige Einrichtung nötig (Administrator-Abfrage, danach nie wieder).",
        Status::Ready => "Bereit – die Kamera erscheint als „Zenview Kamera“, solange eine Verbindung besteht.",
    }
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// Die virtuelle Kamera, solange eine Verbindung mit Kamera besteht. Muss auf dem Thread bleiben, der sie erzeugt hat.
pub struct VirtualCamera {
    cam: IMFVirtualCamera,
    writer: FrameWriter,
    _map: Mapped,
    nv12: Vec<u8>,
    started_mf: bool,
}

/// Wie die Kamera im System angemeldet wird (für Diagnose/Tests; Standard: nur dieser Benutzer, nur diese Sitzung).
#[derive(Clone, Copy, Debug)]
pub struct StartOptions {
    pub all_users: bool,
    pub system_lifetime: bool,
    /// Nur Diagnose: eine nicht registrierte Klassen-ID angeben (zeigt, ob der Fehler vor dem Laden unserer DLL entsteht)
    pub bogus_source: bool,
}

impl Default for StartOptions {
    fn default() -> Self {
        StartOptions { all_users: false, system_lifetime: false, bogus_source: false }
    }
}

impl VirtualCamera {
    pub fn start() -> Result<VirtualCamera> {
        Self::start_with(StartOptions::default())
    }

    pub fn start_with(opts: StartOptions) -> Result<VirtualCamera> {
        match status() {
            Status::Unsupported => bail!("{}", status_text(Status::Unsupported)),
            Status::NotInstalled => bail!("{}", status_text(Status::NotInstalled)),
            Status::Ready => {}
        }
        std::fs::create_dir_all(data_dir()).ok();
        let map = Mapped::open(&frame_path(), true, camera::FILE_BYTES)
            .map_err(|e| anyhow!("Austauschdatei {}: {e}", frame_path().display()))?;
        // SAFETY: Abbild ist FILE_BYTES groß, seitenausgerichtet und lebt so lange wie `writer` (gleiche Struktur).
        let mut writer = unsafe { FrameWriter::new(map.ptr()) };
        let mut nv12 = vec![0u8; camera::NV12_BYTES];
        camera::fill_idle(&mut nv12);
        writer.publish(&nv12, now_ms());

        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            MFStartup(MF_VERSION, MFSTARTUP_LITE).context("Media Foundation startet nicht")?;
            let lib = libloading::Library::new("mfsensorgroup.dll").context("mfsensorgroup.dll fehlt")?;
            let create: libloading::Symbol<CreateFn> =
                lib.get(b"MFCreateVirtualCamera\0").context("MFCreateVirtualCamera nicht vorhanden (Windows 11 nötig)")?;
            let name = wide(crate::CAMERA_NAME);
            let src = wide(if opts.bogus_source { "{11111111-2222-3333-4444-555555555555}" } else { crate::SOURCE_CLSID });
            let mut raw: *mut c_void = std::ptr::null_mut();
            let hr = create(
                MFVirtualCameraType_SoftwareCameraSource,
                if opts.system_lifetime { MFVirtualCameraLifetime_System } else { MFVirtualCameraLifetime_Session },
                if opts.all_users { MFVirtualCameraAccess_AllUsers } else { MFVirtualCameraAccess_CurrentUser },
                PCWSTR(name.as_ptr()),
                PCWSTR(src.as_ptr()),
                &KSCATEGORY_VIDEO_CAMERA,
                1,
                &mut raw,
            );
            hr.ok().context("virtuelle Kamera lässt sich nicht anlegen")?;
            if raw.is_null() {
                bail!("virtuelle Kamera: leere Antwort");
            }
            // Die Bibliothek bleibt geladen (Funktionszeiger der Kamera-Objekte liegen darin).
            std::mem::forget(lib);
            use windows::core::Interface;
            let cam = IMFVirtualCamera::from_raw(raw);
            if let Err(e) = cam.Start(None) {
                let _ = cam.Remove();
                let _ = cam.Shutdown();
                return Err(anyhow!(e)).context("virtuelle Kamera startet nicht (ist die Einrichtung vollständig?)");
            }
            log::info!("virtuelle Kamera „{}“ ist aktiv", crate::CAMERA_NAME);
            Ok(VirtualCamera { cam, writer, _map: map, nv12, started_mf: true })
        }
    }

    /// Neues Bild (BGRA, oben→unten) anzeigen.
    pub fn publish_bgra(&mut self, bgra: &[u8], w: u32, h: u32, stride: usize) {
        camera::bgra_to_nv12_fit(bgra, w, h, stride, &mut self.nv12);
        self.writer.publish(&self.nv12, now_ms());
    }

    /// JPEG vom Client dekodieren und anzeigen.
    pub fn publish_jpeg(&mut self, jpeg: &[u8]) -> Result<()> {
        let (bgra, w, h) = crate::jpeg::decode_to_bgra(jpeg)?;
        self.publish_bgra(&bgra, w, h, (w * 4) as usize);
        Ok(())
    }
}

impl Drop for VirtualCamera {
    fn drop(&mut self) {
        self.writer.deactivate();
        unsafe {
            let _ = self.cam.Stop();
            let _ = self.cam.Remove();
            let _ = self.cam.Shutdown();
            if self.started_mf {
                let _ = MFShutdown();
            }
        }
        log::info!("virtuelle Kamera entfernt");
    }
}

// ───────────────────────── Einrichtung (Administrator, einmalig, optional) ─────────────────────────

fn set_str(key: HKEY, name: Option<&str>, val: &str) -> Result<()> {
    let n = name.map(wide);
    let v = wide(val);
    let bytes: &[u8] = unsafe { std::slice::from_raw_parts(v.as_ptr() as *const u8, v.len() * 2) };
    unsafe {
        RegSetValueExW(key, n.as_ref().map(|n| PCWSTR(n.as_ptr())).unwrap_or(PCWSTR::null()), None, REG_SZ, Some(bytes))
            .ok()
            .map_err(|e| anyhow!("Registry schreiben: {e}"))
    }
}

fn icacls(dir: &std::path::Path, grant: &str) {
    use std::os::windows::process::CommandExt;
    let _ = std::process::Command::new("icacls")
        .arg(dir)
        .args(["/grant", grant, "/T", "/C", "/Q"])
        .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
        .status();
}

/// Läuft **mit Administratorrechten**: DLL nach `%ProgramFiles%\Zenview` kopieren, Ordner-Rechte setzen, COM-Klasse eintragen.
pub fn install_work() -> Result<()> {
    let exe = std::env::current_exe()?;
    let dir = exe.parent().ok_or_else(|| anyhow!("kein Programmordner"))?.to_path_buf();
    // Release-Paket: zenview-vcam.dll; direkter Cargo-Build: zenview_vcam.dll
    // `ZENVIEW_VCAM_DLL`: Pfad der Quell-DLL (für Entwickler-Tests); sonst neben zenview.exe
    let over = std::env::var_os("ZENVIEW_VCAM_DLL").map(PathBuf::from).filter(|p| p.exists());
    let src = over.or_else(|| [crate::DLL_NAME, "zenview_vcam.dll"].iter().map(|n| dir.join(n)).find(|p| p.exists())).ok_or_else(|| anyhow!("{} liegt nicht neben zenview.exe", crate::DLL_NAME))?;
    std::fs::create_dir_all(install_dir())?;
    std::fs::create_dir_all(data_dir())?;
    let dst = installed_dll();
    std::fs::copy(&src, &dst).with_context(|| format!("Kopieren nach {}", dst.display()))?;
    icacls(&install_dir(), "*S-1-5-19:(OI)(CI)RX"); // LocalService (Frame Server) darf die DLL lesen/laden
    icacls(&data_dir(), "*S-1-5-32-545:(OI)(CI)M"); // Benutzer dürfen die Bild-Datei schreiben
    icacls(&data_dir(), "*S-1-5-19:(OI)(CI)RX");

    unsafe {
        let mut key = HKEY::default();
        let p = wide(&key_path());
        RegCreateKeyExW(HKEY_LOCAL_MACHINE, PCWSTR(p.as_ptr()), None, PCWSTR::null(), REG_OPTION_NON_VOLATILE, KEY_WRITE, None, &mut key, None)
            .ok()
            .map_err(|e| anyhow!("Registry-Schlüssel anlegen (Administrator?): {e}"))?;
        let r = set_str(key, None, &dst.to_string_lossy()).and_then(|_| set_str(key, Some("ThreadingModel"), "Both"));
        let _ = RegCloseKey(key);
        r?;
        // Anzeigename der Klasse
        let mut k2 = HKEY::default();
        let p2 = wide(&format!("Software\\Classes\\CLSID\\{}", crate::SOURCE_CLSID));
        if RegOpenKeyExW(HKEY_LOCAL_MACHINE, PCWSTR(p2.as_ptr()), None, KEY_WRITE, &mut k2).is_ok() {
            let _ = set_str(k2, None, crate::CAMERA_NAME);
            let _ = RegCloseKey(k2);
        }
    }
    Ok(())
}

/// Läuft **mit Administratorrechten**: COM-Klasse entfernen, DLL löschen (falls nicht gerade geladen).
pub fn uninstall_work() -> Result<()> {
    unsafe {
        let p = wide(&format!("Software\\Classes\\CLSID\\{}", crate::SOURCE_CLSID));
        let r = RegDeleteTreeW(HKEY_LOCAL_MACHINE, PCWSTR(p.as_ptr()));
        if r.is_err() && r != ERROR_FILE_NOT_FOUND {
            bail!("Registry-Eintrag entfernen (Administrator?): {r:?}");
        }
    }
    let _ = std::fs::remove_file(installed_dll());
    let _ = std::fs::remove_dir(install_dir());
    Ok(())
}

/// Startet `zenview.exe <arg>` mit Administratorrechten (UAC-Abfrage) und wartet. `Ok(true)` = erfolgreich.
pub fn run_elevated(arg: &str) -> Result<bool> {
    use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject, INFINITE};
    use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
    let exe = std::env::current_exe()?;
    let file = wide(&exe.to_string_lossy());
    let params = wide(arg);
    let verb = wide("runas");
    unsafe {
        let mut info = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS,
            lpVerb: PCWSTR(verb.as_ptr()),
            lpFile: PCWSTR(file.as_ptr()),
            lpParameters: PCWSTR(params.as_ptr()),
            nShow: 0, // SW_HIDE
            ..Default::default()
        };
        ShellExecuteExW(&mut info).map_err(|e| anyhow!("Administrator-Abfrage abgebrochen oder verweigert: {e}"))?;
        let h = info.hProcess;
        if h.is_invalid() {
            return Ok(false);
        }
        WaitForSingleObject(h, INFINITE);
        let mut code = 1u32;
        let _ = GetExitCodeProcess(h, &mut code);
        let _ = CloseHandle(h);
        Ok(code == 0)
    }
}
