# Drittkomponenten

Zenview enthält **keinen** Code aus Sunshine, Moonlight, Apollo oder Parsec (GPL-3.0 bzw. proprietär).

| Komponente | Lizenz | Verwendung |
|---|---|---|
| NVENC-Bindings aus `nvidia-video-codec-sdk` 0.4.0 (Viliam Vadocz) | MIT (Text: `THIRD_PARTY_nvidia-video-codec-sdk.LICENSE`) | `crates/zenview-host/src/nvenc_sys/`, ohne `extern`-Block; DLL wird zur Laufzeit geladen |
| `windows`, `windows-sys` (Microsoft) | MIT/Apache-2.0 | Win32/D3D11/DXGI/Media Foundation |
| `objc2` und die Apple-Framework-Anbindungen `objc2-*`, `block2`, `dispatch2` | MIT / Zlib / Apache-2.0 | macOS: Aufnahme, Encoder, Fenster, Eingaben |
| `cpal` | Apache-2.0 | macOS: Mikrofon und Wiedergabe |
| `if-addrs` | MIT oder BSD-3-Clause | Netzwerkkarten für die LAN-Suche |
| `winit`, `gilrs`, `socket2`, `libloading`, `vigem-client` | MIT/Apache-2.0 | Fenster, Gamepad, Sockets, DLL-Laden, ViGEm-Anbindung |
| `snow`, `spake2`, `chacha20poly1305`, `blake2`, `reed-solomon-erasure`, `postcard`, `serde` | MIT/Apache-2.0 | Protokoll, Krypto, FEC |

Die virtuelle Kamera (`crates/zenview-vcam`) ist eine **eigene Rust-Implementierung**; als Referenz für den Ablauf (Aktivierung → Quelle → Stream, nötige Attribute) wurde das öffentliche Microsoft-Beispiel „VirtualCamera“ (Windows-Camera, MIT-Lizenz) gelesen, es wurde **kein Code übernommen**.

**Virtuelle Monitore:** Das portable ZIP enthält im Ordner `vdd/` den **Virtual Display Driver** von VirtualDrivers
(<https://github.com/VirtualDrivers/Virtual-Display-Driver>, **MIT**, Lizenztext liegt in `vdd/LICENSE.txt`), unverändert, Release 26.12.3, mit
SignPath-Foundation-Signatur. Die CI lädt genau diesen Stand, prüft SHA-256 (`9238068C…C066`) und die Signatur und bricht sonst ab.
Er wird nur auf Wunsch einmalig mit Administratorrechten eingerichtet. Sunshine/Apollo/SudoVDA (GPL-3.0) dienten höchstens als Leseprobe, Code daraus ist nicht enthalten.

Zur Laufzeit optional (vom Nutzer installiert, nicht mitgeliefert): ViGEmBus (BSD-3-Clause) für virtuelle Gamepads.
Vollständige Lizenzliste: `cargo install cargo-license && cargo license`.

## Zenview-Netz (zenview-link)

- [iroh](https://github.com/n0-computer/iroh) (MIT OR Apache-2.0): QUIC-Verbindungen per Schlüssel, Hole-Punching, Relay-Anbindung.
  Standardmäßig werden die öffentlichen Relay- und Adress-Auskunftsserver von n0 (number 0) genutzt; sie sehen IP-Adressen und die
  Zenview-Netz-Adresse, aber nur verschlüsselte Pakete. Eigener Relay-Server: Einstellung `relay_url`.
- [tokio](https://github.com/tokio-rs/tokio) (MIT), [igd-next](https://github.com/dariusc93/rust-igd) (MIT) für UPnP.
