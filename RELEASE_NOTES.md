## Zenview v0.1.14 – Testversion

**Bitte beide PCs auf v0.1.14 bringen.** Das Protokoll ist unverändert (Version 4).

**Neu: Immersiv-Modus** (wie bei Parsec)
- **Maus bleibt gefangen:** Sie kommt aus dem Stream-Fenster nicht mehr heraus. Mehrere Monitor-Fenster funktionieren weiter: Fährst du am Host über die Kante in den nächsten Monitor, übernimmt dessen Fenster die Maus (auch ein noch nicht geöffnetes wird automatisch geöffnet). Verlierst du den Fokus und kommst zurück, wird die Maus automatisch wieder gefangen.
- **Windows-Taste geht an den Host:** Drückst du als Gast die Windows-Taste, öffnet sich das Startmenü am **Host**, nicht an deinem PC. Dasselbe gilt für **Alt+Tab, Alt+Esc, Strg+Esc und Alt+F4**. Dafür läuft ein Tastatur-Hook – nur solange das Stream-Fenster den Fokus hat, Immersiv an ist und du „Steuern“ (nicht „Zusehen“) gewählt hast; ohne Admin-Rechte.
- **Einstellen:** Optionen → Stream → „Tastatur & Maus“ → *Immersiv*, oder im Stream-Dashboard die neue Kachel **Immersiv** (zweite Reihe, neben „Steuern“), oder **Strg+Alt+I**. Auch über `zenview-client settings set immersive an` und `--immersive`.
- **Notausgang:** Strg+Alt+I oder Strg+Alt+M schaltet Immersiv aus und gibt die Maus frei; Strg+Alt+D öffnet das Dashboard (die Maus wird dabei freigegeben und beim Zuklappen wieder gefangen); Strg+Alt+Q trennt.
- **Grenzen (Windows lässt das nicht zu):** Strg+Alt+Entf und Win+L lassen sich nicht an den Host durchreichen.

**Neu: Virtuelle Monitore – Oberfläche überarbeitet** (Optionen → Virtuelle Monitore)
- Jeder angelegte Monitor steht als **eigene Karte** (Nummer, Auflösung, Hz, Windows-Name) in einer Liste – mit **eigenem „Entfernen“-Knopf** (erster Klick macht ihn „scharf“, zweiter entfernt; nichts wird aus Versehen gelöscht). Du kannst jetzt jeden beliebigen Monitor entfernen, nicht mehr nur den letzten. Die übrigen behalten ihre Auflösung.
- Klar getrennt davon: **„Neuen virtuellen Monitor anlegen“** mit Auswahl der Auflösung. **Standard ist jetzt 1920×1080 bei 60 Hz** (auch beim „＋ Virtuell“ im Stream-Dashboard; vorher wurde die Größe des gestreamten Monitors genommen).
- Gäste können weiterhin nur den zuletzt angelegten entfernen (und der Host bestätigt je nach Einstellung).

**Getestet**
- Entscheidungslogik des Immersiv-Tastenfilters (welche Tasten abgefangen werden, auch beim Loslassen in anderer Reihenfolge, Auto-Repeat) in Unit-Tests; Dashboard-Kachel, Einstellung `immersive` und Neuordnung der Auflösungen beim Entfernen eines mittleren Monitors in Tests; alles kompiliert für Windows in der CI; Oberfläche im Browser mit Screenshots geprüft.

**NICHT getestet / bekannt**
- **Der Tastatur-Hook selbst (Windows-Taste → Host) und das Fangen der Maus im Immersiv-Modus konnten hier nicht auf einem echten Desktop ausprobiert werden** (die CI hat keinen Bildschirm und keine Tastatur). Bitte testen: Immersiv an, Windows-Taste drücken – das Startmenü sollte am Host aufgehen. Falls nicht, bitte `zenview.log` schicken (bei Hook-Problemen steht dort „Immersiv: Tastatur-Hook nicht möglich“).
- Das Entfernen eines **mittleren** virtuellen Monitors hängt vom Treiber ab, der nur eine Anzahl kennt; Zenview stellt danach die Auflösungen der übrigen wieder her. Auf einer echten Grafikkarte noch nicht ausprobiert (die CI hat es für „letzten entfernen“ bewiesen).
- Weiterhin ungeprüft auf echter Hardware: Kamera-Flackern (Fix aus 0.1.13), Geräteauswahl mit echten Geräten. Webcam bleibt experimentell.
- Nicht gebaut: Verbinden vor der Windows-Anmeldung, eigener Audiotreiber, Encoder für AMD/Intel/CPU.
