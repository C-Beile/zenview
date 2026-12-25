"use strict";
/* Einstellungen: oben das Wichtige in Alltagssprache, alles Übrige unter „Erweitert“. Die Suche findet Einstellungen und Hilfe. */
/* [Quelle c=Client h=Host, Schlüssel, Titel, Erklärung, Optionen] */
const GROUPS=[
  ["Wenn ich verbunden bin",[
    ["c","immersive","Immersiv","Maus bleibt im Fenster, Windows-/Cmd-Taste und Alt+Tab gehen an den anderen Computer"],
    ["c","fullscreen","Im Vollbild starten"],
    ["c","clipboard","Zwischenablage teilen","Kopierter Text ist auf beiden Computern da"],
    ["c","cmd_as_ctrl","Cmd wie Strg","An Windows-PCs: Cmd+C kopiert, Ctrl ist die Windows-Taste",{os:"mac"}],
    ["c","reconnect","Automatisch neu verbinden","Wenn die Verbindung kurz abreißt"]]],
  ["Ton, Mikrofon, Kamera",[
    ["c","audio","Ton des anderen Computers hören"],
    ["c","audio_device","Ausgabe","",{dev:"outputs",none:"Standardgerät"}],
    ["c","mic","Mikrofon beim Verbinden einschalten","Sonst jederzeit im Stream einschaltbar"],
    ["c","mic_device","Mikrofon","",{dev:"inputs",none:"Standardgerät"}],
    ["c","camera_device","Kamera","",{dev:"cameras",none:"Erste gefundene",os:"windows"}]]],
  ["@this",[
    ["h","autostart","Mit dem Computer starten","Beim Anmelden, ohne Fenster"],
    ["h","keep_awake","Wach halten","Kein Ruhezustand, solange Zenview läuft – im Schlaf ist der Computer nicht erreichbar"],
    ["h","discoverable","Im Netzwerk sichtbar","Zeigt anderen nur Name und Adresse; Zugriff gibt es nur mit PIN"],
    ["h","allow_audio","Ton übertragen"],
    ["h","allow_clipboard","Zwischenablage teilen"]]]];
const EXPERT=[
  ["Bild (als Zuschauer)",[["c","fps","Bilder pro Sekunde"],["c","bitrate_mbps","Bandbreite in Mbit/s"],["c","resolution_height","Höhe in Pixeln (native = Original)"],["c","vsync","VSync","Ruhigeres Bild, etwas mehr Verzögerung",{os:"windows"}],["c","monitor","Standard-Bildschirm (0 = erster)"],["c","show_stats","Statistik im Fenstertitel"],["c","capture_mouse_on_connect","Maus beim Start fangen (Spiele)"],["c","camera","Kamera beim Verbinden einschalten","",{os:"windows"}]]],
  ["Als Host",[["h","confirm_new_devices","Neue Geräte anderer bestätigen"],["h","allow_input","Steuern grundsätzlich erlauben"],["h","allow_gamepad","Gamepads erlauben","",{os:"windows"}],["h","allow_mic","Mikrofon der Gäste annehmen"],["h","mic_output","Mikrofon der Gäste ausgeben auf","Virtuelles Audiokabel, z. B. VB-CABLE (Windows) oder BlackHole (Mac)",{dev:"outputs",none:"Automatisch suchen"}],["h","allow_camera","Kamera der Gäste annehmen","",{os:"windows"}],["h","max_fps","Höchstens Bilder pro Sekunde"],["h","max_bitrate_mbps","Höchstens Mbit/s"],["h","fec_percent","Fehlerkorrektur in %","Hilft bei Paketverlust, kostet Bandbreite"]]],
  ["Netzwerk (nach Neustart)",[["h","port","Port (TCP+UDP)"],["h","link_enabled","Zenview-Netz","Erreichbar von überall, ohne Router-Einstellungen"],["h","upnp","Port im Router freigeben (UPnP)"],["h","relay_url","Eigener Relay-Server"]]],
  ["Programm",[["h","tray","Symbol in der Taskleiste","Zenview läuft nach dem Schließen weiter",{os:"windows"}],["h","start_hidden","Beim Autostart kein Fenster zeigen"]]]];

function control(src,key,o){
  const e=(src==="c"?S.client_settings:S.host_settings).find(x=>x.key===key);if(!e)return null;
  const d=`data-ch="set" data-src="${src}" data-key="${key}"`;
  if(o&&o.dev){
    const list=(S.audio&&S.audio[o.dev])||[],cur=e.value==="(Standard)"?"":e.value;
    let found=!cur;
    const opts=list.map(n=>{const on=cur&&n.toLowerCase().includes(cur.toLowerCase());found=found||on;return `<option ${on?"selected":""}>${esc(n)}</option>`});
    return `<select ${d}><option value="(Standard)">${o.none}</option>${opts.join("")}${found?"":`<option selected>${esc(cur)}</option>`}</select>`;
  }
  if(e.value==="an"||e.value==="aus")return `<label class="sw"><input type="checkbox" ${d} ${e.value==="an"?"checked":""}><i></i></label>`;
  return `<input type="text" ${d} value="${esc(e.value)}">`;
}
CH.set=async(v,d)=>{if(await act("settings/"+(d.src==="c"?"client":"host"),{key:d.key,value:v===true?"an":v===false?"aus":v}))toast("Gespeichert")};

const hits=(q,...t)=>{const s=t.join(" ").toLowerCase();return q.split(/\s+/).every(w=>s.includes(w))};
function group(title,rows,q){
  const body=rows.map(([src,key,t,h,o])=>{
    if(o&&o.os&&o.os!==S.platform&&S.platform!=="linux")return"";
    if(q&&!hits(q,t,h||"",key,title))return"";
    const c=control(src,key,o);
    return c?`<div class="item"><div class="grow">${t}${h?`<div class="small muted">${h}</div>`:""}</div>${c}</div>`:"";
  }).join("");
  return body?`<h3>${title==="@this"?thisName():title}</h3><div class="list">${body}</div>`:"";
}
const quality=()=>`<h3>Qualität</h3><div class="seg">${S.presets.map(p=>`<button class="${S.preset===p.key?"on":""}" data-do="preset" data-key="${p.key}"><b>${p.label}</b><span>${p.hint}</span></button>`).join("")}</div>${S.preset?"":'<div class="small muted">Gerade gelten eigene Werte (siehe Erweitert).</div>'}`;
DO.preset=d=>act("settings/client",{key:"preset",value:d.key},"Gilt ab der nächsten Verbindung");

const SWATCHES=["#7c5cc4","#4f8ad8","#3fa7a0","#3caa64","#c9953f","#c9567a","#d0524a","#8a8a9a"];
const look=()=>{const cur=(S.accent||SWATCHES[0]).toLowerCase();return `<h3>Farbe</h3><div class="swatches">${SWATCHES.map(c=>`<button class="swatch ${c===cur?"on":""}" data-do="accent" data-c="${c}" title="${c}"></button>`).join("")}<label class="swatch pickc" title="Eigene Farbe"><input type="color" data-ch="accent" value="${cur}">＋</label></div>`};
DO.accent=d=>act("theme",{value:d.c});
CH.accent=v=>act("theme",{value:v});
let shownAccent="";
function renderAccent(){const c=(S.accent||"").toLowerCase();if(c&&c!==shownAccent){applyAccent(c);shownAccent=c}}

const alt=()=>isMac()?"Ctrl+⌥":"Strg+Alt";
const KEYS=[["D","Dashboard öffnen"],["F","Vollbild"],["I","Immersiv an/aus"],["M","Maus fangen / freigeben"],["S","Ton aus/an"],["K","Mikrofon an/aus"],["V","Kamera an/aus"],["1–9","Bildschirm n öffnen"],["Q","Trennen"]];
const keysHTML=()=>`<div class="keys">${KEYS.map(([k,t])=>`<div><kbd>${alt()}+${k}</kbd> ${t}</div>`).join("")}</div>`;
const events=()=>{const e=(S.host.events||[]).slice().reverse();return e.length?`<h3>Letzte Ereignisse</h3><div class="card small">${e.map(x=>`<div><span class="muted">${new Date(x[0]*1000).toLocaleTimeString()}</span> ${esc(x[1])}</div>`).join("")}</div>`:""};

function renderSettings(){
  renderAccent();
  const q=$("#set-q").value.trim().toLowerCase(),b=$("#set-body");
  if(q){
    const g=[...GROUPS,...EXPERT].map(([t,r])=>group(t,r,q)).join("")+(hits(q,"qualität bildrate bandbreite auflösung scharf unscharf")?quality():"")+(hits(q,"farbe akzent aussehen design")?look():"");
    const help=(hits(q,"tastenkürzel tastenkombination hotkey strg alt")?keysHTML():"")+HELP.filter(h=>hits(q,h.t,h.k,h.x)).map(helpItem).join("");
    setHTML(b,(help?`<h3>Hilfe</h3>${help}`:"")+g||'<div class="empty"><p>Nichts gefunden.</p></div>');return;
  }
  const open=b.querySelector("#expert")&&b.querySelector("#expert").open;
  const setup=setupRows();
  const changed=setHTML(b,quality()+GROUPS.map(([t,r])=>group(t,r)).join("")+look()+`<h3>Hilfe</h3><details class="help"><summary>Tastenkürzel im Stream-Fenster</summary>${keysHTML()}</details>${HELP.map(helpItem).join("")}
    <details id="expert"><summary>Erweitert</summary>${EXPERT.map(([t,r])=>group(t,r)).join("")}${setup?`<h3>Zusatzkomponenten</h3><div class="list">${setup}</div>`:""}
      <h3>Diagnose</h3><div class="card small"><div>Zenview ${esc(S.version)}</div><div class="muted">Daten und Protokoll (zenview.log): ${esc(S.config_dir)}</div></div>${events()}
      <div class="foot"><button class="btn sec" data-do="defaults">Stream-Einstellungen zurücksetzen</button><span class="grow"></span><button class="btn sec" data-do="restart">Neu starten</button><button class="btn bad" data-do="quit">Beenden</button></div></details>`);
  if(changed){if(open)b.querySelector("#expert").open=true;paintSwatches()}
}
/* Farben per Skript setzen: so braucht das erzeugte HTML keine eigenen Stilangaben. */
function paintSwatches(){document.querySelectorAll(".swatch[data-c]").forEach(x=>x.style.background=x.dataset.c)}
$("#set-q").oninput=()=>{renderSettings();paintSwatches()};
DO.defaults=async()=>{if(await ask("Zurücksetzen?","Alle Einstellungen für deine Verbindungen gehen auf Standard. Gekoppelte Computer bleiben.","Zurücksetzen"))act("settings/client/reset",{},"Zurückgesetzt")};
DO.quit=async()=>{if(!await ask("Zenview beenden?","Laufende Verbindungen werden getrennt, und dieser Computer ist nicht mehr erreichbar.","Beenden",true))return;try{await api("quit",{})}catch(e){}dead=true;document.body.innerHTML='<div class="bye">Zenview ist beendet. Du kannst dieses Fenster schließen.</div>'};
