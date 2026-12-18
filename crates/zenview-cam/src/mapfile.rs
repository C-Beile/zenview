//! Dateiabbild (Memory-Mapped File) für die Austauschdatei zwischen Host-Programm und Kamera-DLL.
//! Wird auch von `zenview-vcam` per `#[path]` eingebunden – darum nur `windows` + `std`.

use std::path::Path;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Memory::*;

pub struct Mapped {
    file: HANDLE,
    map: HANDLE,
    ptr: *mut u8,
    pub len: usize,
}
unsafe impl Send for Mapped {}

impl Mapped {
    /// `writable`: Datei anlegen/erweitern und beschreibbar abbilden; sonst nur lesen (Datei muss existieren).
    pub fn open(path: &Path, writable: bool, len: usize) -> Result<Mapped, String> {
        let wide: Vec<u16> = path.to_string_lossy().encode_utf16().chain(std::iter::once(0)).collect();
        unsafe {
            let (access, disp, prot, view) = if writable {
                (FILE_GENERIC_READ.0 | FILE_GENERIC_WRITE.0, OPEN_ALWAYS, PAGE_READWRITE, FILE_MAP_WRITE)
            } else {
                (FILE_GENERIC_READ.0, OPEN_EXISTING, PAGE_READONLY, FILE_MAP_READ)
            };
            let file = CreateFileW(
                PCWSTR(wide.as_ptr()),
                access,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                disp,
                FILE_ATTRIBUTE_NORMAL,
                None,
            )
            .map_err(|e| format!("Datei {} nicht zu öffnen: {e}", path.display()))?;
            let map = match CreateFileMappingW(file, None, prot, 0, len as u32, PCWSTR::null()) {
                Ok(m) => m,
                Err(e) => {
                    let _ = CloseHandle(file);
                    return Err(format!("Dateiabbild fehlgeschlagen: {e}"));
                }
            };
            let view = MapViewOfFile(map, view, 0, 0, len);
            if view.Value.is_null() {
                let _ = CloseHandle(map);
                let _ = CloseHandle(file);
                return Err("MapViewOfFile fehlgeschlagen".into());
            }
            Ok(Mapped { file, map, ptr: view.Value as *mut u8, len })
        }
    }

    pub fn ptr(&self) -> *mut u8 {
        self.ptr
    }
}

impl Drop for Mapped {
    fn drop(&mut self) {
        unsafe {
            let _ = UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS { Value: self.ptr as *mut _ });
            let _ = CloseHandle(self.map);
            let _ = CloseHandle(self.file);
        }
    }
}
