//! Kleine GDI-Helfer für die selbst gezeichneten Oberflächen (Dashboard, Start-Animation).

use windows::core::PCWSTR;
use windows::Win32::Foundation::{COLORREF, HWND, RECT};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::HiDpi::GetDpiForWindow;

pub type Rgb = (u8, u8, u8);

pub fn rgb(c: Rgb) -> COLORREF {
    COLORREF(c.0 as u32 | (c.1 as u32) << 8 | (c.2 as u32) << 16)
}

pub fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let t = t.clamp(0.0, 1.0);
    let f = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    (f(a.0, b.0), f(a.1, b.1), f(a.2, b.2))
}

pub fn ease_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

/// Leicht überschwingende Kurve („Blop“).
pub fn ease_out_back(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    const C1: f32 = 1.4;
    const C3: f32 = C1 + 1.0;
    1.0 + C3 * (t - 1.0).powi(3) + C1 * (t - 1.0).powi(2)
}

pub fn scale_of(hwnd: HWND) -> f32 {
    let d = unsafe { GetDpiForWindow(hwnd) };
    if d == 0 {
        1.0
    } else {
        d as f32 / 96.0
    }
}

pub fn contains(r: &RECT, x: i32, y: i32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

pub unsafe fn fill_round(hdc: HDC, r: &RECT, c: Rgb, radius: i32) {
    let brush = CreateSolidBrush(rgb(c));
    let old_b = SelectObject(hdc, brush.into());
    let old_p = SelectObject(hdc, GetStockObject(NULL_PEN));
    let _ = RoundRect(hdc, r.left, r.top, r.right + 1, r.bottom + 1, radius, radius);
    SelectObject(hdc, old_p);
    SelectObject(hdc, old_b);
    let _ = DeleteObject(brush.into());
}

pub unsafe fn fill_rect(hdc: HDC, r: &RECT, c: Rgb) {
    let brush = CreateSolidBrush(rgb(c));
    FillRect(hdc, r, brush);
    let _ = DeleteObject(brush.into());
}

pub unsafe fn fill_circle(hdc: HDC, cx: i32, cy: i32, rad: i32, c: Rgb) {
    let brush = CreateSolidBrush(rgb(c));
    let old_b = SelectObject(hdc, brush.into());
    let old_p = SelectObject(hdc, GetStockObject(NULL_PEN));
    let _ = Ellipse(hdc, cx - rad, cy - rad, cx + rad + 1, cy + rad + 1);
    SelectObject(hdc, old_p);
    SelectObject(hdc, old_b);
    let _ = DeleteObject(brush.into());
}

pub unsafe fn text(hdc: HDC, s: &str, r: &mut RECT, c: Rgb, flags: DRAW_TEXT_FORMAT) {
    SetTextColor(hdc, rgb(c));
    let mut v: Vec<u16> = s.encode_utf16().collect();
    DrawTextW(hdc, &mut v, r, flags | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX);
}

/// Schrift „Segoe UI“ in Pixelhöhe `px` (negativ = Zeichenhöhe), Gewicht 400/600/700.
pub unsafe fn font(px: i32, weight: i32, name: PCWSTR) -> HFONT {
    CreateFontW(-px, 0, 0, 0, weight, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, 0, name)
}

/// Doppelpuffer: zeichnet mit `draw` in ein Bitmap und kopiert es auf den Bildschirm.
pub unsafe fn buffered(hwnd: HWND, draw: impl FnOnce(HDC, &RECT)) {
    let mut ps = PAINTSTRUCT::default();
    let hdc = BeginPaint(hwnd, &mut ps);
    let mut rc = RECT::default();
    let _ = windows::Win32::UI::WindowsAndMessaging::GetClientRect(hwnd, &mut rc);
    let (w, h) = (rc.right - rc.left, rc.bottom - rc.top);
    if w > 0 && h > 0 {
        let mem = CreateCompatibleDC(Some(hdc));
        let bmp = CreateCompatibleBitmap(hdc, w, h);
        let old = SelectObject(mem, bmp.into());
        SetBkMode(mem, TRANSPARENT);
        draw(mem, &rc);
        let _ = BitBlt(hdc, 0, 0, w, h, Some(mem), 0, 0, SRCCOPY);
        SelectObject(mem, old);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(mem);
    }
    let _ = EndPaint(hwnd, &ps);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn easing_curves() {
        assert!((ease_out_back(0.0)).abs() < 1e-5);
        assert!((ease_out_back(1.0) - 1.0).abs() < 1e-5);
        assert!(ease_out_back(0.8) > 1.0, "überschwingt kurz");
        assert!((ease_out_cubic(0.5) - 0.875).abs() < 1e-5);
        assert_eq!(mix((0, 0, 0), (100, 200, 50), 0.5), (50, 100, 25));
    }
}
