## Zenview v0.1.13 – Testversion

**Bitte beide PCs auf v0.1.13 bringen.** Das Protokoll ist unverändert (Version 4).

**Behoben / geändert**
- **Tray-Symbol öffnet kein zweites Fenster mehr:** Ist die Oberfläche schon offen (auch minimiert), wird sie nur nach vorn geholt. Dasselbe gilt, wenn du `zenview.exe` ein zweites Mal startest.
- **Akzentfarbe frei wählbar** (Optionen → Aussehen): fertige Farben oder eine beliebige eigene. Die dunklen Flächen nehmen den Farbton an, zu dunkle/zu helle Farben werden automatisch lesbar gemacht. Gilt für die Oberfläche, das Stream-Dashboard, die Start-Animation und die Host-Leiste (Stream-Fenster übernehmen sie beim nächsten Öffnen).
- **Tab „Hosten“ aufgeräumt:** Oben eine Schnellleiste, die beim Scrollen sichtbar bleibt: **＋ Einladung erstellen**, **Einladung kopieren**, **Freunde & Geräte**. Einladung und Freunde & Geräte stehen jetzt direkt unter dem Status, nicht mehr weit unten. Den „Kopieren“-Knopf bei der Zenview-Netz-Adresse gibt es nicht mehr (die Adresse steht in der Einladung).
- Neu: Hilfeartikel zu Farbe und Einladung.
- Der Hinweis im Stream-Dashboard „Treiber ist am Host nicht eingerichtet“ nennt jetzt den richtigen Ort: **am Host unter Optionen → Virtuelle Monitore → „Jetzt einrichten“** (vorher stand dort noch „unter Hosten“).

- **Wichtige Korrektur zu v0.1.11/v0.1.12:** Die Einrichtung der virtuellen Monitore (Treiber) und das Anlegen/Entfernen waren in den veröffentlichten Versionen **nicht mit dem Programm verbunden** – unter Optionen → Einrichtung stand nur die Kamera, „Jetzt einrichten“ fehlte. Das ist ein Fehler von mir (die Verbindung war nicht eingecheckt, die CI hat es nicht bemerkt). Jetzt ist sie drin, und der Windows-Smoke-Test prüft, dass `vdisplay`, `camera`, `audio` und `accent` im Zustand vorhanden sind.
- **Virtuelle Kamera flackerte:** Der Leser der Austauschdatei gab auf, wenn der Schreiber gerade ein Bild schrieb, und zeigte dann kurz „Kein Signal“. Er wartet jetzt geduldig und behält bei einem misslungenen Versuch das letzte vollständige Bild; „Kein Signal“ erscheint nur noch, wenn wirklich kein frisches Bild kommt. Als Test läuft ein Schreiber parallel zum Leser (kein Aufblitzen, keine zerrissenen Bilder). Ob das Flackern auf deinem PC damit weg ist, kann ich nicht sehen – bitte probieren.

**Getestet**
- Farbrechnung in Rust und Web-Oberfläche liefert dieselben Werte (Test), Oberfläche im Browser mit Screenshots geprüft (Farbwechsel, Schnellleiste).
- Fenstersuche für den Tray-Fokus: Erkennungslogik getestet, Kompilieren in der Windows-CI.

**NICHT getestet / bekannt**
- Das Nach-vorn-Holen des Fensters (Windows kann den Fokuswechsel im Einzelfall verweigern; dann blinkt es in der Taskleiste) und das sichtbare Tray-Symbol auf einem echten Desktop.
- Weiterhin ungeprüft auf echter Hardware: 2-Monitor-Streaming, Monitorwechsel, virtuelle Monitore mit Grafikkarte, Geräteauswahl mit echten Geräten. Webcam bleibt experimentell.
- Nicht gebaut: Verbinden vor der Windows-Anmeldung, eigener Audiotreiber, Encoder für AMD/Intel/CPU.
