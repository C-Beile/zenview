## Zenview v0.1.10 – Testversion (Webcam, experimentell)

**Wichtig vorab:** Das Protokoll hat sich geändert (Version 3) – beide PCs auf v0.1.10 bringen. Wie bisher ist **nichts davon auf echter Hardware gesehen**; der Fix für den weißen Bildschirm (v0.1.8) und Ton/Mikrofon/Mehrfachfenster/Dashboard (v0.1.9) sind weiterhin nicht von dir bestätigt.

**Neu: Webcam Client → Host (experimentell, nur Windows 11 am Host)**
- Dashboard-Kachel „Kamera“ und `Strg+Alt+V`; standardmäßig **aus**, Ausschalten gibt die Kamera sofort frei. Host-Einstellung `allow_camera`, Client `camera` / `camera_device`.
- Die Webcam geht als JPEG (540p, ≤ 20 fps, verschlüsselt wie alles andere, eigener Nonce-Bereich) zum Host und erscheint dort – solange eine Verbindung besteht – als Kamera **„Zenview Kamera“** (Discord/Teams/OBS).
- **Einmalige, optionale Einrichtung am Host** („Hosten → Kamera der Gäste → Kamera einrichten“, Windows fragt nach Administratorrechten): kopiert `zenview-vcam.dll` nach `C:\Program Files\Zenview` und trägt eine COM-Klasse in der Registry ein. Kein Treiber. Rückgängig mit „Einrichtung entfernen“. Ohne Einrichtung läuft alles andere unverändert ohne Admin.
- **Was getestet ist (Windows-CI):** JPEG-Wandlung, Austauschdatei, Kamera-Quelle (Aktivierung, Ereignisse, Takt, Bildinhalt, „Kein Signal“), Einrichtung/Registrierung, EXE startet nicht von `mfsensorgroup.dll` abhängig (läuft also auch unter Windows 10, dort ohne Kamera).
- **Was NICHT funktioniert / unbekannt ist:** Auf dem CI-Server lehnt Windows das **Anlegen** der virtuellen Kamera mit „Zugriff verweigert (0x80070005)“ ab (alle vier Anmelde-Varianten; ein nicht registrierter Klassenname gibt dagegen „Klasse nicht registriert“ – die Registrierung wird also gefunden; die DLL ist als LocalService ladbar). Ob ein normales Windows 11 die Kamera akzeptiert, konnte ich nicht prüfen. In diesem Fall zeigt der Host dem Gast eine Meldung, und im `zenview.log` steht der Fehler – **bitte das Log schicken**.
- Nicht gebaut: virtuelle Monitore (brauchen einen Treiber).

**Außerdem:** Dashboard-Kacheln bei 8 Stück gleichmäßig (4×2); Hilfe/README ergänzt.

### Vorherige Version: v0.1.9

### v0.1.9 – Testversion (Ton, Mikrofon, mehrere Fenster, Dashboard, neue Oberfläche)

**Wichtig vorab – was getestet ist und was nicht:** Alles Neue ist nur auf Linux (Logik, Protokoll) und in der Windows-CI (kompiliert, Logik-Tests, Geräteliste) geprüft. **Nichts davon wurde bisher auf echter Hardware gesehen** (Ton, Mikrofon, Fenster, Animation, Dashboard). Der Fix für den weißen Bildschirm aus v0.1.8 ist ebenfalls noch nicht von dir bestätigt. Bitte beide Seiten auf v0.1.9 bringen (das Protokoll hat sich geändert).

**Neu**
- **Mehrere Fenster:** jeder Host-Monitor in einem eigenen Fenster, alle gleichzeitig. „🪟 Alle Bildschirme“ in der Oberfläche, `Strg+Alt+1…9` im Stream (öffnet zusätzlich, ersetzt nicht mehr). Jedes Fenster hat eine eigene verschlüsselte Sitzung; die Host-Leiste ist für alle gemeinsam. Zusatzfenster senden keinen Ton/Mikrofon/Gamepad – das macht das erste Fenster.
- **Start-Animation:** beim Verbinden „blopt“ eine Karte an der Maus auf, wächst auf Fenstergröße, zeigt „Verbinde …“ und blendet aus, sobald das erste Bild da ist (rein kosmetisch).
- **Dashboard im Stream:** oben mittig eine Statuskapsel („● 60 fps · 12 ms“); Maus darauf oder `Strg+Alt+D` klappt ein Panel auf: Bild/Latenz, Ton (mit Pegel), Mikrofon (mit Pegel), Steuern/Zuschauen, Monitore (offen/zu), Vollbild, Trennen.
- **Ton Host → Client** (WASAPI-Mitschnitt des Standard-Ausgabegeräts, 48 kHz Stereo, ohne Treiber, ohne Admin). `Strg+Alt+S` stumm.
- **Mikrofon Client → Host:** standardmäßig **aus**, im Dashboard oder mit `Strg+Alt+K` jederzeit an/aus (aus = Gerät wird sofort freigegeben). Am Host wird es auf ein **virtuelles Audiokabel** ausgegeben. **Das Kabel ist nicht dabei:** installiere z. B. VB-CABLE (einmalig Adminrechte, optional) – Zenview findet es automatisch; in Discord/Teams wählst du dann „CABLE Output“ als Mikrofon. Ohne Kabel zeigt das Dashboard „Host nicht bereit“.
- **Neue Oberfläche:** ruhiger, weicher, freundlicheres Logo, kürzere Texte, „Weiter wo du warst“ (ein Klick verbindet mit dem zuletzt benutzten Host/Fenster-Layout), Hosts nach letzter Nutzung sortiert.

**Bewusst noch nicht eingebaut:** Webcam zum Host und virtuelle Monitore. Beide brauchen Treiber/Windows-11-Funktionen, die ich nicht blind auf deine Rechner loslassen will; sie kommen, sobald ich sie sicher testen kann.

**Grenzen:** Das NVENC-Sitzungslimit deiner Grafikkarte begrenzt gleichzeitige Fenster (neuere Treiber erlauben meist 8). Schließt du das erste Fenster, endet der Ton (Zusatzfenster laufen weiter).

### Vorherige Version: v0.1.8 – Testversion (Etappe 1 + Oberfläche + Zenview-Netz)

**Neu in v0.1.8 (gleicher Inhalt wie v0.1.7, plus):** Hat ein Grafikgerät keinen Video-Prozessor, läuft die Anzeige jetzt trotzdem (CPU-Weg) statt mit „Grafik-Initialisierung fehlgeschlagen“ abzubrechen. Dieser Weg wird in der Windows-CI jetzt wirklich ausgeführt (in v0.1.7 wurde der Test dort übersprungen).

**v0.1.7: weißer Bildschirm behoben, neue Oberfläche, neue Host-Leiste.**
- **Weißer Bildschirm:** Host, Netz und Decoder liefen bereits (60 fps im Titel), aber **jedes** Bild scheiterte beim Zeichnen im Client mit „Falscher Parameter“ (E_INVALIDARG) – gefunden über das Client-Log. Der Client probiert jetzt automatisch drei Anzeigewege (GPU direkt → GPU mit Kopie → CPU-Rückfall) und wechselt bei Fehlern selbst; der genaue Fehler steht im Log und, falls gar nichts geht, in der Fensterleiste. Der CPU-Weg ist unter Linux getestet, die Anzeigewege laufen in der Windows-CI auf D3D11. **Auf echter Hardware noch nicht gesehen – bitte testen.** Im Log steht „Anzeige: Modus … funktioniert“.
- **Monitore:** Unter „Hosten“ siehst du die Bildschirme deines PCs als Karten (plus gestrichelte Platzhalter für virtuelle Monitore – die gibt es **noch nicht**, sie brauchen einen Treiber, Etappe 3). Unter „Verbinden“ zeigt jeder Host seine Bildschirme (nach der ersten Verbindung); Klick auf einen Bildschirm startet genau diesen. Im Stream-Fenster wechselt `Strg+Alt+1…9` den Monitor. **Noch nicht möglich:** mehrere Monitore gleichzeitig in mehreren Fenstern (Etappe 3).
- **Neue Oberfläche:** Seitenleiste, bunter Cartoon-Stil, Startklar-Check mit Fortschrittsbalken, Tastenkombinationen unter „Einstellungen“, Einstellungen nach Themen gruppiert.
- **Neue Leiste am Host:** selbst gezeichnet, verschiebbar, an den Rändern größer/kleiner ziehbar, Text wird sauber gekürzt. Neu: **„Eingaben sperren“** (Gast sieht weiter zu, kann aber nichts mehr bedienen) und **„Trennen“**.
- Dasselbe Gerät kann seine Sitzung ersetzen (nötig für den Monitorwechsel); andere Geräte werden weiterhin abgewiesen, solange jemand verbunden ist.
- **Noch nicht eingebaut** (und in der Oberfläche als „bald“ markiert): Ton, Mikrofon, Webcam, virtuelle Monitore.


**v0.1.6: Absturz beim Verbinden behoben** (Fehler beim Start des NVENC-Encoders: „attempted to zero-initialize type NV_ENC_PRESET_CONFIG“). Gefunden über das Log von v0.1.5. Der Encoder-Start wurde noch nie auf echter Hardware vollständig durchlaufen – es kann der nächste Fehler folgen; bitte `zenview-data\zenview.log` schicken.

**v0.1.5 (Diagnose für „Verbinden geht nicht“):** Scheitert der Aufbau von Bildaufnahme/Encoder am Host, bekommt der Client jetzt den genauen Grund („Host-Fehler: NVENC-Encoder konnte nicht gestartet werden …“) und der Host zeigt ihn unter „Letzte Ereignisse“. Abstürze (Panik oder Windows-Ausnahme) werden in `zenview-data\zenview.log` protokolliert, bei Panik erscheint ein Fenster. Jeder Schritt des Sitzungsaufbaus steht im Log.

**v0.1.4:** Die Versionsnummer unter „Info“ stimmt jetzt (bisher zeigten alle Versionen „0.1.0“ – **beide Seiten bitte v0.1.4 nehmen und unter Info prüfen**). Ist der Standardport 47990 belegt (z. B. durch Sunshine), nimmt Zenview automatisch den nächsten freien. Läuft der Host-Server nicht, steht das rot im Tab „Hosten“, und der Client bekommt eine klare Meldung statt „Host hat nicht geantwortet“.

**v0.1.3:** Genaue Fehlermeldungen beim Koppeln (keine Einladung / abgelaufen / falsche PIN / am Host nicht zugelassen), Bereich „Letzte Ereignisse“ am Host, Einladungen standardmäßig 15 Minuten gültig, Bestätigung am Host 90 s statt 40 s.

**v0.1.2: Zenview-Netz.** Verbindungen über das Internet **ohne Portfreigabe und ohne VPN**, auch hinter CGNAT/DS-Lite:
Jeder Host hat eine Adresse `zv:…` (Tab „Hosten“ → „Internet-Zugang“). Der Freund gibt sie beim Koppeln statt einer IP ein.
Zenview versucht eine direkte Verbindung (Hole-Punching), sonst läuft es über einen Relay (standardmäßig öffentliche n0-Relays; sie sehen nur
verschlüsselte Pakete). **Lokal getestet, aber in echten Netzen noch nie ausprobiert – bitte testen und berichten.**
Außerdem (v0.1.1): automatische Router-Freigabe per UPnP, CGNAT-/Tailscale-Erkennung.

### Starten (ohne Installation, ohne Admin)
1. ZIP entpacken, `zenview.exe` starten (auf **Host** und **Client**).
2. Host: Windows fragt einmal nach der Firewall-Freigabe (TCP+UDP 47990). Tab **Hosten** → Freund einladen → PIN.
3. Client: Tab **Verbinden** → Adresse + PIN → **Koppeln**; am Host **Zulassen**.
4. Client: **Verbinden** beim Host. Tasten im Stream-Fenster: `Strg+Alt+M` Maus fangen, `Strg+Alt+F` Vollbild, `Strg+Alt+Q` trennen.

Host braucht eine NVIDIA-GPU (aktueller Treiber, mind. 531.61). Windows 10/11, Edge oder Chrome für die Oberfläche.
Windows SmartScreen kann warnen, weil die EXE nicht signiert ist („Weitere Informationen“ → „Trotzdem ausführen“).

### Was drin ist
- Oberfläche, Freunde einladen (eigene PIN pro Person), jedes Gerät gehört genau einem Freund, Gerätelimit, Sperren/Entfernen, Freigabe am Host
- Ende-zu-Ende-Verschlüsselung, Schlüssel per Windows-DPAPI an Gerät und Benutzerkonto gebunden
- Mehrere Monitore in mehreren Fenstern, Tastatur/Maus/Gamepad, Dashboard im Stream, Einstellungen
- Ton Host → Client, Mikrofon Client → Host (braucht virtuelles Audiokabel am Host)
- Webcam Client → Host (experimentell, Windows 11, siehe oben)

### Was fehlt
Virtuelle Monitore (brauchen einen Treiber), LAN-Suche. Die Webcam ist noch nicht bestätigt (siehe oben).

### Bitte melden
Fehlermeldungen, `zenview-data\zenview.log` (neben der EXE), GPU-Modelle und die Werte aus der Titelzeile des Stream-Fensters.
