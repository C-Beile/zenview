## Zenview v0.1.8 – Testversion (Etappe 1 + Oberfläche + Zenview-Netz)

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
- Ein Monitor, Tastatur/Maus/Gamepad, Einstellungen

### Was fehlt
Ton, Mikrofon, Webcam, mehrere/virtuelle Monitore, LAN-Suche.

### Bitte melden
Fehlermeldungen, `zenview-data\zenview.log` (neben der EXE), GPU-Modelle und die Werte aus der Titelzeile des Stream-Fensters.
