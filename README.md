# Zenview

Eigene Remote-Desktop-/Game-Streaming-Lösung für Windows in Rust: niedrige Latenz,
Hardware-Encoding (NVENC), Ende-zu-Ende-verschlüsselt, **portabel und ohne Administratorrechte**.

## Status: Etappen 1, 2, 3 (teilweise), 4 (teilweise) + Oberfläche + Freundesverwaltung

> **Wichtig:** Dieser Stand wurde auf Linux entwickelt. Automatisch getestet sind Protokoll,
> Zugriffsregeln und die Oberfläche (Linux) sowie Koppeln/Oberfläche/Host-Freigabe auf einem
> Windows-CI-Runner (ohne GPU, ohne Bildschirm). **Capture, NVENC, Decoder, Rendering, Eingabe und
> Gamepad kompilieren für Windows, wurden aber noch nie auf echter Hardware ausgeführt.**
> Rechne mit Fehlern bei der ersten Inbetriebnahme; Logs liegen in `zenview-data\zenview.log`.

| Funktion | Stand |
|---|---|
| **Oberfläche** (`zenview.exe`): Hosts verbinden/koppeln, Freunde einladen, Geräte verwalten, Einstellungen | implementiert; Oberfläche **im Browser getestet**, E2E-Test der API; Windows-Smoke-Test in CI |
| **Mehrere Freunde, jeder nur mit seinen eigenen Geräten**: Einladung pro Person (eigene PIN), Gerät gehört genau einem Freund, Gerätelimit, Sperren/Entfernen/Kick, Freigabe neuer Geräte am Host, Rechte pro Freund | implementiert, **getestet** (Linux) |
| Schlüssel an Gerät und Benutzerkonto gebunden (Windows-DPAPI) | implementiert; CI prüft, dass es greift; Schutz gilt nicht gegen Schadsoftware im selben Konto |
| PIN-Koppeln (SPAKE2), nur gekoppelte Geräte (Noise IK), verschlüsselter Steuer- und Videokanal | implementiert, **auf Linux getestet** |
| Video-Paketierung mit Reed-Solomon-FEC, Verlusterkennung, Keyframe-Anforderung | implementiert, Unit-getestet |
| DXGI-Capture → GPU-Konvertierung → NVENC H.264 (Ultra-Low-Latency) | implementiert, **ungetestet auf Hardware** |
| MF-Hardware-Decoder → D3D11-Darstellung (Letterbox, Tearing/VSync) | implementiert, **ungetestet** |
| Tastatur (Scancodes), Maus absolut + relativ (Spielmodus), Mauszeigerform vom Host | implementiert, **ungetestet** |
| Gamepad (Client liest, Host speist per ViGEm ein) | implementiert, **ungetestet**, braucht ViGEmBus-Treiber am Host (siehe unten) |
| Banner am Host während der Verbindung mit „Trennen“ | implementiert, **ungetestet** |
| Latenz-/FPS-/Bitraten-Anzeige | in der Fenstertitelzeile (Host / Netz≈RTT÷2 / Client getrennt) |
| Internet-Zugang: automatische Router-Freigabe (UPnP), CGNAT-/Tailscale-Erkennung, passende Adresse für Freunde | implementiert, Berechnung getestet, **an echten Routern ungetestet**; hinter CGNAT hilft nur ein VPN (Tailscale) |
| **Zenview-Netz**: Verbindung über das Internet ohne Portfreigabe, auch hinter CGNAT (QUIC, Hole-Punching, Relay-Fallback, Adresse `zv:…`) | implementiert; **lokal getestet** (Koppeln, Sitzung, UDP-Datagramme über die Brücke); **echtes Hole-Punching/Relay in realen Netzen ungetestet** |
| **Mehrere Fenster**: jeder Host-Monitor in einem eigenen Fenster (Dashboard „Alle Monitore“, `Strg+Alt+1…9`), eigene Sitzung je Fenster, Start-Animation | implementiert, **Protokoll/Zugriffsregeln getestet** (Linux); Fenster, Animation, Mehrfach-Streaming **ungetestet auf Hardware** |
| **Dashboard im Stream** (Statuskapsel oben im Fenster, klappt zum Panel auf: Bild/Latenz, Ton, Mikro, Steuern/Zuschauen, Monitore, Vollbild, Trennen) | implementiert, Layout-Logik getestet (Windows-CI); **Aussehen ungetestet** |
| **Ton Host → Client** (WASAPI-Mitschnitt, 48 kHz Stereo, Jitter-Buffer) | implementiert; Format-Wandlung/Puffer **Unit-getestet**; echtes Audio **ungetestet auf Hardware** |
| **Mikrofon Client → Host** (standardmäßig aus, jederzeit abschaltbar; Ausgabe auf ein virtuelles Audiokabel am Host) | implementiert, **ungetestet**; braucht am Host ein virtuelles Audiokabel (z. B. VB-CABLE, **nicht** mitgeliefert) |
| **Webcam Client → Host** als virtuelle Kamera „Zenview Kamera“ (standardmäßig aus, `Strg+Alt+V`, Kamera-LED geht beim Ausschalten sofort aus) | **experimentell, nur Windows 11**: JPEG-Wandlung, Übertragung, Zusammensetzen, Austauschdatei und die Kamera-Quelle (DLL, getrieben wie vom Frame Server, 30 fps, Inhalt, „Kein Signal“) sind **in der Windows-CI getestet**. **Nicht gelungen:** auf dem CI-Server (Windows Server 2025) lehnt Windows das Anlegen der virtuellen Kamera mit „Zugriff verweigert“ ab, obwohl die COM-Klasse gefunden und die DLL von LocalService geladen werden kann – ob ein echtes Windows 11 sie annimmt, ist **offen**. Aufnahme der echten Webcam und Sichtbarkeit in Discord/Teams/OBS sind **ungetestet** |
| **Fließender Monitorwechsel**: Maus über die Kante von Monitor 1 zu Monitor 2 – das passende Fenster übernimmt automatisch (öffnet sich bei Bedarf) | implementiert, Entscheidungslogik **Unit-getestet**; echtes 2-Monitor-Streaming und Fokuswechsel **ungetestet auf Hardware** |
| **Virtuelle Monitore** (Treiber „Virtual Display Driver“, MIT, signiert; Auflösung/Hz frei wählbar, bis 4; auch ohne echten Bildschirm) | Einrichtung, Anlegen von zwei Monitoren, Moduswechsel und Entfernen laufen in der Windows-CI **wirklich durch** (Server ohne GPU); der Eventlog dort meldet allerdings Abstürze des Treiber-Prozesses. **Streamen eines virtuellen Monitors mit NVIDIA-Karte ungetestet** |
| **Dashboard mit Einstellungen** (Lautstärke in %, FPS, Bitrate, Auflösung, virtuelle Monitore – per Klick, nicht per Hover) | implementiert, Layout **getestet**; Aussehen/Bedienung **ungetestet** |
| **Tray-Symbol** (Infobereich): Fenster schließen → Zenview läuft weiter; Klick öffnet, Rechtsklick: „Verbindungen annehmen“ / „Beenden“ | implementiert (Symbol, Menü, Neuanlage nach Explorer-Neustart); Registry-/Start-Logik in Windows-CI getestet, **das sichtbare Symbol auf echtem Desktop ungetestet** |
| **Autostart beim Anmelden** (nur dein Benutzer, ohne Admin; optional ohne Fenster) | implementiert; Registry-Eintrag schreiben/ersetzen/löschen in Windows-CI **getestet** |
| **Optionen in Unter-Tabs** (Stream, Geräte & Ton, Virtuelle Monitore, Host, Start & Tray, Einrichtung, Tasten) mit Geräteauswahl für Ausgabe, Mikrofon und Kamera | implementiert, im Browser geprüft; die Geräteliste selbst nur auf Windows-Hardware sinnvoll **ungetestet** |
| **Akzentfarbe frei wählbar** (Optionen → Aussehen), Tray holt ein offenes Fenster nach vorn | implementiert, Farbrechnung getestet; Fensterwechsel auf echtem Desktop **ungetestet** |
| **Hilfe mit Suche** (Tab „Hilfe“, Taste `/`) und Einstellungs-Filter | implementiert, im Browser geprüft |
| **Verbinden vor der Windows-Anmeldung (Sperrbildschirm)** | **noch nicht vorhanden** – braucht einen Windows-Dienst (einmalig Admin, optional); siehe Roadmap |
| LAN-Suche | noch nicht vorhanden |

Bekannte Einschränkungen: nur H.264; nur IPv4-Host-Bind; Steuerkanal per TCP
(Internet-Betrieb nur über Portweiterleitung oder VPN wie Tailscale); ein Gerät gleichzeitig (mit mehreren Fenstern); Ton/Mikrofon nur im Hauptfenster (dem ersten); NVENC-Sitzungslimit der Grafikkarte begrenzt die Zahl gleichzeitiger Fenster; Auflösungswechsel am Host
beendet die Sitzung; Sperrbildschirm/UAC-Dialoge und Fenster mit Administratorrechten sind
ohne Admin-Start des Hosts weder sichtbar noch bedienbar (Windows-Sicherheitsgrenze, UIPI);
die Oberfläche braucht Microsoft Edge oder Chrome (sonst öffnet sie sich im Standardbrowser).

## Virtuelle Monitore

Im Dashboard im Stream (Kapsel oben anklicken → „Monitore“ → **＋ virtuell**) oder in der Oberfläche unter *Optionen → Virtuelle Monitore* legst du Monitore an, die es am PC nicht gibt:
Auflösung und Bildwiederholrate wählbar (640×480 bis 7680×4320, 24–240 Hz), bis zu 4. Gäste dürfen das nur, wenn der Host es erlaubt (`vdisplay`: **aus**, **fragen** – Standard, Abfrage am Host wie bei Mikrofon/Kamera – oder **erlauben**).

- **Einmalig, optional, mit Administratorrechten:** *Optionen → Virtuelle Monitore → Jetzt einrichten* (Windows-Abfrage). Das installiert den signierten MIT-Treiber „Virtual Display Driver“ aus dem Ordner `vdd\` (Prüfung der Signatur durch Zenview vorher), trägt den Signierer („SignPath Foundation“) als vertrauenswürdigen Herausgeber ein und legt `C:\VirtualDisplayDriver\vdd_settings.xml` an. Rückgängig: „Entfernen“ an derselben Stelle. **Zenview selbst läuft weiterhin ohne Admin**; ohne Einrichtung gibt es nur keine virtuellen Monitore.
- **Grenzen:** Der virtuelle Monitor hängt an der Grafikkarte, die Windows ihm zuweist; für schnelles Streamen muss das die NVIDIA-Karte sein (Windows-Einstellung „Grafik“). Beim Anlegen/Entfernen ordnet Windows die Monitore neu an – Fenster werden dann neu zugeordnet. Der Eventlog der CI-Maschine zeigt Treiberabstürze (ohne GPU), auf Hardware offen.

## Fließender Monitorwechsel

Streamt ein Fenster Monitor 1 und die Maus läuft am Host über die Kante auf Monitor 2, gibt das Fenster die Eingabe an das Fenster von Monitor 2 ab; es gibt keinen Haken mehr im „gefangenen“ Fenster. Fehlt das Fenster, öffnet Zenview es (mit Wartezeit, damit nichts flackert).

## Lautstärke

Die Lautstärke wird in **Prozent** angezeigt. Der Wert 100 % entspricht dem, was vorher etwa 30 % waren (−9 dB), der Regler ist quadratisch (feine Schritte im leisen Bereich). Gespeicherte alte Einstellungen werden dadurch automatisch leiser.

## Roadmap: Verbinden am Anmeldebildschirm

Heute startet Zenview, wenn du dich bei Windows anmeldest (Autostart) – davor ist der Host nicht erreichbar. Vor der Anmeldung (Sperrbildschirm, UAC-Abfragen) geht nur mit einem **Windows-Dienst mit Systemrechten**, der einen Hilfsprozess auf dem Anmelde-Desktop startet (Bildaufnahme und Eingabe dort, Wechsel zwischen Anmelde- und Benutzer-Desktop). Das braucht eine einmalige, optionale Installation mit Administratorrechten und lässt sich ohne echten Anmeldebildschirm nicht in der CI prüfen – deshalb ist es **nicht** in dieser Version, sondern eine eigene Etappe.

## Roadmap: jede GPU, auch ohne GPU

Heute encodiert Zenview nur mit **NVENC** (NVIDIA). Ziel: jede Grafikkarte jeder Marke und notfalls die CPU.
Geplant (ungebaut): ein Encoder-Trait mit austauschbaren Backends – (1) NVENC (vorhanden), (2) **Windows-Media-Foundation-H.264-Encoder**: nimmt automatisch Hardware-Encoder von AMD (AMF), Intel (QuickSync) und NVIDIA und fällt auf Microsofts eingebauten Software-Encoder zurück, lizenzsauber und ohne zusätzliche DLLs, (3) optional **OpenH264** (BSD) als reiner CPU-Weg. Aufnahme (Desktop Duplication) und Decoder (Media Foundation) sind bereits herstellerneutral; für den CPU-Weg kommt eine eigene Farbraum-Wandlung (BGRA → NV12) hinzu, mit Texturen auf der GPU, wo möglich. Das kommt in einer späteren Version.

## Audio und Treiber – was geht und was nicht

Host-Ton zum Client braucht **keinen Treiber** (WASAPI-Mitschnitt). Für das **Mikrofon des Gastes** braucht es am Host ein virtuelles Kabel (z. B. VB-CABLE, nicht mitgeliefert). Ein eigener Zenview-Audiotreiber ist **nicht** eingebaut, weil: der quelloffene „Virtual-Audio-Driver“ (MIT) nur im Testsignierungs-Modus läuft (Wasserzeichen, Probleme mit Secure Boot/Anti-Cheat) und keine Schnittstelle zum Einspeisen von Ton hat; ein eigener Treiber unter anderem Namen braucht eine Microsoft-Hardware-Dev-Center-Signatur (Konto + Zertifikat). Das ist ein späterer, kostenpflichtiger Schritt.

## Internet ohne Portfreigabe (Zenview-Netz)

Jeder Host hat eine feste Adresse `zv:<Schlüssel>` (Tab „Hosten“ → „Internet-Zugang“, mit Kopieren-Knopf; „Einladung kopieren“ liefert Adresse + PIN als Text).
Der Freund gibt sie statt einer IP in „Verbinden → Neuen Host koppeln“ ein. Zenview versucht eine direkte Verbindung durch beide Router
(Hole-Punching); klappt das nicht (z. B. CGNAT auf beiden Seiten), läuft der Datenstrom über einen Relay-Server. Der Relay sieht nur
verschlüsselte Pakete, aber IP-Adressen und die `zv:`-Adresse. Standardmäßig werden die öffentlichen Relays von n0 (iroh) genutzt
(kostenlos, ohne Garantie); eigener Relay: Einstellung `relay_url`. Abschaltbar: Einstellung `link_enabled`.
Über einen Relay ist die Latenz höher als direkt. Ohne Internet am Host geht nur Direktverbindung im LAN.

## So funktioniert es mit mehreren Freunden

1. Du startest `zenview.exe`. Es öffnet sich die Oberfläche, **Hosten** läuft im Hintergrund (Fenster schließen beendet es nicht;
   erneutes Starten öffnet das Fenster wieder; „Beenden“ in „Info“ beendet alles).
2. Tab **Hosten** → Namen des Freundes eingeben → **Einladung erstellen**: eine PIN, nur für diese Person, 2–15 Minuten, 3 Versuche.
3. Der Freund startet `zenview.exe`, Tab **Verbinden** → Adresse + PIN → **Koppeln**. Du bestätigst das neue Gerät am Host.
4. Danach hat der Freund *dieses eine Gerät* dauerhaft freigeschaltet. Ein anderes Gerät braucht eine neue Einladung. Pro Freund
   ist die Gerätezahl begrenzt (Standard 2); ein Gerät gehört genau einem Freund.
5. Pro Freund einstellbar: Tastatur/Maus, Gamepad, „jedes Mal fragen“, Sperren; pro Gerät: Sperren/Entfernen. Gesperrte oder
   entfernte Geräte werden sofort getrennt. Es ist immer nur eine Sitzung gleichzeitig aktiv.

## Ohne Admin, portabel

- Keine Installation: `zenview.exe` (Oberfläche + Host + Client; `zenview-host.exe`/`zenview-client.exe` sind die Konsolenvarianten) laufen aus jedem Ordner (auch USB-Stick).
- Konfiguration/Schlüssel liegen im Ordner `zenview-data` **neben der EXE** (Fallback `%APPDATA%\Zenview`).
- C-Laufzeit ist statisch eingebunden (kein VC++-Redistributable nötig).
- NVENC nutzt die `nvEncodeAPI64.dll` des NVIDIA-Treibers, Decoder/Medien kommen von Windows selbst.
- **Firewall:** Beim ersten Start des Hosts fragt Windows nach einer Freigabe (TCP+UDP 47990). Ohne
  Admin kann das nur jemand mit Adminrechten bestätigen. Das lässt sich nicht umgehen, solange der Host
  eingehende Verbindungen annimmt; der Rendezvous-Modus (Etappe 6) soll nur ausgehende Verbindungen nutzen.
- **Treiber** (virtuelle Monitore, virtuelles Mikrofon, virtuelles Gamepad) kann Windows nur mit Admin installieren.
  Das ist ein einmaliger Schritt am Host-PC, danach läuft Zenview selbst ohne Admin.

## Einstellungen

Alle Optionen mit Erklärung: `zenview-client settings` bzw. `zenview-host --settings`. Abgleich mit Parsec und Status je Funktion: [docs/SETTINGS.md](docs/SETTINGS.md).

## Bauen

Voraussetzung: Rust (stable) auf Windows 10/11 mit MSVC-Buildtools.

```bash
cargo build --release
```

Ergebnis: `target\release\zenview.exe` (empfohlen), `zenview-host.exe`, `zenview-client.exe`.
Tests (auch unter Linux): `cargo test -p zenview-proto -p zenview-ui -p zenview-link`.
CI baut außerdem `Zenview-portable.zip` als Artefakt.

## Testanleitung (Etappe 1)

Host = PC mit NVIDIA-GPU (aktueller Treiber, mind. 531.61), Client = beliebiger Windows-PC im selben Netz.
Beide Seiten brauchen nur `zenview.exe` aus der ZIP (CI-Artefakt `Zenview-portable`).

1. **Host:** `zenview.exe` starten. Windows fragt einmal nach der Firewall-Freigabe (TCP+UDP 47990).
   Tab **Hosten**: Adresse wird angezeigt. Einen Freund einladen → PIN.
2. **Client:** `zenview.exe` starten → **Verbinden** → Adresse + PIN → **Koppeln**. Am Host in der gelben Leiste **Zulassen**.
3. **Client:** beim Host auf **Verbinden** klicken → Stream-Fenster öffnet sich.
4. Prüfen: Bild erscheint; Banner „… ist mit diesem PC verbunden“ am Host; Maus/Tastatur steuern den Host;
   Titelzeile zeigt fps, Mbit/s und Latenzanteile. `Strg+Alt+M` fängt die Maus (Spielmodus), `Strg+Alt+I` schaltet **Immersiv** ein (Windows-Taste, Alt+Tab usw. gehen an den Host),
   `Strg+Alt+F` Vollbild, `Strg+Alt+D` Dashboard (oder Kapsel anklicken), `Strg+Alt+S` Ton stumm, `Strg+Alt+K` Mikrofon, `Strg+Alt+1…9` weiteren Monitor öffnen, `Strg+Alt+Q` trennen. „Trennen“ im Banner oder in der Oberfläche beendet die Sitzung.
5. Sicherheit prüfen: ein zweites Gerät ohne Einladung darf nicht verbinden; „Sperren“ wirft das Gerät sofort raus.
6. Optional Gamepad: ViGEmBus am Host installiert (einmalig, Admin) und Controller am Client.
7. Rückmeldung bitte: Latenzwerte der Titelzeile (Host/Netz/Client), Auflösung, GPU-Modelle, Fehlermeldungen
   und `zenview-data\zenview.log`.

Konsolenvarianten (ohne Oberfläche): `zenview-host.exe --pair <Freund>`, `zenview-client.exe pair <IP> <PIN>`, `zenview-client.exe connect "<Host>"`.

## Webcam → virtuelle Kamera (experimentell, Windows 11)

Der Gast schickt seine Webcam (JPEG, 540p, ≤ 20 fps, verschlüsselt wie alles andere); der Host zeigt sie als normale Kamera **„Zenview Kamera“** – in Discord, Teams, OBS usw. auswählbar, **solange eine Verbindung besteht** (danach verschwindet sie wieder). Ohne Bild zeigt sie „Kein Signal“.

- **Am Host einmalig einrichten (optional):** *Optionen → Einrichtung → Virtuelle Kamera → Einrichten*. Das startet `zenview.exe vcam-install` mit **Administratorrechten (Windows-Abfrage)**. Es kopiert `zenview-vcam.dll` nach `C:\Program Files\Zenview`, legt `C:\ProgramData\Zenview` an (für die Bild-Austauschdatei) und trägt die COM-Klasse in `HKLM\Software\Classes\CLSID\{C5D0F2A1-6B3E-4A7D-8C19-2E4F6A8B0D13}` ein – sonst nichts, **kein Treiber**. Rückgängig: dieselbe Karte → „Einrichtung entfernen“ (oder `zenview.exe vcam-uninstall` als Administrator). **Zenview selbst läuft weiterhin komplett ohne Admin**; ohne diese Einrichtung gibt es nur keine Kamera.
- **Warum Windows 11?** Virtuelle Kameras ohne eigenen Treiber gibt es erst seit Windows 11 (`MFCreateVirtualCamera`). Auf Windows 10 am Host bleibt die Kamerakachel des Gastes grau („Host nicht bereit“); alles andere funktioniert wie sonst.
- **Datenschutz:** Die Kamera des Gastes ist aus, bis er sie einschaltet; das Ausschalten gibt das Gerät sofort frei. Der Host kann Kameras mit `allow_camera = aus` generell ablehnen. Das Bild liegt nur in der Austauschdatei `vcam.frame` (RAM-nah, wird nicht gespeichert, keine Aufnahmen).
- **Wenn Windows die Kamera ablehnt:** Der Host meldet dem Gast „Kamera: Windows verweigert …“ (graue Kachel, Hinweis beim Darüberfahren) und im `zenview.log` steht der genaue Fehlercode. Bitte dieses Log schicken – genau diese Stelle ist die ungeklärte.
- **Bekannte Grenzen:** festes Ausgabeformat 1280×720 NV12 (mit schwarzen Balken); nur eine Kamera gleichzeitig (zwei Gäste → das letzte Bild gewinnt); manche Programme zeigen eine virtuelle Kamera erst nach einem Neustart des Programms; Zustandsmeldungen der Kamera stehen im `zenview.log`.

## Sicherheit

- Koppeln: SPAKE2 mit PIN; die PIN gehört zu genau einer Einladung für genau einen Freund, gilt einmalig, läuft ab, 3 Versuche.
- Sitzung: Noise_IK_25519_ChaChaPoly_BLAKE2s mit gegenseitiger Schlüsselprüfung; unbekannte oder gesperrte Schlüssel werden abgelehnt.
- Medien: ChaCha20-Poly1305 pro UDP-Paket, Schlüssel aus dem Handshake abgeleitet, Header authentifiziert.
- Zugriff: Jedes Gerät ist genau einem Freund zugeordnet. Ein fremdes Gerät kommt nicht herein, auch nicht mit der PIN eines anderen.
  Neue Geräte (und Verbindungen von Freunden mit „jedes Mal fragen“) müssen am Host bestätigt werden; ohne Antwort in 90 s gilt „abgelehnt“.
- Geräte-Bindung: Der private Schlüssel wird mit Windows-DPAPI verschlüsselt gespeichert. Kopiert jemand die Konfigurationsdatei auf einen
  anderen PC oder Benutzer, ist sie unbrauchbar. **Grenze:** Schadsoftware, die als dein Benutzer läuft, kann DPAPI ebenfalls nutzen.
- Oberfläche: lauscht nur auf `127.0.0.1`, mit zufälligem Token, Prüfung des Host-Headers (DNS-Rebinding), ohne CORS.
  Das Token steht in `zenview-data\ui.json` (nur für dein Benutzerkonto lesbar, sofern der Ordner nicht freigegeben ist).
- Während einer Verbindung zeigt der Host immer ein Banner mit „Trennen“. Das Mikrofon des Gastes ist standardmäßig aus und im Stream-Dashboard jederzeit abschaltbar; Die Webcam des Gastes ist standardmäßig aus; sie wird nur gesendet, wenn der Gast sie im Dashboard einschaltet, und nur, wenn der Host die Kamera erlaubt (Einstellung `allow_camera`).
- Nicht geprüft: kein externes Sicherheits-Audit, kein Schutz vor Schadsoftware auf Host oder Client.

## Lizenz

MIT, siehe `LICENSE`. Drittkomponenten: `THIRD_PARTY.md`.
