//! Umrechnung der DXGI-Mauszeigerformen in BGRA (plattformunabhängig, testbar).

/// Monochrom: `data` enthält AND-Maske (obere Hälfte) und XOR-Maske (untere Hälfte),
/// 1 Bit pro Pixel, Zeilenlänge `pitch` Bytes, `height` ist die echte Höhe (nicht doppelt).
pub fn mono_to_bgra(width: u32, height: u32, pitch: u32, data: &[u8]) -> Vec<u8> {
    let (w, h, p) = (width as usize, height as usize, pitch as usize);
    let mut out = vec![0u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let bit = 0x80u8 >> (x % 8);
            let ai = y * p + x / 8;
            let xi = (y + h) * p + x / 8;
            if xi >= data.len() {
                continue;
            }
            let and = data[ai] & bit != 0;
            let xor = data[xi] & bit != 0;
            let o = (y * w + x) * 4;
            // AND=1,XOR=0: transparent; AND=0,XOR=0: schwarz; AND=0,XOR=1: weiß;
            // AND=1,XOR=1: invertiert → als halbtransparentes Weiß angenähert.
            let (v, a) = match (and, xor) {
                (true, false) => (0, 0),
                (false, false) => (0, 255),
                (false, true) => (255, 255),
                (true, true) => (255, 160),
            };
            out[o..o + 4].copy_from_slice(&[v, v, v, a]);
        }
    }
    out
}

/// Farbe mit Alpha (DXGI_OUTDUPL_POINTER_SHAPE_TYPE_COLOR): bereits BGRA, ggf. Zeilenpadding.
pub fn color_to_bgra(width: u32, height: u32, pitch: u32, data: &[u8]) -> Vec<u8> {
    let (w, h, p) = (width as usize, height as usize, pitch as usize);
    let mut out = vec![0u8; w * h * 4];
    for y in 0..h {
        let src = y * p;
        if src + w * 4 <= data.len() {
            out[y * w * 4..(y + 1) * w * 4].copy_from_slice(&data[src..src + w * 4]);
        }
    }
    out
}

/// Maskiertes Farbformat: Alpha-Byte 0 = Farbe ersetzt Pixel, 0xFF = Farbe wird mit
/// dem Hintergrund XOR-verknüpft. XOR lässt sich nicht exakt abbilden; wir zeigen
/// schwarze XOR-Pixel transparent und andere deckend.
pub fn masked_to_bgra(width: u32, height: u32, pitch: u32, data: &[u8]) -> Vec<u8> {
    let mut out = color_to_bgra(width, height, pitch, data);
    for px in out.chunks_exact_mut(4) {
        if px[3] == 0 {
            px[3] = 255;
        } else if px[0] == 0 && px[1] == 0 && px[2] == 0 {
            px[3] = 0;
        } else {
            px[3] = 255;
        }
    }
    out
}
