//! Autostart beim Anmelden. Windows: Wert `Zenview` unter `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.
//! Gilt nur für den aktuellen Benutzer, braucht keine Administratorrechte.

#[cfg(windows)]
mod imp {
    use windows::core::{w, PCWSTR};
    use windows::Win32::System::Registry::*;

    const KEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");

    fn wname(name: &str) -> Vec<u16> {
        name.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// Aktuell eingetragene Kommandozeile (falls vorhanden).
    pub fn current(name: &str) -> Option<String> {
        let n = wname(name);
        let name_w = PCWSTR(n.as_ptr());
        unsafe {
            let mut len = 0u32;
            if RegGetValueW(HKEY_CURRENT_USER, KEY, name_w, RRF_RT_REG_SZ, None, None, Some(&mut len)).0 != 0 || len < 2 {
                return None;
            }
            let mut buf = vec![0u16; (len as usize).div_ceil(2)];
            if RegGetValueW(HKEY_CURRENT_USER, KEY, name_w, RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr().cast()), Some(&mut len)).0 != 0 {
                return None;
            }
            let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            Some(String::from_utf16_lossy(&buf[..end]))
        }
    }

    pub fn set(name: &str, value: &str) -> Result<(), String> {
        let n = wname(name);
        let name_w = PCWSTR(n.as_ptr());
        let wide: Vec<u16> = value.encode_utf16().chain(std::iter::once(0)).collect();
        let r = unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, KEY, name_w, REG_SZ.0, Some(wide.as_ptr().cast()), (wide.len() * 2) as u32) };
        if r.0 == 0 { Ok(()) } else { Err(format!("Registry-Fehler {}", r.0)) }
    }

    pub fn remove(name: &str) -> Result<(), String> {
        let n = wname(name);
        let name_w = PCWSTR(n.as_ptr());
        let r = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, KEY, name_w) };
        // 2 = ERROR_FILE_NOT_FOUND: war schon aus
        if r.0 == 0 || r.0 == 2 { Ok(()) } else { Err(format!("Registry-Fehler {}", r.0)) }
    }
}

/// macOS: ein LaunchAgent im eigenen Benutzerordner (`~/Library/LaunchAgents`).
#[cfg(target_os = "macos")]
mod imp {
    fn path(name: &str) -> Option<std::path::PathBuf> {
        Some(std::path::PathBuf::from(std::env::var_os("HOME")?).join(format!("Library/LaunchAgents/de.{}.app.plist", name.to_lowercase())))
    }
    pub fn current(name: &str) -> Option<String> {
        super::plist_command(&std::fs::read_to_string(path(name)?).ok()?)
    }
    pub fn set(name: &str, value: &str) -> Result<(), String> {
        let p = path(name).ok_or("kein Benutzerordner")?;
        std::fs::create_dir_all(p.parent().unwrap()).map_err(|e| e.to_string())?;
        std::fs::write(p, super::plist(&format!("de.{}.app", name.to_lowercase()), value)).map_err(|e| e.to_string())
    }
    pub fn remove(name: &str) -> Result<(), String> {
        match path(name).map(std::fs::remove_file) {
            Some(Err(e)) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        }
    }
}

/// Zerlegt `"Pfad mit Leerzeichen" --argument` (so baut es `run_value`).
#[cfg_attr(not(any(test, target_os = "macos")), allow(dead_code))]
fn split_command(v: &str) -> Vec<String> {
    let v = v.trim();
    let (exe, rest) = match v.strip_prefix('"').and_then(|r| r.split_once('"')) {
        Some((e, r)) => (e.to_string(), r),
        None => v.split_once(' ').map(|(a, b)| (a.to_string(), b)).unwrap_or((v.to_string(), "")),
    };
    std::iter::once(exe).chain(rest.split_whitespace().map(String::from)).collect()
}

#[cfg_attr(not(any(test, target_os = "macos")), allow(dead_code))]
fn plist(label: &str, command: &str) -> String {
    let esc = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let args: String = split_command(command).iter().map(|a| format!("    <string>{}</string>\n", esc(a))).collect();
    format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<!-- {} -->\n<plist version=\"1.0\"><dict>\n  <key>Label</key><string>{label}</string>\n  <key>ProgramArguments</key><array>\n{args}  </array>\n  <key>RunAtLoad</key><true/>\n  <key>LimitLoadToSessionType</key><string>Aqua</string>\n</dict></plist>\n", esc(command).replace("--", "- -"))
}

/// Die eingetragene Kommandozeile (steht zum Vergleichen als Kommentar in der Datei).
#[cfg_attr(not(any(test, target_os = "macos")), allow(dead_code))]
fn plist_command(xml: &str) -> Option<String> {
    let c = xml.split_once("<!-- ")?.1.split_once(" -->")?.0;
    Some(c.replace("- -", "--").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&"))
}

#[cfg(not(any(windows, target_os = "macos")))]
mod imp {
    pub fn current(_: &str) -> Option<String> {
        None
    }
    pub fn set(_: &str, _: &str) -> Result<(), String> {
        Err("Autostart gibt es nur unter Windows und macOS".into())
    }
    pub fn remove(_: &str) -> Result<(), String> {
        Ok(())
    }
}

const NAME: &str = "Zenview";

/// Aktuell eingetragene Kommandozeile (falls vorhanden).
pub fn current() -> Option<String> {
    imp::current(NAME)
}
pub fn set(value: &str) -> Result<(), String> {
    imp::set(NAME, value)
}
pub fn remove() -> Result<(), String> {
    imp::remove(NAME)
}

/// Bringt den Eintrag in den gewünschten Zustand; gibt zurück, ob etwas geändert wurde.
/// Ein veralteter Pfad (portable Ordner verschoben) wird dabei automatisch auf den aktuellen gesetzt.
pub fn reconcile(wanted: Option<&str>) -> Result<bool, String> {
    reconcile_as(NAME, wanted)
}

fn reconcile_as(name: &str, wanted: Option<&str>) -> Result<bool, String> {
    match (wanted, imp::current(name)) {
        (Some(w), Some(c)) if w == c => Ok(false),
        (Some(w), _) => imp::set(name, w).map(|_| true),
        (None, Some(_)) => imp::remove(name).map(|_| true),
        (None, None) => Ok(false),
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    /// Schreibt wirklich in HKCU\...\Run (unter einem eigenen Testnamen) und räumt wieder auf.
    #[test]
    fn registry_roundtrip() {
        let n = "ZenviewTestEintrag";
        let _ = imp::remove(n);
        assert_eq!(imp::current(n), None);
        assert_eq!(reconcile_as(n, Some(r#""C:\a b\z.exe" --no-window"#)), Ok(true));
        assert_eq!(imp::current(n).as_deref(), Some(r#""C:\a b\z.exe" --no-window"#));
        assert_eq!(reconcile_as(n, Some(r#""C:\a b\z.exe" --no-window"#)), Ok(false), "unverändert");
        assert_eq!(reconcile_as(n, Some(r#""D:\neu\z.exe""#)), Ok(true), "alter Pfad wird ersetzt");
        assert_eq!(imp::current(n).as_deref(), Some(r#""D:\neu\z.exe""#));
        assert_eq!(reconcile_as(n, None), Ok(true));
        assert_eq!(imp::current(n), None);
        assert_eq!(reconcile_as(n, None), Ok(false));
    }
}

#[cfg(test)]
mod plist_tests {
    use super::*;

    #[test]
    fn launch_agent_roundtrip() {
        let cmd = crate::run_value(std::path::Path::new("/Applications/Tom & Jerry/Zenview.app/Contents/MacOS/zenview"), true);
        let x = plist("de.zenview.app", &cmd);
        assert!(x.contains("<string>/Applications/Tom &amp; Jerry/Zenview.app/Contents/MacOS/zenview</string>"), "{x}");
        assert!(x.contains("<string>--no-window</string>"));
        assert_eq!(plist_command(&x).as_deref(), Some(cmd.as_str()), "sonst würde die Datei ständig neu geschrieben");
        assert_eq!(split_command("zenview --a b"), vec!["zenview", "--a", "b"]);
    }
}
