## Zenview v0.1.11 – Testversion (virtuelle Monitore, Monitorwechsel, neues Dashboard)

**Wichtig vorab:** Das Protokoll hat sich geändert (Version 4) – **beide PCs auf v0.1.11 bringen**. Vieles hier ist nur auf Linux und in der Windows-CI (Server ohne GPU und ohne echte Bildschirme) geprüft, **nicht auf echter Hardware**. Bitte melde, was hakt (`zenview-data\zenview.log`).

**Neu**
- **Fließender Monitorwechsel:** Läuft die Maus am Host über die Kante von Monitor 1 auf Monitor 2, übernimmt das passende Fenster automatisch (fehlt es, öffnet es sich). Kein „Festhängen“ mehr.
- **Virtuelle Monitore** (Treiber *Virtual Display Driver*, MIT, signiert von der SignPath Foundation, liegt im ZIP im Ordner `vdd\`): im Dashboard oder in der Oberfläche anlegen/entfernen, Auflösung und Hz wählbar, bis zu 4. Gäste nur nach Host-Einstellung `vdisplay` (aus / fragen / erlauben, Standard „fragen“ mit Abfrage am Host).
  - **Einmalig, optional, Administrator:** *Hosten → Virtuelle Monitore → Einrichten* (installiert den Treiber, trägt „SignPath Foundation“ als vertrauenswürdigen Herausgeber ein). Zenview selbst bleibt ohne Admin. „Entfernen“ macht alles rückgängig.
- **Dashboard im Stream:** Es öffnet sich **per Klick** (nicht mehr beim Darüberfahren), kleineres Logo, **Einstellungen direkt drin**: Lautstärke in Prozent (Regler, Mausrad), FPS, Bitrate, Auflösung („Übernehmen“ startet das Fenster kurz neu), Monitore inkl. virtueller.
- **Lautstärke:** Prozentanzeige; 100 % ist jetzt deutlich leiser als früher (−9 dB, quadratische Kennlinie). Alte Einstellungen werden dadurch automatisch leiser.
- **Tray-Symbol:** Fenster schließen → Zenview läuft im Infobereich der Taskleiste weiter (Klick öffnet, Rechtsklick: „Verbindungen annehmen“ ein/aus, „Beenden“). Abschaltbar unter Optionen → „Start & Tray“.
- **Autostart beim Anmelden** (nur dein Benutzerkonto, ohne Admin, optional ohne Fenster): Optionen → „Mit Windows starten“.
- **Hilfe-Tab mit Suchleiste** (Taste `/`): durchsucht Hilfetexte *und* alle Einstellungen, „Zur Einstellung“ springt dorthin; zusätzlich ein Filter über allen Optionen.
- **Neues Aussehen:** einheitlich „Schwarz mit dunklem Violett als Akzent“, ruhigere Farben in Oberfläche, Dashboard, Animation und Host-Leiste; Oberfläche in Module aufgeteilt und aufgeräumt.

**Nicht in dieser Version: Verbinden vor der Windows-Anmeldung (Sperrbildschirm).** Das geht nur mit einem Windows-Dienst mit Systemrechten (einmalig Admin, optional) und lässt sich ohne echten Anmeldebildschirm nicht testen – steht als eigene Etappe in der Roadmap. Mit „Mit Windows starten“ ist Zenview ab der Anmeldung bereit.

**Was getestet ist**
- Windows-CI: Autostart-Eintrag in der Registry (schreiben, ersetzen, löschen), Tray-Start bricht ohne Desktop-Shell sauber ab. Treiber-Paket (Hash + Signatur), **Einrichten, Anlegen von zwei virtuellen Monitoren, Moduswechsel und Entfernen laufen durch**; Layout-/Entscheidungslogik (Dashboard, Monitorwechsel), Protokoll, Oberfläche, Lautstärkekurve.

**Was NICHT getestet ist / bekannte Probleme (ehrlich)**
- Das **sichtbare Tray-Symbol und sein Menü** auf einem echten Desktop.
- Streamen von **2 Monitoren**, der **Monitorwechsel** (Fokus/Maus-Übergabe) und das **Dashboard-Neustarten** auf echter Hardware.
- **Streamen eines virtuellen Monitors** mit NVIDIA-Karte; ob Windows ihn der NVIDIA-GPU zuweist, hängt von deinen Grafikeinstellungen ab. Im Windows-Eventlog der CI-Maschine standen Abstürze des Treiber-Prozesses (dort gibt es keine GPU) – auf echter Hardware offen.
- **Webcam** (v0.1.10) bleibt experimentell: Windows lehnt das Anlegen der virtuellen Kamera auf dem CI-Server mit „Zugriff verweigert“ ab; auf echtem Windows 11 ungeprüft.
- **Mikrofon zum Host** braucht weiterhin ein virtuelles Kabel (z. B. VB-CABLE, nicht dabei). Ein eigener Zenview-Audiotreiber ist **nicht** enthalten (Begründung in der README).
- Encoder: nur **NVIDIA (NVENC)**. Unterstützung für beliebige GPUs und reine CPU steht in der Roadmap (README), ist aber **nicht** in dieser Version.
- Bestätigung von dir für Ton, Mikrofon, Mehrfachfenster aus v0.1.8–0.1.10 steht noch aus.
