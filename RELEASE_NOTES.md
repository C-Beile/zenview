## Zenview v0.1.12 – Testversion (Korrektur-Version für v0.1.11)

**Bitte beide PCs auf v0.1.12 bringen** (v0.1.11 hatte Fehler in der Oberfläche, siehe unten). Das Protokoll ist unverändert (Version 4).

**Behoben (Fehler in v0.1.11)**
- **„Zulassen“ / „Ablehnen“ / „Trennen“ ließen sich nicht klicken:** Die Hinweisleiste wurde jede Sekunde neu gezeichnet (wegen des Countdowns), dadurch ging der Klick verloren. Außerdem blockierte die Sicherheitsrichtlinie der Oberfläche die eingebauten Klick-Befehle dieser Knöpfe. Jetzt zählt nur noch die Zahl weiter, die Knöpfe bleiben stehen, und alle Knöpfe nutzen erlaubte Handler. Gleiche Ursache: Auswahllisten (z. B. Auflösung beim virtuellen Monitor) klappten beim Aufklappen wieder zu – die ganze Oberfläche zeichnet nur noch neu, wenn sich der Inhalt ändert.
- Tests dafür: die Oberfläche darf keine Inline-Handler enthalten, und die Sicherheitsrichtlinie muss die eigenen Dateien erlauben (zusätzlich im Browser geprüft).

**Neu**
- **Optionen in Unter-Tabs:** Stream · Geräte & Ton · Virtuelle Monitore · Host · Start & Tray · Einrichtung · Tasten. Die Suche oben filtert über alle Tabs.
- **Geräte aussuchen:** Ausgabe (Kopfhörer/Lautsprecher), Mikrofon (Eingabe) und Kamera als Auswahlliste statt Texteingabe; auch das Kabel für das Gast-Mikrofon am Host.
- **Virtuelle Monitore sind jetzt unter Optionen → Virtuelle Monitore** (vorher unten im Tab „Hosten“): „Jetzt einrichten“ (einmalig, Administrator-Abfrage, du siehst vorher genau, was installiert wird), danach Auflösung/Hz wählen, anlegen, entfernen, Gast-Erlaubnis. Die Kamera-Einrichtung steht unter Optionen → Einrichtung.

**Weiterhin NICHT getestet / nicht vorhanden**
- Auf echter Hardware ungeprüft: 2-Monitor-Streaming, Monitorwechsel, Dashboard-Neustart, Streamen eines virtuellen Monitors, sichtbares Tray-Symbol, die Geräteauswahl mit echten Geräten.
- Webcam bleibt experimentell (Windows lehnte das Anlegen auf dem CI-Server mit „Zugriff verweigert“ ab).
- **Nicht gebaut:** Verbinden vor der Windows-Anmeldung (Windows-Dienst nötig), eigener Audiotreiber (Mikrofon braucht VB-CABLE o. ä.), Encoder für AMD/Intel/CPU (nur NVIDIA/NVENC).

### Was seit v0.1.10 neu ist (aus v0.1.11)
Fließender Monitorwechsel, virtuelle Monitore (signierter MIT-Treiber im Ordner `vdd\`), Dashboard mit Einstellungen per Klick, Lautstärke in Prozent und deutlich leiser, Schwarz-Violett-Design, Tray-Symbol, Autostart beim Anmelden, Hilfe mit Suche.
