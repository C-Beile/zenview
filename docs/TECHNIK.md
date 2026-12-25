# Technik und Hintergründe

Ergänzung zur [README](../README.md): Einzelheiten, Grenzen und Pläne.

## Virtuelle Monitore

Im Dashboard im Stream (Kapsel oben anklicken → „Monitore“ → **＋ virtuell**) oder in der Oberfläche unter *Dieser PC → Virtuelle Bildschirme* legst du Monitore an, die es am PC nicht gibt:
Auflösung und Bildwiederholrate wählbar (640×480 bis 7680×4320, 24–240 Hz), bis zu 4. Gäste dürfen das nur, wenn der Host es erlaubt (`vdisplay`: **aus**, **fragen** – Standard, Abfrage am Host wie bei Mikrofon/Kamera – oder **erlauben**).

- **Einmalig, optional, mit Administratorrechten:** *Dieser PC → Virtuelle Bildschirme → Einrichten* (Windows-Abfrage). Das installiert den signierten MIT-Treiber „Virtual Display Driver“ aus dem Ordner `vdd\` (Prüfung der Signatur durch Zenview vorher), trägt den Signierer („SignPath Foundation“) als vertrauenswürdigen Herausgeber ein und legt `C:\VirtualDisplayDriver\vdd_settings.xml` an. Rückgängig: „Entfernen“ an derselben Stelle. **Zenview selbst läuft weiterhin ohne Admin**; ohne Einrichtung gibt es nur keine virtuellen Monitore.
- **Grenzen:** Der virtuelle Monitor hängt an der Grafikkarte, die Windows ihm zuweist; für schnelles Streamen muss das die NVIDIA-Karte sein (Windows-Einstellung „Grafik“). Beim Anlegen/Entfernen ordnet Windows die Monitore neu an – Fenster werden dann neu zugeordnet. Der Eventlog der CI-Maschine zeigt Treiberabstürze (ohne GPU), auf Hardware offen.

## Webcam → virtuelle Kamera (experimentell, Windows 11)

Der Gast schickt seine Webcam (JPEG, 540p, ≤ 20 fps, verschlüsselt wie alles andere); der Host zeigt sie als normale Kamera **„Zenview Kamera“** – in Discord, Teams, OBS usw. auswählbar, **solange eine Verbindung besteht** (danach verschwindet sie wieder). Ohne Bild zeigt sie „Kein Signal“.

- **Am Host einmalig einrichten (optional):** *Einstellungen → Erweitert → Zusatzkomponenten*. Das startet `zenview.exe vcam-install` mit **Administratorrechten (Windows-Abfrage)**. Es kopiert `zenview-vcam.dll` nach `C:\Program Files\Zenview`, legt `C:\ProgramData\Zenview` an (für die Bild-Austauschdatei) und trägt die COM-Klasse in `HKLM\Software\Classes\CLSID\{C5D0F2A1-6B3E-4A7D-8C19-2E4F6A8B0D13}` ein – sonst nichts, **kein Treiber**. Rückgängig: dieselbe Karte → „Einrichtung entfernen“ (oder `zenview.exe vcam-uninstall` als Administrator). **Zenview selbst läuft weiterhin komplett ohne Admin**; ohne diese Einrichtung gibt es nur keine Kamera.
- **Warum Windows 11?** Virtuelle Kameras ohne eigenen Treiber gibt es erst seit Windows 11 (`MFCreateVirtualCamera`). Auf Windows 10 am Host bleibt die Kamerakachel des Gastes grau („Host nicht bereit“); alles andere funktioniert wie sonst.
- **Datenschutz:** Die Kamera des Gastes ist aus, bis er sie einschaltet; das Ausschalten gibt das Gerät sofort frei. Der Host kann Kameras mit `allow_camera = aus` generell ablehnen. Das Bild liegt nur in der Austauschdatei `vcam.frame` (RAM-nah, wird nicht gespeichert, keine Aufnahmen).
- **Wenn Windows die Kamera ablehnt:** Der Host meldet dem Gast „Kamera: Windows verweigert …“ (graue Kachel, Hinweis beim Darüberfahren) und im `zenview.log` steht der genaue Fehlercode. Bitte dieses Log schicken – genau diese Stelle ist die ungeklärte.
- **Bekannte Grenzen:** festes Ausgabeformat 1280×720 NV12 (mit schwarzen Balken); nur eine Kamera gleichzeitig (zwei Gäste → das letzte Bild gewinnt); manche Programme zeigen eine virtuelle Kamera erst nach einem Neustart des Programms; Zustandsmeldungen der Kamera stehen im `zenview.log`.

## Audio und Treiber – was geht und was nicht

Host-Ton zum Client braucht **keinen Treiber** (WASAPI-Mitschnitt). Für das **Mikrofon des Gastes** braucht es am Host ein virtuelles Kabel (z. B. VB-CABLE, nicht mitgeliefert). Ein eigener Zenview-Audiotreiber ist **nicht** eingebaut, weil: der quelloffene „Virtual-Audio-Driver“ (MIT) nur im Testsignierungs-Modus läuft (Wasserzeichen, Probleme mit Secure Boot/Anti-Cheat) und keine Schnittstelle zum Einspeisen von Ton hat; ein eigener Treiber unter anderem Namen braucht eine Microsoft-Hardware-Dev-Center-Signatur (Konto + Zertifikat). Das ist ein späterer, kostenpflichtiger Schritt.

## Internet ohne Portfreigabe (Zenview-Netz)

Jeder Host hat eine feste Adresse `zv:<Schlüssel>`. „Einladung kopieren“ liefert Adresse + PIN als Text; wer im eigenen Netzwerk koppelt,
bekommt sie bei der ersten Verbindung automatisch mitgeteilt und erreicht den Host danach auch von unterwegs. Zenview versucht eine direkte Verbindung durch beide Router
(Hole-Punching); klappt das nicht (z. B. CGNAT auf beiden Seiten), läuft der Datenstrom über einen Relay-Server. Der Relay sieht nur
verschlüsselte Pakete, aber IP-Adressen und die `zv:`-Adresse. Standardmäßig werden die öffentlichen Relays von n0 (iroh) genutzt
(kostenlos, ohne Garantie); eigener Relay: Einstellung `relay_url`. Abschaltbar: Einstellung `link_enabled`.
Über einen Relay ist die Latenz höher als direkt. Ohne Internet am Host geht nur Direktverbindung im LAN.

## Sicherheit

- Koppeln: SPAKE2 mit PIN; die PIN gehört zu genau einer Einladung für genau einen Freund, gilt einmalig, läuft ab, 3 Versuche.
- Sitzung: Noise_IK_25519_ChaChaPoly_BLAKE2s mit gegenseitiger Schlüsselprüfung; unbekannte oder gesperrte Schlüssel werden abgelehnt.
- Medien: ChaCha20-Poly1305 pro UDP-Paket, Schlüssel aus dem Handshake abgeleitet, Header authentifiziert.
- Zugriff: Jedes Gerät ist genau einem Freund zugeordnet. Ein fremdes Gerät kommt nicht herein, auch nicht mit der PIN eines anderen.
  Neue Geräte **anderer Personen** (und Verbindungen mit „jedes Mal fragen“) müssen am Host bestätigt werden; ohne Antwort in 90 s gilt „abgelehnt“.
  Für eigene Geräte („Ich selbst“) genügt die PIN, die nur am Host angezeigt wird.
- Geräte-Bindung: Der private Schlüssel wird mit Windows-DPAPI verschlüsselt gespeichert. Kopiert jemand die Konfigurationsdatei auf einen
  anderen PC oder Benutzer, ist sie unbrauchbar. **Grenze:** Schadsoftware, die als dein Benutzer läuft, kann DPAPI ebenfalls nutzen.
- **macOS:** kein DPAPI; der Schlüssel liegt in `~/Library/Application Support/Zenview`, nur für dein Benutzerkonto lesbar (Dateirechte 0600), aber nicht verschlüsselt.
- LAN-Suche: Ein Host antwortet im eigenen Netzwerk auf eine Rundruf-Anfrage (UDP 47988) mit Name, Port und einer Kennung. Das gibt keinen Zugang; der Schlüssel wird beim Verbinden trotzdem geprüft. Abschaltbar: „Im Netzwerk sichtbar“.
- Zwischenablage: nur Text, Ende-zu-Ende verschlüsselt, vom Client nur bei aktivem Stream-Fenster; Einträge, die Passwortmanager als geheim markieren, werden nicht gelesen. Was vor der Verbindung kopiert wurde, wird nicht gesendet. Auf beiden Seiten abschaltbar.
- Oberfläche: lauscht nur auf `127.0.0.1`, mit zufälligem Token, Prüfung des Host-Headers (DNS-Rebinding), ohne CORS.
  Das Token steht in `zenview-data\ui.json` (nur für dein Benutzerkonto lesbar, sofern der Ordner nicht freigegeben ist).
- Während einer Verbindung zeigt der Host immer ein Banner mit „Trennen“. Das Mikrofon des Gastes ist standardmäßig aus und im Stream-Dashboard jederzeit abschaltbar; Die Webcam des Gastes ist standardmäßig aus; sie wird nur gesendet, wenn der Gast sie im Dashboard einschaltet, und nur, wenn der Host die Kamera erlaubt (Einstellung `allow_camera`).
- Nicht geprüft: kein externes Sicherheits-Audit, kein Schutz vor Schadsoftware auf Host oder Client.

## Roadmap: Verbinden am Anmeldebildschirm

Heute startet Zenview, wenn du dich bei Windows anmeldest (Autostart) – davor ist der Host nicht erreichbar. Vor der Anmeldung (Sperrbildschirm, UAC-Abfragen) geht nur mit einem **Windows-Dienst mit Systemrechten**, der einen Hilfsprozess auf dem Anmelde-Desktop startet (Bildaufnahme und Eingabe dort, Wechsel zwischen Anmelde- und Benutzer-Desktop). Das braucht eine einmalige, optionale Installation mit Administratorrechten und lässt sich ohne echten Anmeldebildschirm nicht in der CI prüfen – deshalb ist es **nicht** in dieser Version, sondern eine eigene Etappe.

## Roadmap: jede GPU, auch ohne GPU

Heute encodiert Zenview nur mit **NVENC** (NVIDIA). Ziel: jede Grafikkarte jeder Marke und notfalls die CPU.
Geplant (ungebaut): ein Encoder-Trait mit austauschbaren Backends – (1) NVENC (vorhanden), (2) **Windows-Media-Foundation-H.264-Encoder**: nimmt automatisch Hardware-Encoder von AMD (AMF), Intel (QuickSync) und NVIDIA und fällt auf Microsofts eingebauten Software-Encoder zurück, lizenzsauber und ohne zusätzliche DLLs, (3) optional **OpenH264** (BSD) als reiner CPU-Weg. Aufnahme (Desktop Duplication) und Decoder (Media Foundation) sind bereits herstellerneutral; für den CPU-Weg kommt eine eigene Farbraum-Wandlung (BGRA → NV12) hinzu, mit Texturen auf der GPU, wo möglich. Das kommt in einer späteren Version.
