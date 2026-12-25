# Einstellungen: Abgleich mit Parsec

Ziel: dieselben **Funktionen** anbieten wie Parsec (eigene Namen, eigener Code, eigenes Design).

**Quellenlage (ehrlich):** Parsecs Hilfeseiten lassen sich automatisiert nicht abrufen (Bot-Schutz).
Die Liste unten stammt aus Seitenauszügen einer Websuche und ist **möglicherweise unvollständig**:
[Parsec App für Windows](https://support.parsec.app/hc/en-us/articles/32381199341716-Parsec-App-for-Windows),
[Alle erweiterten Optionen](https://support.parsec.app/hc/en-us/articles/32381443626516-All-Advanced-Configuration-Options),
[Auflösung ändern](https://support.parsec.app/hc/en-us/articles/32361400566804-Changing-the-Resolution-of-the-Video-Stream),
[Mehrere Monitore und virtuelle Displays](https://support.parsec.app/hc/en-us/articles/32381733729044-Multiple-Monitors-and-Virtual-Displays),
[Bitrate](https://support.parsec.app/hc/en-us/articles/32381776828820-Setting-The-Maximum-Bitrate-Of-The-Stream),
[Stream-Qualität und Farben](https://support.parsec.app/hc/en-us/articles/32381785123860-Improve-Stream-Quality-and-Color-Accuracy).
Wenn du eine Parsec-Einstellung vermisst, die hier fehlt, schick sie mir, dann ergänze ich sie.

Legende: ✅ eingebaut und wirksam · 🟡 teilweise · ⏳ geplant (Etappe) · ❌ nicht geplant / technisch nicht möglich ohne Admin

## Client

| Parsec-Funktion | Zenview | Status |
|---|---|---|
| Bandbreitenlimit (Bitrate) | `bitrate_mbps` (1–200), Host-Obergrenze `max_bitrate_mbps` | ✅ |
| Auflösung „Host behalten / Client verwenden“ | `resolution_height` (`native` oder Höhe, Host skaliert, nie hochskalieren) | 🟡 Stream wird skaliert; die Desktop-Auflösung des Hosts ändern ⏳ E3 |
| Bildrate | `fps` (10–144), Host-Obergrenze `max_fps` | ✅ |
| VSync | `vsync` | ✅ |
| Overlay / Statistik | Titelzeile (`show_stats`): fps, Mbit/s, Host-/Netz-/Client-Latenz, verlorene Frames | 🟡 echtes Overlay im Bild ⏳ E6 |
| Vollbild | `fullscreen`, Strg+Alt+F | ✅ |
| Immersive Mode (Maus fangen) | `capture_mouse_on_connect`, Strg+Alt+M | ✅ Mausfang |
| **Immersiv** (Maus gefangen, Windows-Taste/Alt+Tab/Alt+Esc/Strg+Esc/Alt+F4 → Host) | `immersive`, Dashboard-Kachel, Strg+Alt+I | 🟡 Logik getestet, Windows-Taste am echten Desktop noch ungeprüft (Tastatur-Hook, ohne Admin). Nicht möglich: Strg+Alt+Entf, Win+L |
| Detach Mouse | Strg+Alt+M (lösen) | ✅ |
| Zwischenablage teilen | `clipboard` (Client), `allow_clipboard` (Host) | ✅ nur Text; Bilder/Dateien ⏳ |
| Automatisch neu verbinden | `reconnect` | ✅ nach Abbruch bis zu einer Minute, auch bei Auflösungswechsel am Host |
| Qualitätsstufe | `preset` = sparsam / ausgewogen / beste | ✅ setzt Bildrate, Bandbreite, Auflösung |
| Computer im Netzwerk finden | `discoverable` (Host) | ✅ |
| Computer wach halten | `keep_awake` (Host) | ✅ |
| Mac: Cmd wie Strg | `cmd_as_ctrl` | ✅ nur gegenüber Windows-Hosts |
| Monitorauswahl | `monitor` | ✅ ein Monitor; mehrere Fenster ⏳ E3 |
| Decoder wählen (Hardware/Software) | immer Hardware (Media Foundation) | 🟡 Software-Fallback ❌ |
| Renderer | D3D11 | ✅ (nur eine Option) |
| H.265/HEVC | – | ⏳ E6 – braucht HEVC-Decoder von Windows, nicht überall vorhanden |
| 4:4:4-Farbe | – | ❌ Media-Foundation-Decoder kann es nicht |
| Constant FPS | – | ⏳ (derzeit wird nur bei Bildänderung gesendet) |
| Mikrofonauswahl | – | ⏳ E4 |
| Tastenkürzel anpassen | fest (Strg+Alt+M/F/Q) | ⏳ E6 |
| Gamepad-Einstellungen (Zuordnung, Vibration) | Gamepads 1–4 automatisch, ohne Vibration | 🟡 ⏳ E6 |
| Cmd/Strg tauschen (macOS) | – | ❌ nur Windows |

## Host

| Parsec-Funktion | Zenview | Status |
|---|---|---|
| Hosting an/aus | `hosting_enabled` | ✅ |
| Client-Port | `port` | ✅ (Client-seitig wird ein freier UDP-Port gewählt) |
| Gäste annehmen / rauswerfen | nur gekoppelte Geräte; „Trennen“ im Host-Banner; Bestätigungsdialog bei neuer Verbindung ⏳ E6 | 🟡 |
| Nur zuschauen (Eingaben sperren) | `allow_input`, `allow_gamepad` | ✅ |
| Fehlerkorrektur | `fec_percent` | ✅ (bei Parsec nicht einstellbar) |
| Virtuelle Displays | `vdisplay` (aus / fragen / erlauben), Dashboard und Oberfläche | 🟡 eingebaut (v0.1.11), Treiber „Virtual Display Driver“ (MIT, signiert), einmalig optional Admin; **auf echter GPU ungetestet** |
| Echo-Auswahl (App vom Ton ausnehmen) | – | ⏳ E2 |
| Mehrere gleichzeitige Gäste | eine Sitzung | ❌ vorerst |
| Dienst/Autostart | – | ⏳ E6 (Autostart ohne Admin über den Benutzer-Autostart) |

## Netzwerk, Konto, erweiterte Optionen

| Parsec | Zenview | Status |
|---|---|---|
| Netzwerk-Einstellungen, NAT-Traversal | LAN/VPN (z. B. Tailscale) | ⏳ E6 |
| Konto / Teams | kein Konto; Koppeln per PIN | ❌ bewusst |
| Erweiterte Optionen in `config.txt` | JSON-Dateien im Ordner `zenview-data`; Änderungen per Befehl | ✅ |

## Bedienung

```bash
zenview-client settings                       # alle Einstellungen mit Erklärung
zenview-client settings set bitrate_mbps 50
zenview-client settings set resolution_height 1080
zenview-client settings reset
zenview-client connect "<Host>" --fps 120 --resolution 720   # einmalig überschreiben

zenview-host --settings
zenview-host --set max_bitrate_mbps 50
zenview-host --set allow_input aus            # nur zuschauen
```
Ungültige Werte werden mit einer Fehlermeldung abgelehnt; die Bereiche stehen in der Ausgabe.

## App-Verhalten (v0.1.11)

| Einstellung | Wirkung | Stand |
|---|---|---|
| `tray` | Symbol im Infobereich; Zenview läuft nach dem Schließen des Fensters dort weiter | ✅ (Symbol auf echtem Desktop ungetestet) |
| `autostart` | Start beim Anmelden (HKCU, ohne Admin) | ✅ Registry-Logik CI-getestet |
| `start_hidden` | beim Autostart kein Fenster, nur Tray | ✅ |
| Start vor der Anmeldung | Windows-Dienst nötig | ⏳ geplant, nicht gebaut |
