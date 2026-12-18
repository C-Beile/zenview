"use strict";
/* Tab „Hilfe“: Suche über Hilfetexte und alle Einstellungen. */
const HELP=[
 {t:"Zum ersten Mal verbinden (Koppeln)",k:"koppeln pin einladung verbinden adresse erstes mal",x:"Der Host erstellt unter „Hosten“ eine Einladung (Name des Freundes → Einladung erstellen) und nennt dir Adresse und PIN. Du trägst beides unter „Verbinden“ ein und klickst „Koppeln“. Der Host bestätigt dein Gerät einmal – danach genügt ein Klick auf „Verbinden“.",tab:"connect"},
 {t:"Zenview läuft nach dem Schließen des Fensters weiter",k:"tray schließen taskleiste infobereich hintergrund beenden",x:"Das Fenster ist nur die Oberfläche. Der Host läuft im Hintergrund weiter, solange das Symbol im Infobereich (neben der Uhr) zu sehen ist. Klick darauf öffnet das Fenster, Rechtsklick zeigt „Verbindungen annehmen“ und „Beenden“. Das Symbol schaltest du unter Optionen → „Symbol im Infobereich (Tray)“ aus.",setting:"tray"},
 {t:"Zenview beim Anmelden automatisch starten",k:"autostart start windows anmelden hochfahren",x:"Optionen → „Mit Windows starten“. Der Eintrag gilt nur für dein Benutzerkonto und braucht keine Admin-Rechte. Zusammen mit „Beim Start nur im Tray“ öffnet sich dann kein Fenster, der Host ist aber bereit.",setting:"autostart"},
 {t:"Verbinden vor der Windows-Anmeldung (Sperrbildschirm)",k:"sperrbildschirm anmeldebildschirm lockscreen login dienst vor anmeldung uac",x:"Das geht in dieser Version noch nicht. Zenview startet erst, wenn du dich bei Windows anmeldest. Für den Anmeldebildschirm braucht es einen Windows-Dienst mit Systemrechten (einmalig, mit Administrator-Abfrage, optional) – das steht auf der Roadmap und ist noch nicht gebaut. Hinweis: Auch Sperrbildschirm und UAC-Fenster sind ohne diesen Dienst nicht bedienbar."},
 {t:"Freunde einladen und Geräte verwalten",k:"freund einladen geräte sperren entfernen limit rechte",x:"Tab „Hosten“ → Name eingeben → „Einladung erstellen“. Pro Freund gibt es eine eigene PIN, ein Gerätelimit und eigene Rechte (Tastatur/Maus, Gamepad, „jedes Mal fragen“). Gesperrte oder entfernte Geräte werden sofort getrennt.",tab:"host"},
 {t:"Verbindung aus dem Internet",k:"internet portfreigabe router upnp zenview-netz relay cgnat tailscale vpn",x:"Am einfachsten ist die Zenview-Netz-Adresse (zv:…) im Tab „Hosten“: sie braucht keine Portfreigabe. Zenview versucht eine direkte Verbindung und nutzt sonst einen Relay-Server, der nur verschlüsselte Pakete sieht. Alternativ UPnP/Portfreigabe (TCP+UDP 47990) oder ein VPN wie Tailscale.",setting:"link_enabled"},
 {t:"Kein Ton",k:"ton audio lautstärke stumm leise laut",x:"Der Ton kommt vom Host (Einstellung „Ton an Gäste senden“ muss dort an sein). Im Stream-Dashboard stellst du die Lautstärke in Prozent ein; 100 % ist bewusst moderat. Stumm: Strg+Alt+S.",setting:"allow_audio"},
 {t:"Kopfhörer, Mikrofon und Kamera auswählen",k:"gerät geräte headset kopfhörer lautsprecher ausgabe eingabe input output mikrofon kamera auswählen",x:"Optionen → Geräte & Ton: Dort wählst du aus allen erkannten Geräten dieses PCs das Ausgabegerät (Kopfhörer/Lautsprecher), das Mikrofon (Eingabe) und die Kamera. „Standard“ nimmt das, was Windows gerade als Standard hat.",setting:"audio_device"},
 {t:"Akzentfarbe ändern",k:"farbe farben akzent design aussehen theme violett grün blau",x:"Optionen → Aussehen: Wähle eine fertige Farbe oder eine beliebige eigene. Die dunklen Flächen passen sich dem Farbton an. Stream-Fenster, Dashboard und Host-Leiste übernehmen die Farbe beim nächsten Öffnen.",tab:"settings"},
 {t:"Einladung erstellen und kopieren",k:"einladung erstellen kopieren pin freund adresse schnell",x:"Oben im Tab „Hosten“ steht eine Leiste, die beim Scrollen sichtbar bleibt: „Einladung erstellen“, „Einladung kopieren“ (Adresse + PIN als Text) und „Freunde & Geräte“.",tab:"host"},
 {t:"Mein Mikrofon am Host nutzen",k:"mikrofon mic virtuelles kabel vb-cable discord",x:"Das Mikrofon ist standardmäßig aus (Strg+Alt+K oder Dashboard). Am Host wird es auf ein virtuelles Audiokabel ausgegeben, z. B. VB-CABLE (nicht mitgeliefert). In Discord/Teams wählt der Host dann „CABLE Output“ als Mikrofon. Einen eigenen Zenview-Audiotreiber gibt es noch nicht.",setting:"allow_mic"},
 {t:"Webcam zum Host",k:"kamera webcam virtuell windows 11",x:"Experimentell und nur mit Windows 11 am Host. Einmalig einrichten: Optionen → Einrichtung → „Virtuelle Kamera“ (Administrator-Abfrage). Die Kamera heißt dann „Zenview Kamera“.",tab:"settings"},
 {t:"Virtuelle Monitore",k:"virtuell monitor bildschirm auflösung treiber vdd zusätzlich",x:"Optionen → Virtuelle Monitore: einmalig einrichten (Administrator, optional), danach Monitore mit Auflösung und Hz anlegen. Jeder angelegte Monitor steht als eigene Karte in der Liste und hat einen eigenen „Entfernen“-Knopf (zweimal klicken). Standard für neue Monitore ist 1920×1080 bei 60 Hz. Im Stream geht es auch über das Dashboard (Kapsel oben anklicken → Monitore → ＋ virtuell). Ob Gäste das dürfen, steht unter „Virtuelle Monitore für Gäste“.",setting:"vdisplay"},
 {t:"Mehrere Monitore und Fenster",k:"mehrere fenster monitore wechsel kante maus alle bildschirme",x:"Jeder Host-Monitor hat ein eigenes Fenster. Läuft die Maus am Host über die Kante, übernimmt das Fenster des anderen Monitors automatisch. Strg+Alt+1…9 öffnet einen weiteren Monitor.",tab:"connect"},
 {t:"Immersiv-Modus (Windows-Taste, Maus gefangen)",k:"immersiv immersive windows taste win alt tab maus gefangen fangen tastatur host",x:"Immersiv an: Die Maus bleibt im Stream-Fenster gefangen (und wechselt nur, wenn du am Host über die Kante in ein anderes Monitor-Fenster fährst), und Windows-Taste, Alt+Tab, Alt+Esc, Strg+Esc und Alt+F4 gehen an den Host statt an deinen PC. Einschalten: Optionen → Stream → Tastatur & Maus oder im Stream-Dashboard die Kachel „Immersiv“ (oder Strg+Alt+I). Notausgang: Strg+Alt+I oder Strg+Alt+M. Nicht möglich: Strg+Alt+Entf und Win+L (Windows reserviert sie).",setting:"immersive"},
 {t:"Tastenkombinationen",k:"tastenkombination hotkey strg alt dashboard vollbild maus fangen",x:"Strg+Alt+D Dashboard, M Maus fangen (im Immersiv-Modus: Immersiv verlassen), I Immersiv an/aus, F Vollbild, S Ton stumm, K Mikrofon, V Kamera, 1…9 Monitor, Q trennen. Siehe Optionen.",tab:"settings"},
 {t:"Bild ruckelt oder ist unscharf",k:"ruckeln lag latenz fps bitrate auflösung qualität",x:"Im Stream-Dashboard stellst du Bildrate, Bandbreite und Auflösung ein („Übernehmen“ startet das Fenster kurz neu). Im WLAN hilft weniger Bandbreite; Kabel ist besser. Die Latenz-Anteile stehen in der Titelzeile.",tab:"settings"},
 {t:"Sicherheit: wer kann sich verbinden?",k:"sicherheit verschlüsselung pin gekoppelt fremde banner",x:"Nur gekoppelte Geräte. Alles ist Ende-zu-Ende verschlüsselt. Solange jemand verbunden ist, zeigt der Host eine Leiste mit „Trennen“ und „Eingaben sperren“. Mikrofon und Kamera des Gastes sind standardmäßig aus.",tab:"info"},
 {t:"Fehler melden / Log",k:"fehler log absturz problem zenview.log",x:"Details stehen in zenview-data\\zenview.log (neben der EXE). Bitte die Datei mitschicken, wenn etwas nicht funktioniert.",tab:"info"},
 {t:"Grafikkarte und Encoder",k:"grafikkarte gpu nvidia amd intel cpu encoder nvenc",x:"Heute encodiert Zenview nur mit NVIDIA (NVENC). Unterstützung für AMD, Intel und reine CPU steht auf der Roadmap, ist aber noch nicht gebaut."},
];
const hl=(txt,toks)=>{let o=esc(txt);for(const t of toks){if(!t)continue;const re=new RegExp("("+t.replace(/[.*+?^${}()|[\]\\]/g,"\\$&")+")","ig");o=o.replace(re,"<mark>$1</mark>")}return o};
function renderHelp(){
  const q=$("#help-q").value.trim().toLowerCase(),toks=q.split(/\s+/).filter(Boolean),box=$("#help-res");
  const sets=(S&&S.host_settings?S.host_settings.map(e=>({...e,host:true})):[]).concat(S&&S.client_settings?S.client_settings.map(e=>({...e,host:false})):[]);
  const hs=HELP.filter(h=>!toks.length||toks.every(t=>(h.t+" "+h.k+" "+h.x).toLowerCase().includes(t)));
  const ss=toks.length?sets.filter(e=>toks.every(t=>((LABELS[e.key]||"")+" "+e.key+" "+e.help).toLowerCase().includes(t))).slice(0,8):[];
  let html="";
  for(const h of hs){
    const btn=h.setting?`<button class="btn sec small" data-set="${h.setting}">Zur Einstellung</button>`:h.tab?`<button class="btn sec small" data-tab="${h.tab}">Öffnen</button>`:"";
    html+=`<div class="hit"><h4>${hl(h.t,toks)}</h4><p>${hl(h.x,toks)}</p>${btn}</div>`;
  }
  for(const e of ss){
    html+=`<div class="hit"><span class="tag">Einstellung</span><b>${hl(LABELS[e.key]||e.key,toks)}</b><p>${hl(e.help,toks)}</p><button class="btn sec small" data-set="${e.key}">Zur Einstellung</button></div>`;
  }
  if(!html)html=`<p class="muted" style="margin-top:12px">Nichts gefunden. Versuche ein anderes Wort – oder schau in zenview-data\\zenview.log.</p>`;
  box.html=html;
  box.querySelectorAll("[data-tab]").forEach(b=>b.onclick=()=>gotoTab(b.dataset.tab));
  box.querySelectorAll("[data-set]").forEach(b=>b.onclick=()=>{gotoTab("settings");setFilter(b.dataset.set)});
}
$("#help-q").oninput=renderHelp;
document.addEventListener("keydown",e=>{
  if(e.key==="/"&&!/INPUT|TEXTAREA|SELECT/.test(document.activeElement.tagName)){e.preventDefault();gotoTab("help");$("#help-q").focus()}
});
renderHelp();
