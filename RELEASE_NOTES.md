## Zenview v0.1.1 – Testversion (Etappe 1 + Oberfläche + Internet-Zugang)

**Neu in v0.1.1:** Tab „Hosten“ hat jetzt „Internet-Zugang“: Zenview versucht den Port automatisch im Router freizugeben (UPnP), erkennt CGNAT/DS-Lite (dann hilft nur Tailscale), erkennt Tailscale und zeigt für jede Situation die richtige Adresse für den Freund an. **Ungetestet an echten Routern.**


**Das ist eine frühe Testversion. Die Bildübertragung wurde noch nie auf echter Hardware ausgeführt.**
Capture, NVENC-Encoding, Decoder, Rendering, Maus/Tastatur-Eingabe, Gamepad und das Host-Banner sind nur
kompiliert, nicht erprobt. Rechne mit Fehlern. Bitte melde sie (siehe unten).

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
Ton, Mikrofon, Webcam, mehrere/virtuelle Monitore, NAT-Traversal (Internet nur per Portweiterleitung oder VPN wie Tailscale), LAN-Suche.

### Bitte melden
Fehlermeldungen, `zenview-data\zenview.log` (neben der EXE), GPU-Modelle und die Werte aus der Titelzeile des Stream-Fensters.
