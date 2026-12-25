# Zenview

Eigene Fernsteuerung für deine Computer – wie Parsec, aber privat: **kein Konto, kein Login, kein Abo**.
Ende-zu-Ende-verschlüsselt, niedrige Latenz durch Hardware-Encoding, in Rust geschrieben. Für **Windows** und **macOS**.

## Los geht’s

Von der [Release-Seite](https://github.com/C-Beile/zenview/releases) laden:

- **Windows:** `Zenview-windows.zip` entpacken, `zenview.exe` starten. Keine Installation, keine Adminrechte.
- **Mac** (macOS 13 oder neuer, Apple-Chip und Intel): `Zenview-mac.zip` entpacken, `Zenview.app` nach „Programme“ ziehen.
  Die App ist nicht bei Apple beglaubigt (dafür bräuchte es ein bezahltes Entwicklerkonto). macOS blockiert deshalb das erste Öffnen:
  *Systemeinstellungen → Datenschutz & Sicherheit → „Dennoch öffnen“*.

Dann einmal koppeln:

1. Auf dem Computer, den du steuern willst: **Dieser PC → ＋ Gerät zulassen → Ich selbst**. Es erscheint eine PIN.
2. Auf dem anderen: **Computer** – im selben Netzwerk steht er schon da → **Koppeln** und PIN eingeben. (Sonst „Einladung kopieren“ und dort unter **Hinzufügen** einfügen.)
3. **Verbinden**. Ab jetzt immer nur noch ein Klick, auch von unterwegs.

**Einen Mac fernsteuern:** macOS verlangt zwei Erlaubnisse, die nur du geben kannst; „Dieser Mac“ führt dich mit zwei Knöpfen hin.

Im Stream klappt ein Klick auf die kleine Anzeige oben das Dashboard auf. Kürzel (am Mac Ctrl+⌥ statt Strg+Alt):
`Strg+Alt+D` Dashboard · `F` Vollbild · `I` Immersiv · `M` Maus fangen · `S` Ton · `K` Mikrofon · `V` Kamera · `1…9` Bildschirm · `Q` Trennen.

## Was geht auf welchem System?

| | Windows | macOS |
|---|---|---|
| Andere Computer steuern | ✅ | ✅ |
| Selbst gesteuert werden | ✅ mit NVIDIA-Karte | ✅ |
| Ton hören / übertragen | ✅ | ✅ |
| Mikrofon mitschicken | ✅ | ✅ |
| Mikrofon von Gästen annehmen | mit VB-CABLE | mit BlackHole |
| Zwischenablage (Text) | ✅ | ✅ |
| Mehrere Bildschirme, je ein Fenster | ✅ | ✅ |
| Immersiv (Windows-/Cmd-Taste zum anderen Computer) | ✅ | ✅ |
| Gamepad | ✅ (am Host mit ViGEmBus) | nur mitschicken |
| Virtuelle Bildschirme | ✅ optional, einmalig Admin | – |
| Webcam mitschicken | experimentell (Host Windows 11) | – |

Noch nicht möglich: Verbinden vor der Anmeldung (Sperrbildschirm nach dem Neustart), Windows-Hosts ohne NVIDIA-Karte, Bilder und Dateien in der
Zwischenablage, Ton-/Bildrate über H.264/60–144 fps hinaus (kein HEVC/AV1, kein HDR).

## Wie gut ist das getestet?

Jede Änderung läuft durch eine CI mit Linux, Windows und **echtem macOS**:

- **macOS (Apple-Chip, macOS 15):** das fertige `Zenview.app` wird gestartet, koppelt sich, streamt den Bildschirm in ein Stream-Fenster, verbindet sich nach
  einem Absturz des Hosts selbst neu und beendet sich sauber. Aufnahme, Codieren, Maus, Ton-Mitschnitt und Zwischenablage werden einzeln geprüft.
  Nicht prüfbar dort: Retina-Bildschirme, mehrere Monitore, Intel-Macs, echte Lautsprecher und Mikrofone.
- **Windows:** Bauen, Koppeln, Oberfläche, Anzeigewege, Treiber-Signaturen. Der CI-Rechner hat keine NVIDIA-Karte; Aufnahme und NVENC
  laufen deshalb nur auf echter Hardware.
- **Linux:** Protokoll, Verschlüsselung, Zugriffsregeln und ein kompletter Sitzungsablauf gegen den echten Host-Server (mit Bild-Attrappe).

Es gab kein externes Sicherheits-Audit. Probleme? `zenview.log` hilft (Ort: *Einstellungen → Erweitert → Diagnose*).

## Mehr

- [Technik und Hintergründe](docs/TECHNIK.md): Sicherheit, Zenview-Netz, virtuelle Bildschirme, Kamera, Pläne
- [Vergleich der Einstellungen mit Parsec](docs/SETTINGS.md)

## Selbst bauen

Rust (stable) genügt; unter Windows zusätzlich die MSVC-Buildtools, am Mac die Xcode-Kommandozeilenwerkzeuge.

```bash
cargo build --release -p zenview-app
```

Am Mac macht `scripts/mac-app.sh target/release/zenview` daraus `dist/Zenview.app`. Tests: `cargo test`.

## Lizenz

MIT, siehe `LICENSE`. Drittkomponenten: `THIRD_PARTY.md`. Zenview enthält keinen Code von Parsec, Sunshine oder Moonlight und steht in keiner Verbindung zu Parsec.
