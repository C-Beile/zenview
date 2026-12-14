# Drittkomponenten

Zenview enthält **keinen** Code aus Sunshine, Moonlight, Apollo oder Parsec (GPL-3.0 bzw. proprietär).

| Komponente | Lizenz | Verwendung |
|---|---|---|
| NVENC-Bindings aus `nvidia-video-codec-sdk` 0.4.0 (Viliam Vadocz) | MIT (Text: `THIRD_PARTY_nvidia-video-codec-sdk.LICENSE`) | `crates/zenview-host/src/nvenc_sys/`, ohne `extern`-Block; DLL wird zur Laufzeit geladen |
| `windows`, `windows-sys` (Microsoft) | MIT/Apache-2.0 | Win32/D3D11/DXGI/Media Foundation |
| `winit`, `gilrs`, `socket2`, `libloading`, `vigem-client` | MIT/Apache-2.0 | Fenster, Gamepad, Sockets, DLL-Laden, ViGEm-Anbindung |
| `snow`, `spake2`, `chacha20poly1305`, `blake2`, `reed-solomon-erasure`, `postcard`, `serde` | MIT/Apache-2.0 | Protokoll, Krypto, FEC |

Zur Laufzeit optional (vom Nutzer installiert, nicht mitgeliefert): ViGEmBus (BSD-3-Clause) für virtuelle Gamepads.
Vollständige Lizenzliste: `cargo install cargo-license && cargo license`.
