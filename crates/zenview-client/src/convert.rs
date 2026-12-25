//! Software-Rückfall für die Anzeige: NV12 (BT.709, eingeschränkter Bereich) → BGRA,
//! skaliert mit Seitenverhältnis (Letterbox). Plattformunabhängig, damit es getestet werden kann.

/// Ein NV12-Bild im Speicher: Y-Ebene ab `y_off`, UV-Ebene ab `uv_off`, Zeilenabstand `pitch`.
pub struct Nv12<'a> {
    pub data: &'a [u8],
    pub y_off: usize,
    pub uv_off: usize,
    pub pitch: usize,
    /// sichtbare Größe (kann kleiner sein als die Textur, z. B. 1080 statt 1088)
    pub width: usize,
    pub height: usize,
}

#[inline]
fn yuv_to_bgra(y: u8, u: u8, v: u8) -> [u8; 4] {
    let c = (y as i32 - 16).max(0) * 298;
    let d = u as i32 - 128;
    let e = v as i32 - 128;
    let r = (c + 459 * e + 128) >> 8;
    let g = (c - 55 * d - 136 * e + 128) >> 8;
    let b = (c + 541 * d + 128) >> 8;
    [b.clamp(0, 255) as u8, g.clamp(0, 255) as u8, r.clamp(0, 255) as u8, 255]
}

/// Zeichnet `src` in das Rechteck `rect` = (links, oben, rechts, unten) von `dst`
/// (BGRA, `dst_w` × `dst_h`). Alles außerhalb des Rechtecks wird schwarz.
pub fn nv12_to_bgra_fit(src: &Nv12, dst: &mut [u8], dst_w: usize, dst_h: usize, rect: (i32, i32, i32, i32)) {
    assert!(dst.len() >= dst_w * dst_h * 4);
    let (l, t, r, b) = rect;
    let (l, t) = (l.max(0) as usize, t.max(0) as usize);
    let (r, b) = ((r.max(0) as usize).min(dst_w), (b.max(0) as usize).min(dst_h));
    // Hintergrund schwarz (opak).
    for px in dst[..dst_w * dst_h * 4].chunks_exact_mut(4) {
        px.copy_from_slice(&[0, 0, 0, 255]);
    }
    if r <= l || b <= t || src.width == 0 || src.height == 0 {
        return;
    }
    let (rw, rh) = (r - l, b - t);
    // Spaltenzuordnung einmal berechnen.
    let xmap: Vec<usize> = (0..rw).map(|x| (x * src.width / rw).min(src.width - 1)).collect();
    for dy in 0..rh {
        let sy = (dy * src.height / rh).min(src.height - 1);
        let yrow = src.y_off + sy * src.pitch;
        let uvrow = src.uv_off + (sy / 2) * src.pitch;
        let out = &mut dst[((t + dy) * dst_w + l) * 4..((t + dy) * dst_w + r) * 4];
        for (dx, px) in out.chunks_exact_mut(4).enumerate() {
            let sx = xmap[dx];
            let y = src.data[yrow + sx];
            let ui = uvrow + (sx & !1);
            let c = yuv_to_bgra(y, src.data[ui], src.data[ui + 1]);
            px.copy_from_slice(&c);
        }
    }
}

/// Zielrechteck (links, oben, rechts, unten) des Bildes im Fenster: ganz sichtbar, Seitenverhältnis erhalten, mittig.
pub fn letterbox(src: (u32, u32), win: (u32, u32)) -> (i32, i32, i32, i32) {
    let (sw, sh) = (src.0.max(1) as f64, src.1.max(1) as f64);
    let (ww, wh) = (win.0.max(1) as f64, win.1.max(1) as f64);
    let scale = (ww / sw).min(wh / sh);
    let (dw, dh) = ((sw * scale).round() as i32, (sh * scale).round() as i32);
    let left = (win.0 as i32 - dw) / 2;
    let top = (win.1 as i32 - dh) / 2;
    (left, top, left + dw, top + dh)
}

/// Sammelt Bruchteile (feines Scrollen, langsame Mausbewegung), statt sie abzuschneiden.
#[derive(Default)]
pub struct Rest(f64, f64);

impl Rest {
    pub fn add(&mut self, x: f64, y: f64) -> Option<(i32, i32)> {
        self.0 += x;
        self.1 += y;
        let (ix, iy) = (self.0.trunc(), self.1.trunc());
        self.0 -= ix;
        self.1 -= iy;
        (ix != 0.0 || iy != 0.0).then_some((ix as i32, iy as i32))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letterbox_centers() {
        assert_eq!(letterbox((1920, 1080), (1280, 720)), (0, 0, 1280, 720));
        assert_eq!(letterbox((1920, 1080), (1000, 1000)), (0, 218, 1000, 781));
        assert_eq!(letterbox((100, 200), (400, 200)), (150, 0, 250, 200));
    }

    #[test]
    fn slow_movement_adds_up() {
        let mut r = Rest::default();
        let sum = (0..10).filter_map(|_| r.add(0.3, -0.25)).fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1));
        assert!((2..=3).contains(&sum.0) && sum.1 == -2, "{sum:?}");
    }

    /// NV12-Bild einfarbig aus Y/U/V bauen, mit Zeilenpolster (pitch > width) und Texturhöhe > Bildhöhe.
    fn solid(w: usize, h: usize, pitch: usize, tex_h: usize, y: u8, u: u8, v: u8) -> (Vec<u8>, usize) {
        let mut d = vec![0u8; pitch * tex_h * 3 / 2];
        for row in 0..h {
            d[row * pitch..row * pitch + w].fill(y);
        }
        let uv_off = pitch * tex_h;
        for row in 0..h / 2 {
            for x in (0..w).step_by(2) {
                d[uv_off + row * pitch + x] = u;
                d[uv_off + row * pitch + x + 1] = v;
            }
        }
        (d, uv_off)
    }

    fn px(dst: &[u8], w: usize, x: usize, y: usize) -> [u8; 4] {
        let i = (y * w + x) * 4;
        [dst[i], dst[i + 1], dst[i + 2], dst[i + 3]]
    }

    #[test]
    fn white_black_and_red() {
        // Weiß: Y=235, U=V=128
        let (d, uv) = solid(64, 32, 96, 32, 235, 128, 128);
        let s = Nv12 { data: &d, y_off: 0, uv_off: uv, pitch: 96, width: 64, height: 32 };
        let mut out = vec![0u8; 64 * 32 * 4];
        nv12_to_bgra_fit(&s, &mut out, 64, 32, (0, 0, 64, 32));
        let p = px(&out, 64, 10, 10);
        assert!(p[0] >= 253 && p[1] >= 253 && p[2] >= 253 && p[3] == 255, "{p:?}");
        // Schwarz: Y=16
        let (d, uv) = solid(64, 32, 96, 32, 16, 128, 128);
        let s = Nv12 { data: &d, y_off: 0, uv_off: uv, pitch: 96, width: 64, height: 32 };
        nv12_to_bgra_fit(&s, &mut out, 64, 32, (0, 0, 64, 32));
        assert_eq!(&px(&out, 64, 3, 3)[..3], &[0, 0, 0]);
        // Rot (BT.709): Y=63, U=102, V=240
        let (d, uv) = solid(64, 32, 96, 32, 63, 102, 240);
        let s = Nv12 { data: &d, y_off: 0, uv_off: uv, pitch: 96, width: 64, height: 32 };
        nv12_to_bgra_fit(&s, &mut out, 64, 32, (0, 0, 64, 32));
        let p = px(&out, 64, 20, 8);
        assert!(p[2] > 240 && p[1] < 20 && p[0] < 20, "{p:?}");
    }

    #[test]
    fn letterbox_and_padding() {
        // Quelle 64x32 in Textur 64x48 (Polster unten), Ziel 128x128 mit Rechteck 128x64 mittig.
        let (d, uv) = solid(64, 32, 64, 48, 235, 128, 128);
        let s = Nv12 { data: &d, y_off: 0, uv_off: uv, pitch: 64, width: 64, height: 32 };
        let mut out = vec![7u8; 128 * 128 * 4];
        nv12_to_bgra_fit(&s, &mut out, 128, 128, (0, 32, 128, 96));
        assert_eq!(px(&out, 128, 5, 5), [0, 0, 0, 255], "Balken oben schwarz");
        assert_eq!(px(&out, 128, 5, 120), [0, 0, 0, 255], "Balken unten schwarz");
        assert!(px(&out, 128, 64, 64)[0] > 250, "Bild weiß");
        assert!(px(&out, 128, 0, 32)[0] > 250 && px(&out, 128, 127, 95)[0] > 250, "Ränder des Bildes");
    }
}
