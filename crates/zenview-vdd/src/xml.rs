//! Einstellungsdatei des Treibers (`vdd_settings.xml`) gezielt ändern, ohne den Rest anzutasten.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Mode {
    pub width: u32,
    pub height: u32,
    pub hz: u32,
}

impl std::fmt::Display for Mode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}×{} @ {} Hz", self.width, self.height, self.hz)
    }
}

/// Eine minimale, vollständige Datei für den Fall, dass keine vorhanden ist (Werte wie im mitgelieferten Original).
pub const TEMPLATE: &str = r#"<?xml version='1.0' encoding='utf-8'?>
<vdd_settings>
    <monitors>
        <count>1</count>
    </monitors>
    <gpu>
        <friendlyname>default</friendlyname>
    </gpu>
    <global>
        <g_refresh_rate>60</g_refresh_rate>
    </global>
    <resolutions>
        <resolution>
            <width>1920</width>
            <height>1080</height>
            <refresh_rate>60</refresh_rate>
        </resolution>
    </resolutions>
    <logging>
        <SendLogsThroughPipe>true</SendLogsThroughPipe>
        <logging>false</logging>
        <debuglogging>false</debuglogging>
    </logging>
    <colour>
        <SDR10bit>false</SDR10bit>
        <HDRPlus>false</HDRPlus>
        <ColourFormat>RGB</ColourFormat>
    </colour>
    <cursor>
        <HardwareCursor>true</HardwareCursor>
        <CursorMaxX>128</CursorMaxX>
        <CursorMaxY>128</CursorMaxY>
        <AlphaCursorSupport>true</AlphaCursorSupport>
        <XorCursorSupportLevel>2</XorCursorSupportLevel>
    </cursor>
</vdd_settings>
"#;

/// Gibt `(start, ende)` des Inhalts zwischen `<tag>` und `</tag>` zurück (erstes Vorkommen ab `from`).
fn inner(xml: &str, tag: &str, from: usize) -> Option<(usize, usize)> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let s = xml[from..].find(&open)? + from + open.len();
    let e = xml[s..].find(&close)? + s;
    Some((s, e))
}

/// Liest die (Breite, Höhe, Hz) der `<resolutions>`-Liste.
pub fn read_modes(xml: &str) -> Vec<Mode> {
    let Some((s, e)) = inner(xml, "resolutions", 0) else { return Vec::new() };
    let block = &xml[s..e];
    let mut out = Vec::new();
    let mut at = 0;
    while let Some((a, b)) = inner(block, "resolution", at) {
        let item = &block[a..b];
        let num = |t: &str| inner(item, t, 0).and_then(|(x, y)| item[x..y].trim().parse::<u32>().ok());
        if let (Some(width), Some(height), Some(hz)) = (num("width"), num("height"), num("refresh_rate")) {
            out.push(Mode { width, height, hz });
        }
        at = b + "</resolution>".len();
    }
    out
}

pub fn read_count(xml: &str) -> Option<u8> {
    let (s, e) = inner(xml, "monitors", 0)?;
    let block = &xml[s..e];
    let (a, b) = inner(block, "count", 0)?;
    block[a..b].trim().parse().ok()
}

/// Setzt Monitoranzahl und Modusliste; alles andere bleibt unverändert. Fehlt die Datei (`existing` leer),
/// wird die Vorlage verwendet. Die gewünschten Bildraten werden zusätzlich in die globale Liste aufgenommen.
pub fn patch_settings(existing: &str, count: u8, modes: &[Mode]) -> String {
    let mut x = if existing.trim().is_empty() { TEMPLATE.to_string() } else { existing.to_string() };

    // Anzahl
    if let Some((ms, me)) = inner(&x, "monitors", 0) {
        let block = x[ms..me].to_string();
        let new_block = match inner(&block, "count", 0) {
            Some((a, b)) => format!("{}{}{}", &block[..a], count, &block[b..]),
            None => format!("{block}<count>{count}</count>"),
        };
        x.replace_range(ms..me, &new_block);
    } else if let Some(p) = x.find("<vdd_settings>") {
        let at = p + "<vdd_settings>".len();
        x.insert_str(at, &format!("\n    <monitors>\n        <count>{count}</count>\n    </monitors>"));
    }

    // Modusliste (stets mindestens ein Eintrag, sonst kennt der Treiber keine Auflösung)
    let mut list: Vec<Mode> = Vec::new();
    for m in modes {
        if !list.contains(m) {
            list.push(*m);
        }
    }
    if list.is_empty() {
        list.push(Mode { width: 1920, height: 1080, hz: 60 });
    }
    let mut block = String::from("\n");
    for m in &list {
        block.push_str(&format!("        <resolution>\n            <width>{}</width>\n            <height>{}</height>\n            <refresh_rate>{}</refresh_rate>\n        </resolution>\n", m.width, m.height, m.hz));
    }
    block.push_str("    ");
    if let Some((rs, re)) = inner(&x, "resolutions", 0) {
        x.replace_range(rs..re, &block);
    } else if let Some(p) = x.find("</vdd_settings>") {
        x.insert_str(p, &format!("    <resolutions>{block}</resolutions>\n"));
    }

    // Globale Bildraten ergänzen
    let mut rates: Vec<u32> = Vec::new();
    if let Some((gs, ge)) = inner(&x, "global", 0) {
        let g = &x[gs..ge];
        let mut at = 0;
        while let Some((a, b)) = inner(g, "g_refresh_rate", at) {
            if let Ok(v) = g[a..b].trim().parse::<u32>() {
                rates.push(v);
            }
            at = b + "</g_refresh_rate>".len();
        }
        let missing: Vec<u32> = list.iter().map(|m| m.hz).filter(|h| !rates.contains(h)).collect::<std::collections::BTreeSet<_>>().into_iter().collect();
        if !missing.is_empty() {
            let add: String = missing.iter().map(|h| format!("        <g_refresh_rate>{h}</g_refresh_rate>\n")).collect();
            // vor dem Ende des <global>-Blocks einfügen (hinter der letzten Zeile)
            let ins = ge - x[gs..ge].len() + x[gs..ge].trim_end().len();
            x.insert_str(ins, &format!("\n{}", add.trim_end_matches('\n')));
        }
    } else if let Some(p) = x.find("<resolutions>") {
        let add: String = list.iter().map(|m| m.hz).collect::<std::collections::BTreeSet<_>>().into_iter().map(|h| format!("        <g_refresh_rate>{h}</g_refresh_rate>\n")).collect();
        x.insert_str(p, &format!("<global>\n{add}    </global>\n    "));
    }
    x
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "<?xml version='1.0'?>\n<vdd_settings>\n    <monitors>\n        <count>1</count>\n    </monitors>\n    <gpu>\n        <friendlyname>default</friendlyname>\n    </gpu>\n    <global>\n        <g_refresh_rate>60</g_refresh_rate>\n        <g_refresh_rate>144</g_refresh_rate>\n    </global>\n    <resolutions>\n        <resolution>\n            <width>1920</width>\n            <height>1080</height>\n            <refresh_rate>60</refresh_rate>\n        </resolution>\n    </resolutions>\n    <logging>\n        <logging>false</logging>\n    </logging>\n</vdd_settings>\n";

    #[test]
    fn reads_what_is_there() {
        assert_eq!(read_count(SAMPLE), Some(1));
        assert_eq!(read_modes(SAMPLE), vec![Mode { width: 1920, height: 1080, hz: 60 }]);
    }

    #[test]
    fn patch_sets_count_and_modes_and_keeps_the_rest() {
        let m = [Mode { width: 2560, height: 1440, hz: 120 }, Mode { width: 1280, height: 720, hz: 60 }];
        let out = patch_settings(SAMPLE, 3, &m);
        assert_eq!(read_count(&out), Some(3));
        assert_eq!(read_modes(&out), m.to_vec());
        assert!(out.contains("<friendlyname>default</friendlyname>"), "{out}");
        assert!(out.contains("<logging>false</logging>"));
        // 120 Hz kam neu in die globale Liste, 60 und 144 bleiben
        for h in [60, 120, 144] {
            assert!(out.contains(&format!("<g_refresh_rate>{h}</g_refresh_rate>")), "{h}: {out}");
        }
    }

    #[test]
    fn patch_is_idempotent() {
        let m = [Mode { width: 2560, height: 1440, hz: 120 }];
        let once = patch_settings(SAMPLE, 2, &m);
        assert_eq!(patch_settings(&once, 2, &m), once);
    }

    #[test]
    fn patch_from_nothing_uses_the_template() {
        let out = patch_settings("", 2, &[Mode { width: 1920, height: 1080, hz: 144 }]);
        assert_eq!(read_count(&out), Some(2));
        assert_eq!(read_modes(&out), vec![Mode { width: 1920, height: 1080, hz: 144 }]);
        assert!(out.contains("<g_refresh_rate>144</g_refresh_rate>"));
        assert!(out.contains("<cursor>"));
    }

    #[test]
    fn empty_mode_list_falls_back_to_1080p() {
        let out = patch_settings(SAMPLE, 1, &[]);
        assert_eq!(read_modes(&out), vec![Mode { width: 1920, height: 1080, hz: 60 }]);
    }

    #[test]
    fn duplicates_are_dropped_and_count_zero_works() {
        let m = Mode { width: 1920, height: 1080, hz: 60 };
        let out = patch_settings(SAMPLE, 0, &[m, m]);
        assert_eq!(read_modes(&out), vec![m]);
        assert_eq!(read_count(&out), Some(0));
    }

    #[test]
    fn handles_file_without_global_or_monitors() {
        let bare = "<vdd_settings>\n    <resolutions>\n    </resolutions>\n</vdd_settings>\n";
        let out = patch_settings(bare, 2, &[Mode { width: 1280, height: 720, hz: 90 }]);
        assert_eq!(read_count(&out), Some(2));
        assert!(out.contains("<g_refresh_rate>90</g_refresh_rate>"), "{out}");
        assert_eq!(read_modes(&out).len(), 1);
    }
}
