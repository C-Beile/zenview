# Zenview

Eigene Remote-Desktop-/Game-Streaming-Lösung für Windows in Rust: niedrige Latenz,
Hardware-Encoding (NVENC), Ende-zu-Ende-verschlüsselt, **portabel und ohne Administratorrechte**.

## Status: Etappe 1 von 6 – ein Monitor mit Eingabe

> **Wichtig:** Dieser Stand wurde auf Linux entwickelt. Getestet (automatisch) ist nur das
> Protokoll. **Der Windows-Teil (Capture, NVENC, Decode, Rendering, Eingabe) kompiliert
> fehlerfrei für `x86_64-pc-windows-msvc`, wurde aber noch nie auf echter Hardware ausgeführt.**
> Rechne mit Fehlern bei der ersten Inbetriebnahme; Logs mit `RUST_LOG=debug`.

| Funktion | Stand |
|---|---|
| PIN-Koppeln (SPAKE2), nur gekoppelte Geräte (Noise IK), verschlüsselter Steuer- und Videokanal | implementiert, **auf Linux getestet** (13 Tests) |
| Video-Paketierung mit Reed-Solomon-FEC, Verlusterkennung, Keyframe-Anforderung | implementiert, Unit-getestet |
| DXGI-Capture → GPU-Konvertierung → NVENC H.264 (Ultra-Low-Latency) | implementiert, **ungetestet auf Hardware** |
| MF-Hardware-Decoder → D3D11-Darstellung (Letterbox, Tearing/VSync) | implementiert, **ungetestet** |
| Tastatur (Scancodes), Maus absolut + relativ (Spielmodus), Mauszeigerform vom Host | implementiert, **ungetestet** |
| Gamepad (Client liest, Host speist per ViGEm ein) | implementiert, **ungetestet**, braucht ViGEmBus-Treiber am Host (siehe unten) |
| Banner am Host während der Verbindung mit „Trennen“ | implementiert, **ungetestet** |
| Latenz-/FPS-/Bitraten-Anzeige | in der Fenstertitelzeile (Host / Netz≈RTT÷2 / Client getrennt) |
| Ton, Mikrofon, Webcam, mehrere Monitore/Fenster, GUI, Internet-NAT-Traversal | **noch nicht vorhanden** (Etappen 2–6) |

Bekannte Einschränkungen Etappe 1: nur H.264; nur IPv4-Host-Bind; Steuerkanal per TCP
(Internet-Betrieb nur über VPN wie Tailscale); eine Sitzung gleichzeitig; Auflösungswechsel am Host
beendet die Sitzung; Sperrbildschirm/UAC-Dialoge und Fenster mit Administratorrechten sind
ohne Admin-Start des Hosts weder sichtbar noch bedienbar (Windows-Sicherheitsgrenze, UIPI).

## Ohne Admin, portabel

- Keine Installation: `zenview-host.exe` und `zenview-client.exe` laufen aus jedem Ordner (auch USB-Stick).
- Konfiguration/Schlüssel liegen im Ordner `zenview-data` **neben der EXE** (Fallback `%APPDATA%\Zenview`).
- C-Laufzeit ist statisch eingebunden (kein VC++-Redistributable nötig).
- NVENC nutzt die `nvEncodeAPI64.dll` des NVIDIA-Treibers, Decoder/Medien kommen von Windows selbst.
- **Firewall:** Beim ersten Start des Hosts fragt Windows nach einer Freigabe (TCP+UDP 47990). Ohne
  Admin kann das nur jemand mit Adminrechten bestätigen. Das lässt sich nicht umgehen, solange der Host
  eingehende Verbindungen annimmt; der Rendezvous-Modus (Etappe 6) soll nur ausgehende Verbindungen nutzen.
- **Treiber** (virtuelle Monitore, virtuelles Mikrofon, virtuelles Gamepad) kann Windows nur mit Admin installieren.
  Das ist ein einmaliger Schritt am Host-PC, danach läuft Zenview selbst ohne Admin. Details in den Etappen 3–5.

## Einstellungen

Alle Optionen mit Erklärung: `zenview-client settings` bzw. `zenview-host --settings`. Abgleich mit Parsec und Status je Funktion: [docs/SETTINGS.md](docs/SETTINGS.md).

## Bauen

Voraussetzung: Rust (stable) auf Windows 10/11 mit MSVC-Buildtools.

```bash
cargo build --release
```

Ergebnis: `target\release\zenview-host.exe`, `target\release\zenview-client.exe`.
Protokolltests (auch unter Linux): `cargo test -p zenview-proto`.
CI baut außerdem `Zenview-portable.zip` als Artefakt.

## Testanleitung Etappe 1

Host = PC mit NVIDIA-GPU (aktueller Treiber, mind. 531.61), Client = beliebiger Windows-PC im selben Netz.

1. Host: `zenview-host.exe --list-monitors` → Monitore werden aufgelistet.
2. Host: `zenview-host.exe --pair` → zeigt eine 6-stellige PIN; Firewall-Abfrage bestätigen.
3. Client: `zenview-client.exe pair <Host-IP> <PIN>` → „Gekoppelt mit …“. Falsche PIN muss fehlschlagen.
4. Host muss weiterlaufen (oder neu starten: `zenview-host.exe`). Client: `zenview-client.exe connect "<Host-Name>"`
   (optional `--monitor 1 --fps 60 --bitrate 30 --resolution 1080`, Bitrate in Mbit/s; dauerhaft per `zenview-client settings set …`).
5. Prüfen: Bild erscheint; Banner „… ist mit diesem PC verbunden“ am Host; Maus/Tastatur steuern den Host;
   Titelzeile zeigt fps, Mbit/s und Latenzanteile. `Strg+Alt+M` fängt die Maus (Spielmodus),
   `Strg+Alt+F` Vollbild, `Strg+Alt+Q` trennen. „Trennen“ am Host-Banner beendet die Sitzung.
6. Optional Gamepad: ViGEmBus am Host installiert (einmalig, Admin) und Controller am Client.
7. Rückmeldung bitte: Latenzwerte der Titelzeile (Host/Netz/Client), Auflösung, GPU-Modelle, Fehlermeldungen/Logs.

## Sicherheit (Entwurf)

- Koppeln: SPAKE2 mit PIN; PIN nie im Klartext, kein Offline-Raten; Host erlaubt 3 Versuche in 2 Minuten, PIN gilt einmalig.
- Sitzung: Noise_IK_25519_ChaChaPoly_BLAKE2s mit gegenseitiger Schlüsselprüfung; unbekannte Schlüssel werden abgelehnt.
- Medien: ChaCha20-Poly1305 pro UDP-Paket, Schlüssel aus dem Handshake abgeleitet, Header authentifiziert.
- Schwäche in Etappe 1: der private Schlüssel liegt unverschlüsselt in `zenview-data\*.json`.

## Lizenz

MIT, siehe `LICENSE`. Drittkomponenten: `THIRD_PARTY.md`.
