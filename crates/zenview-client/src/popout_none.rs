//! Ohne Start-Animation (macOS): das Stream-Fenster erscheint sofort selbst.
pub struct Popout;

impl Popout {
    pub fn start(_label: String, _target: (i32, i32, i32, i32)) -> Popout {
        Popout
    }
    pub fn finish(&self) {}
    pub fn abort(&self) {}
}
