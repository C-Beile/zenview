## Zenview v0.2.0 – Mac, neue Oberfläche, vieles einfacher

**Bitte alle Computer auf v0.2.0 bringen.** Verbindungen mit 0.1.14 funktionieren noch, aber ohne die neuen Funktionen. Gekoppelte Geräte bleiben gekoppelt.

- **Windows:** `Zenview-windows.zip` (hieß bisher `Zenview-portable.zip`)
- **Mac** (macOS 13+, Apple-Chip und Intel): `Zenview-mac.zip`

### Zenview läuft jetzt auf dem Mac
- **Mac fernsteuern** – von einem Windows-PC oder einem anderen Mac: Bild (Hardware-Encoder des Macs), Ton, Maus, Tastatur, Zwischenablage.
- **Vom Mac aus steuern** – Windows-PCs und Macs, mit demselben Dashboard im Stream.
- Zenview sitzt in der Menüleiste; dort siehst du auch, wer gerade verbunden ist, und kannst sofort trennen oder Eingaben sperren.
- **Erster Start:** Die App ist nicht bei Apple beglaubigt (kostet ein Entwicklerkonto). macOS blockiert das erste Öffnen → *Systemeinstellungen → Datenschutz & Sicherheit → „Dennoch öffnen“*. Zum Fernsteuern brauchst du zwei Erlaubnisse; unter „Dieser Mac“ gibt es dafür zwei Knöpfe. Fragt macOS (ab Version 15), ob Zenview Geräte im lokalen Netzwerk finden darf: erlauben, sonst klappen Suche und Verbindung zu Hause nicht. Nach jedem Update kann macOS diese Erlaubnisse neu verlangen (alten Eintrag mit „–“ löschen, neu erlauben).
- Am Mac nicht dabei: virtuelle Bildschirme, Webcam, Gamepad am Mac als Host.

### Neue Oberfläche
- Drei Bereiche statt fünf Reiter und acht Unterreiter: **Computer**, **Dieser PC / Dieser Mac**, **Einstellungen**. Seltenes steht unter „Erweitert“, die Suche findet Einstellungen und Hilfe.
- **Koppeln ohne Adresse:** Computer im selben Netzwerk erscheinen von selbst, du tippst nur noch die PIN ein. Eigene Geräte brauchen keine zusätzliche Bestätigung mehr; bei anderen Personen fragt Zenview weiterhin nach.
- **Qualität mit einem Klick:** Sparsam, Ausgewogen, Beste – auch im Stream-Dashboard, das dadurch deutlich aufgeräumter ist.

### Neu
- **Zwischenablage** (Text) in beide Richtungen; was Passwortmanager als geheim markieren, bleibt außen vor. Abschaltbar.
- **Automatisch neu verbinden** nach Abbrüchen und wenn sich am Host die Auflösung ändert (bisher endete die Sitzung).
- Einmal zu Hause gekoppelt, klappt es **auch von unterwegs**: Der Host teilt seine Netz-Adresse beim ersten Verbinden mit.
- **Wach halten** (Einstellung), und der Bildschirm des Hosts schläft während einer Verbindung nicht ein.

### Behoben
- Host-Einstellungen wie „Ton übertragen“ oder „Gäste dürfen virtuelle Monitore anlegen“ wirkten erst nach einem Neustart von Zenview – jetzt ab der nächsten Verbindung.
- Seitliches Scrollen lief verkehrt herum; feines Scrollen mit dem Touchpad und langsame Mausbewegungen gingen teilweise verloren.
- Nach dem Abziehen von Kopfhörern blieb der Ton bis zum Neuverbinden stumm.
- War der Host plötzlich weg (WLAN, Strom), blieb das Fenster lange eingefroren; jetzt merkt Zenview es nach sechs Sekunden.
- Sehr große Mauszeiger wurden nicht übertragen. Zwei Computer mit gleichem Namen kamen sich in die Quere.
- Bis zu 4 ms weniger Verzögerung zwischen Aufnahme und Versand (Windows).

### Wie getestet, was offen ist
- **Mac:** In der CI läuft das fertige Programm auf einem echten Mac (macOS 15, Apple-Chip): starten, koppeln, streamen, Host abschießen und selbst neu verbinden, beenden. **Nicht geprüft:** Retina und mehrere Monitore, Intel-Macs, echte Lautsprecher/Mikrofone, das Zusammenspiel Mac ↔ Windows-PC mit NVIDIA-Karte, Cmd-Taste im Immersiv-Modus.
- **Windows:** Der Host wurde innen umgebaut, damit Mac und Windows denselben Kern nutzen. Geprüft sind Bauen, Koppeln und Oberfläche; **Aufnahme mit NVIDIA-Karte kann die CI nicht testen.** Falls etwas schlechter läuft als mit v0.1.14: bitte `zenview.log` schicken, die alte Version funktioniert weiter.
- Weiter nicht möglich: Verbinden vor der Anmeldung, Windows-Hosts ohne NVIDIA-Karte.
