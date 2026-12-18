"use strict";
/* Tab „Optionen“: Einstellungen als gruppierte Liste. */
const LABELS={monitor:"Standard-Monitor (0 = erster)",fps:"Bildrate (FPS)",bitrate_mbps:"Bandbreite (Mbit/s)",resolution_height:"Auflösung (Höhe)",vsync:"VSync",fullscreen:"Vollbild",capture_mouse_on_connect:"Maus beim Start fangen",immersive:"Immersiv (Maus gefangen, Windows-Taste zum Host)",show_stats:"Statistik im Titel",hosting_enabled:"Verbindungen annehmen",upnp:"Router-Freigabe (UPnP)",link_enabled:"Zenview-Netz",relay_url:"Eigener Relay-Server",port:"Port",max_bitrate_mbps:"Max. Bandbreite",max_fps:"Max. Bildrate",fec_percent:"Fehlerkorrektur (%)",allow_input:"Tastatur/Maus erlauben",allow_gamepad:"Gamepad erlauben",confirm_new_devices:"Neue Geräte bestätigen",audio:"Ton vom Host hören",volume:"Lautstärke (%)",mic:"Mein Mikrofon senden",mic_device:"Mikrofon-Gerät",audio_device:"Ausgabegerät",allow_audio:"Ton an Gäste senden",allow_mic:"Mikrofon der Gäste annehmen",mic_output:"Mikrofon-Ausgabe (virtuelles Kabel)",camera:"Meine Kamera senden",camera_device:"Kamera-Gerät",allow_camera:"Kamera der Gäste annehmen",vdisplay:"Virtuelle Monitore für Gäste",tray:"Symbol im Infobereich (Tray)",autostart:"Mit Windows starten",start_hidden:"Beim Start nur im Tray"};
const ENUMS={vdisplay:[["aus","Nein"],["fragen","Ja, ich bestätige jedes Mal"],["erlauben","Ja, ohne Nachfrage"]]};
/* Welche Einstellung steht in welchem Unter-Tab (Panel). */
const PANELS=[
  {id:"stream",box:"#set-stream",src:"c",groups:[["Bild",["monitor","fps","bitrate_mbps","resolution_height","vsync"]],["Fenster & Maus",["fullscreen","show_stats"]],["Tastatur & Maus",["immersive","capture_mouse_on_connect"]]]},
  {id:"dev",box:"#set-dev-c",src:"c",groups:[["Ton",["audio","volume","audio_device"]],["Mikrofon",["mic","mic_device"]],["Kamera",["camera","camera_device"]]]},
  {id:"dev",box:"#set-dev-h",src:"h",groups:[["",["allow_audio","allow_mic","mic_output","allow_camera"]]]},
  {id:"vd",box:null,src:"h",groups:[]},
  {id:"host",box:"#set-host",src:"h",groups:[["Verbindung",["hosting_enabled","port","upnp","link_enabled","relay_url"]],["Qualität",["max_bitrate_mbps","max_fps","fec_percent"]],["Rechte",["allow_input","allow_gamepad","confirm_new_devices"]]]},
  {id:"app",box:"#set-app",src:"h",groups:[["",["tray","autostart","start_hidden"]]]},
];
/* Geräte-Auswahl statt Freitext: Schlüssel → Liste aus der Geräteerkennung */
const DEVICE_LISTS={audio_device:"outputs",mic_device:"inputs",camera_device:"cameras",mic_output:"outputs"};
const DEVICE_NONE={audio_device:"Windows-Standard",mic_device:"Windows-Standard",camera_device:"Erste gefundene",mic_output:"Automatisch (virtuelles Kabel suchen)"};
let SETQ="";

function deviceSelect(e){
  const list=(S.audio&&S.audio[DEVICE_LISTS[e.key]])||[];
  const cur=e.value==="(Standard)"?"":e.value;
  const opts=[`<option value="(Standard)" ${cur===""?"selected":""}>${DEVICE_NONE[e.key]}</option>`];
  let found=cur==="";
  for(const d of list){const sel=cur&&d.toLowerCase().includes(cur.toLowerCase());if(sel)found=true;opts.push(`<option value="${esc(d)}" ${sel?"selected":""}>${esc(d)}</option>`)}
  if(!found)opts.push(`<option value="${esc(cur)}" selected>${esc(cur)} (nicht gefunden)</option>`);
  return `<select data-key="${e.key}" class="devsel">${opts.join("")}</select>`+(list.length?"":`<div class="small muted">Keine Geräte erkannt.</div>`);
}

function renderPanel(P){
  const box=$(P.box);if(!box)return 0;
  const list=P.src==="c"?S.client_settings:S.host_settings,path=P.src==="c"?"settings/client":"settings/host";
  const a=document.activeElement;
  if(box.contains(a)&&(a.tagName==="SELECT"||(a.tagName==="INPUT"&&a.type!=="checkbox")))return box.querySelectorAll(".set").length; // nicht stören
  const q=SETQ.trim().toLowerCase();
  const hit=e=>!q||q.split(/\s+/).every(t=>(LABELS[e.key]||"").toLowerCase().includes(t)||e.key.includes(t)||(e.help||"").toLowerCase().includes(t));
  const row=e=>{
    const isb=e.value==="an"||e.value==="aus",en=ENUMS[e.key];
    const ctl=DEVICE_LISTS[e.key]?deviceSelect(e)
      :en?`<select data-key="${e.key}">${en.map(([v,l])=>`<option value="${v}" ${e.value===v?"selected":""}>${l}</option>`).join("")}</select>`
      :isb?`<label class="tog"><input type="checkbox" ${e.value==="an"?"checked":""} data-key="${e.key}"><span>${e.value==="an"?"an":"aus"}</span></label>`
      :`<input type="text" value="${esc(e.value)}" data-key="${e.key}" style="width:140px">`;
    return `<div class="set"><div>${esc(LABELS[e.key]||e.key)}<br><code>${e.key}</code></div><div>${ctl}</div><div class="h">${esc(e.help)}</div></div>`};
  let html="",n=0;
  for(const [title,keys] of P.groups){
    const items=keys.map(k=>list.find(e=>e.key===k)).filter(Boolean).filter(hit);
    if(!items.length)continue;n+=items.length;
    html+=(title?`<h3>${title}</h3>`:"")+items.map(row).join("");
  }
  box.html=html||(q?"":'<div class="muted small">Keine Einstellungen.</div>');
  box.querySelectorAll("[data-key]").forEach(i=>{
    i.onchange=async()=>{const v=i.type==="checkbox"?(i.checked?"an":"aus"):i.value.trim();
      const r=await act(path,{key:i.dataset.key,value:v});if(r)toast("Gespeichert ✔")};
  });
  return n;
}

function renderSettings(){
  const counts={};
  for(const P of PANELS){const n=renderPanel(P);counts[P.id]=(counts[P.id]||0)+n}
  const q=SETQ.trim();
  const sec=$("#t-settings");sec.classList.toggle("searching",!!q);
  for(const p of document.querySelectorAll(".spanel")){
    const id=p.id.slice(3),own=counts[id];
    // Bei der Suche: nur Panels mit Treffern zeigen; sonst: nur das gewählte
    p.classList.toggle("hide",!!q&&!own);
  }
}
function gotoSub(s){
  document.querySelectorAll("#snav button").forEach(b=>b.classList.toggle("on",b.dataset.s===s));
  document.querySelectorAll(".spanel").forEach(p=>p.classList.toggle("on",p.id==="sp-"+s));
}
document.querySelectorAll("#snav button").forEach(b=>b.onclick=()=>{if(SETQ)setFilter("");gotoSub(b.dataset.s)});
const toVd=$("#to-vd");if(toVd)toVd.onclick=e=>{e.preventDefault();gotoTab("settings");gotoSub("vd")};
$("#cs-reset").onclick=()=>{if(confirm("Alle Stream-Einstellungen zurücksetzen?"))act("settings/client/reset",{},"Zurückgesetzt")};

function setFilter(v){SETQ=v;const i=$("#set-q");i.value=v;render()}
$("#set-q").oninput=e=>{SETQ=e.target.value;render()};

/* Aussehen: Akzentfarbe */
const SWATCHES=[["Violett","#7c5cc4"],["Blau","#4f8ad8"],["Türkis","#3fa7a0"],["Grün","#3caa64"],["Gold","#c9953f"],["Rosa","#c9567a"],["Rot","#d0524a"],["Grau","#8a8a9a"]];
let shownAccent="";
function renderLook(){
  const cur=(S.accent||"#7c5cc4").toLowerCase();
  if(cur!==shownAccent){applyAccent(cur);shownAccent=cur}
  $("#swatches").html=SWATCHES.map(([n,c])=>`<button class="swatch ${c===cur?"on":""}" data-c="${c}" title="${n}" style="background:${c}"></button>`).join("");
  $("#swatches").querySelectorAll(".swatch").forEach(b=>b.onclick=()=>setAccent(b.dataset.c));
  const p=$("#accent-pick");if(document.activeElement!==p)p.value=cur;
  $("#accent-hex").textContent=cur;
}
async function setAccent(v){const r=await act("theme",{value:v});if(r){shownAccent="";toast("Farbe gespeichert ✔")}}
$("#accent-pick").onchange=e=>setAccent(e.target.value);
$("#accent-reset").onclick=()=>setAccent("standard");
