//! Immersiv-Modus: welche Tasten gehen an den Host statt an den lokalen PC?
//!
//! Reine Entscheidungslogik (ohne Windows-API), damit sie auf jedem System getestet werden kann.
//! Der Windows-Tastatur-Hook (`kbhook.rs`) ruft nur noch `Filter::decide` auf.

use std::collections::HashSet;

pub const VK_TAB: u32 = 0x09;
pub const VK_ESCAPE: u32 = 0x1B;
pub const VK_F4: u32 = 0x73;
pub const VK_LWIN: u32 = 0x5B;
pub const VK_RWIN: u32 = 0x5C;

/// Merkt sich, welche Tasten (Druck) abgefangen wurden, damit auch das Loslassen
/// abgefangen wird – selbst wenn Alt/Strg inzwischen schon losgelassen sind.
/// Sonst bliebe die Taste am Host „hängen“.
#[derive(Default)]
pub struct Filter {
    held: HashSet<u32>,
}

impl Filter {
    /// `true` = Taste verschlucken (lokaler PC sieht sie nicht) und an den Host schicken.
    pub fn decide(&mut self, vk: u32, down: bool, alt: bool, ctrl: bool) -> bool {
        if !down {
            return self.held.remove(&vk);
        }
        if self.held.contains(&vk) {
            return true; // Wiederholung (Auto-Repeat) einer schon abgefangenen Taste
        }
        let take = match vk {
            VK_LWIN | VK_RWIN => true,
            VK_TAB => alt,
            VK_ESCAPE => alt || ctrl,
            VK_F4 => alt,
            _ => false,
        };
        if take {
            self.held.insert(vk);
        }
        take
    }

    /// Alle gemerkten Tasten (z. B. beim Verlassen des Fensters) und deren Loslassen am Host nachholen.
    pub fn drain(&mut self) -> Vec<u32> {
        self.held.drain().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_key_always_goes_to_host() {
        let mut f = Filter::default();
        assert!(f.decide(VK_LWIN, true, false, false));
        assert!(f.decide(VK_LWIN, true, false, false), "auto-repeat");
        assert!(f.decide(VK_LWIN, false, false, false));
        assert!(f.decide(VK_RWIN, true, false, false));
        assert!(f.decide(VK_RWIN, false, false, false));
    }

    #[test]
    fn plain_keys_stay_with_the_normal_path() {
        let mut f = Filter::default();
        assert!(!f.decide(0x41, true, false, false)); // A
        assert!(!f.decide(0x41, false, false, false));
        assert!(!f.decide(VK_TAB, true, false, false), "Tab ohne Alt ist normales Tab");
        assert!(!f.decide(VK_TAB, false, false, false));
        assert!(!f.decide(VK_ESCAPE, true, false, false));
        assert!(!f.decide(VK_F4, true, false, false), "F4 ohne Alt bleibt normal");
    }

    #[test]
    fn alt_tab_alt_esc_ctrl_esc_alt_f4_go_to_host() {
        let mut f = Filter::default();
        assert!(f.decide(VK_TAB, true, true, false));
        assert!(f.decide(VK_TAB, false, false, false), "Loslassen auch nach Alt-Loslassen");
        assert!(f.decide(VK_ESCAPE, true, true, false));
        assert!(f.decide(VK_ESCAPE, false, false, false));
        assert!(f.decide(VK_ESCAPE, true, false, true));
        assert!(f.decide(VK_ESCAPE, false, false, false));
        assert!(f.decide(VK_F4, true, true, false));
        assert!(f.decide(VK_F4, false, true, false));
    }

    #[test]
    fn release_without_press_is_not_swallowed() {
        let mut f = Filter::default();
        assert!(!f.decide(VK_LWIN, false, false, false), "Taste war vor dem Hook schon unten: normal durchlassen");
    }

    #[test]
    fn drain_returns_held_keys_once() {
        let mut f = Filter::default();
        f.decide(VK_LWIN, true, false, false);
        let mut d = f.drain();
        d.sort();
        assert_eq!(d, vec![VK_LWIN]);
        assert!(f.drain().is_empty());
    }
}
