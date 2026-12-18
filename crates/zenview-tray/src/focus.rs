//! Bringt ein schon offenes Zenview-Fenster (die Oberfläche im Edge/Chrome-App-Fenster) nach vorn,
//! statt ein zweites zu öffnen.

/// Ist das ein Fenster der Zenview-Oberfläche? Browserfenster (Klasse `Chrome_WidgetWin…` bzw. Firefox) mit Titel
/// „Zenview…“. Die Stream-Fenster („Zenview – <Host>“) haben eine andere Fensterklasse und zählen nicht.
pub fn is_ui_window(title: &str, class: &str) -> bool {
    title.starts_with("Zenview") && (class.starts_with("Chrome_WidgetWin") || class == "MozillaWindowClass")
}

/// Zeigt das Fenster (aus der Taskleiste zurückgeholt) und gibt ihm den Fokus. `false`, wenn keins gefunden wurde.
pub fn focus_ui_window() -> bool {
    #[cfg(windows)]
    {
        win::focus()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

#[cfg(windows)]
mod win {
    use super::is_ui_window;
    use windows::core::BOOL;
    use windows::Win32::Foundation::*;
    use windows::Win32::UI::WindowsAndMessaging::*;

    unsafe extern "system" fn each(hwnd: HWND, lp: LPARAM) -> BOOL {
        if !IsWindowVisible(hwnd).as_bool() {
            return true.into();
        }
        let mut t = [0u16; 256];
        let mut c = [0u16; 128];
        let tl = GetWindowTextW(hwnd, &mut t).max(0) as usize;
        let cl = GetClassNameW(hwnd, &mut c).max(0) as usize;
        if is_ui_window(&String::from_utf16_lossy(&t[..tl]), &String::from_utf16_lossy(&c[..cl])) {
            *(lp.0 as *mut Option<HWND>) = Some(hwnd);
            return false.into(); // gefunden, Suche beenden
        }
        true.into()
    }

    pub fn focus() -> bool {
        let mut found: Option<HWND> = None;
        unsafe {
            let _ = EnumWindows(Some(each), LPARAM(&mut found as *mut _ as isize));
            let Some(h) = found else { return false };
            if IsIconic(h).as_bool() {
                let _ = ShowWindow(h, SW_RESTORE);
            }
            let _ = SetForegroundWindow(h);
            true
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_only_the_ui_window() {
        assert!(is_ui_window("Zenview", "Chrome_WidgetWin_1"));
        assert!(is_ui_window("Zenview – Microsoft Edge", "Chrome_WidgetWin_1"));
        assert!(!is_ui_window("Zenview – MeinHost (1920×1080)", "winit_window_class"));
        assert!(!is_ui_window("Google", "Chrome_WidgetWin_1"));
    }
}
