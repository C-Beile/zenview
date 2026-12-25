//! Übersetzung zwischen Tastatur-Scancodes (Set 1, wie sie im Protokoll stehen) und den virtuellen
//! Tastencodes von macOS (kVK_…). Beides beschreibt die physische Taste, unabhängig vom Tastaturlayout.

/// (Scancode, erweitert, macOS-Tastencode)
const TABLE: &[(u16, bool, u16)] = &[
    (0x01, false, 0x35), // Esc
    (0x02, false, 0x12), (0x03, false, 0x13), (0x04, false, 0x14), (0x05, false, 0x15), (0x06, false, 0x17),
    (0x07, false, 0x16), (0x08, false, 0x1A), (0x09, false, 0x1C), (0x0A, false, 0x19), (0x0B, false, 0x1D),
    (0x0C, false, 0x1B), (0x0D, false, 0x18), (0x0E, false, 0x33), (0x0F, false, 0x30),
    (0x10, false, 0x0C), (0x11, false, 0x0D), (0x12, false, 0x0E), (0x13, false, 0x0F), (0x14, false, 0x11),
    (0x15, false, 0x10), (0x16, false, 0x20), (0x17, false, 0x22), (0x18, false, 0x1F), (0x19, false, 0x23),
    (0x1A, false, 0x21), (0x1B, false, 0x1E), (0x1C, false, 0x24),
    (0x1D, false, 0x3B), // Strg links
    (0x1E, false, 0x00), (0x1F, false, 0x01), (0x20, false, 0x02), (0x21, false, 0x03), (0x22, false, 0x05),
    (0x23, false, 0x04), (0x24, false, 0x26), (0x25, false, 0x28), (0x26, false, 0x25), (0x27, false, 0x29),
    (0x28, false, 0x27), (0x29, false, 0x32),
    (0x2A, false, 0x38), // Umschalt links
    (0x2B, false, 0x2A),
    (0x2C, false, 0x06), (0x2D, false, 0x07), (0x2E, false, 0x08), (0x2F, false, 0x09), (0x30, false, 0x0B),
    (0x31, false, 0x2D), (0x32, false, 0x2E), (0x33, false, 0x2B), (0x34, false, 0x2F), (0x35, false, 0x2C),
    (0x36, false, 0x3C), // Umschalt rechts
    (0x37, false, 0x43),
    (0x38, false, 0x3A), // Alt links = Option
    (0x39, false, 0x31),
    (0x3A, false, 0x39), // Feststelltaste
    (0x3B, false, 0x7A), (0x3C, false, 0x78), (0x3D, false, 0x63), (0x3E, false, 0x76), (0x3F, false, 0x60),
    (0x40, false, 0x61), (0x41, false, 0x62), (0x42, false, 0x64), (0x43, false, 0x65), (0x44, false, 0x6D),
    (0x45, false, 0x47), // Num
    (0x46, false, 0x6B), // Rollen = F14
    (0x47, false, 0x59), (0x48, false, 0x5B), (0x49, false, 0x5C), (0x4A, false, 0x4E), (0x4B, false, 0x56),
    (0x4C, false, 0x57), (0x4D, false, 0x58), (0x4E, false, 0x45), (0x4F, false, 0x53), (0x50, false, 0x54),
    (0x51, false, 0x55), (0x52, false, 0x52), (0x53, false, 0x41),
    (0x56, false, 0x0A), // ISO-Taste „< >“
    (0x57, false, 0x67), (0x58, false, 0x6F),
    (0x66, false, 0x71), // F15
    (0x1C, true, 0x4C), (0x1D, true, 0x3E), (0x35, true, 0x4B),
    (0x37, true, 0x69), // Druck = F13
    (0x38, true, 0x3D),
    (0x47, true, 0x73), (0x48, true, 0x7E), (0x49, true, 0x74), (0x4B, true, 0x7B), (0x4D, true, 0x7C),
    (0x4F, true, 0x77), (0x50, true, 0x7D), (0x51, true, 0x79), (0x52, true, 0x72), (0x53, true, 0x75),
    (0x5B, true, 0x37), // Windows links = Cmd
    (0x5C, true, 0x36),
    (0x5D, true, 0x6E), // Menü
    (0x20, true, 0x4A), (0x2E, true, 0x49), (0x30, true, 0x48), // Stumm, leiser, lauter
];

const MAC_GRAVE: u16 = 0x32;
const MAC_SECTION: u16 = 0x0A;

/// Bei ISO-Tastaturen (z. B. deutsch) meldet macOS die Tasten „^“ und „<“ vertauscht gegenüber ANSI.
fn iso_swap(vk: u16, iso: bool) -> u16 {
    match vk {
        MAC_GRAVE if iso => MAC_SECTION,
        MAC_SECTION if iso => MAC_GRAVE,
        v => v,
    }
}

pub fn scancode_to_mac(scancode: u16, extended: bool, iso: bool) -> Option<u16> {
    TABLE.iter().find(|(s, e, _)| *s == scancode && *e == extended).map(|(_, _, vk)| iso_swap(*vk, iso))
}

pub fn mac_to_scancode(vk: u16, iso: bool) -> Option<(u16, bool)> {
    let vk = iso_swap(vk, iso);
    TABLE.iter().find(|(_, _, v)| *v == vk).map(|(s, e, _)| (*s, *e))
}

/// Cmd-Taste des Macs wie Strg behandeln (Cmd+C kopiert dann auch unter Windows), Strg dafür als Windows-Taste.
pub fn swap_cmd_ctrl(k: (u16, bool)) -> (u16, bool) {
    match k {
        (0x5B, true) => (0x1D, false),
        (0x5C, true) => (0x1D, true),
        (0x1D, false) => (0x5B, true),
        (0x1D, true) => (0x5C, true),
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn table_is_one_to_one() {
        let a: HashSet<_> = TABLE.iter().map(|(s, e, _)| (*s, *e)).collect();
        let b: HashSet<_> = TABLE.iter().map(|(_, _, v)| *v).collect();
        assert_eq!(a.len(), TABLE.len(), "Scancode doppelt");
        assert_eq!(b.len(), TABLE.len(), "Mac-Code doppelt");
        for iso in [false, true] {
            for (s, e, _) in TABLE {
                let vk = scancode_to_mac(*s, *e, iso).unwrap();
                assert_eq!(mac_to_scancode(vk, iso), Some((*s, *e)));
            }
        }
    }

    #[test]
    fn important_keys() {
        assert_eq!(scancode_to_mac(0x1E, false, false), Some(0x00)); // A
        assert_eq!(scancode_to_mac(0x5B, true, false), Some(0x37)); // Win → Cmd
        assert_eq!(scancode_to_mac(0x1C, true, false), Some(0x4C)); // Enter im Ziffernblock
        assert_eq!(scancode_to_mac(0x29, false, true), Some(0x0A)); // ^ auf deutscher Mac-Tastatur
        assert_eq!(scancode_to_mac(0x56, false, true), Some(0x32)); // <
        assert_eq!(scancode_to_mac(0xFF, false, false), None);
    }

    #[test]
    fn cmd_as_ctrl_is_reversible() {
        for k in [(0x5B, true), (0x5C, true), (0x1D, false), (0x1D, true), (0x2E, false)] {
            assert_eq!(swap_cmd_ctrl(swap_cmd_ctrl(k)), k);
        }
        assert_eq!(swap_cmd_ctrl((0x5B, true)), (0x1D, false));
    }
}
