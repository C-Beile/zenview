"use strict";
/* Tab „Optionen“: Einstellungen als gruppierte Liste. */
const LABELS={monitor:"Standard-Monitor (0 = erster)",fps:"Bildrate (FPS)",bitrate_mbps:"Bandbreite (Mbit/s)",resolution_height:"Auflösung (Höhe)",vsync:"VSync",fullscreen:"Vollbild",capture_mouse_on_connect:"Maus beim Start fangen",show_stats:"Statistik im Titel",hosting_enabled:"Verbindungen annehmen",upnp:"Router-Freigabe (UPnP)",link_enabled:"Zenview-Netz",relay_url:"Eigener Relay-Server",port:"Port",max_bitrate_mbps:"Max. Bandbreite",max_fps:"Max. Bildrate",fec_percent:"Fehlerkorrektur (%)",allow_input:"Tastatur/Maus erlauben",allow_gamepad:"Gamepad erlauben",confirm_new_devices:"Neue Geräte bestätigen",audio:"Ton vom Host hören",volume:"Lautstärke (%)",mic:"Mein Mikrofon senden",mic_device:"Mikrofon-Gerät",audio_device:"Ausgabegerät",allow_audio:"Ton an Gäste senden",allow_mic:"Mikrofon der Gäste annehmen",mic_output:"Mikrofon-Ausgabe (virtuelles Kabel)",camera:"Meine Kamera senden",camera_device:"Kamera-Gerät",allow_camera:"Kamera der Gäste annehmen",vdisplay:"Virtuelle Monitore für Gäste",tray:"Symbol im Infobereich (Tray)",autostart:"Mit Windows starten",start_hidden:"Beim Start nur im Tray"};
const ENUMS={vdisplay:[["aus","Nein"],["fragen","Ja, ich bestätige jedes Mal"],["erlauben","Ja, ohne Nachfrage"]]};
const GROUPS={
  cs:[["Bild",["monitor","fps","bitrate_mbps","resolution_height","vsync"]],["Fenster & Maus",["fullscreen","capture_mouse_on_connect","show_stats"]],["Ton & Mikrofon",["audio","volume","audio_device","mic","mic_device"]],["Kamera",["camera","camera_device"]]],
  hs:[["Start & Tray",["tray","autostart","start_hidden"]],["Verbindung",["hosting_enabled","port","upnp","link_enabled","relay_url"]],["Qualität",["max_bitrate_mbps","max_fps","fec_percent"]],["Rechte",["allow_input","allow_gamepad","confirm_new_devices"]],["Ton, Mikrofon, Kamera, Monitore",["allow_audio","allow_mic","mic_output","allow_camera","vdisplay"]]]};

let SETQ="";
function renderSettings(sel,list,path,host){
  const box=$(sel);
  if(box.contains(document.activeElement)&&document.activeElement.tagName==="INPUT"&&document.activeElement.type!=="checkbox")return;
  const row=e=>{
    const isb=e.value==="an"||e.value==="aus";
    const en=ENUMS[e.key];
    const ctl=en?`<select data-key="${e.key}">${en.map(([v,l])=>`<option value="${v}" ${e.value===v?"selected":""}>${l}</option>`).join("")}</select>`
      :isb?`<label class="tog"><input type="checkbox" ${e.value==="an"?"checked":""} data-key="${e.key}"><span>${e.value}</span></label>`
      :`<input type="text" value="${esc(e.value)}" data-key="${e.key}" style="width:140px">`;
    return `<div class="set"><div>${esc(LABELS[e.key]||e.key)}<br><code>${e.key}</code></div><div>${ctl}</div><div class="h">${esc(e.help)}</div></div>`};
  const q=SETQ.trim().toLowerCase();
  const hit=e=>!q||q.split(/\s+/).every(t=>(LABELS[e.key]||"").toLowerCase().includes(t)||e.key.includes(t)||(e.help||"").toLowerCase().includes(t));
  list=list.filter(hit);
  const groups=GROUPS[host?"hs":"cs"],used=new Set();
  let html="";
  for(const [title,keys] of groups){
    const items=keys.map(k=>list.find(e=>e.key===k)).filter(Boolean);
    items.forEach(e=>used.add(e.key));
    if(items.length)html+=`<h3>${title}</h3>`+items.map(row).join("");
  }
  const rest=list.filter(e=>!used.has(e.key));
  if(rest.length)html+=`<h3>Weiteres</h3>`+rest.map(row).join("");
  box.innerHTML=html;
  box.querySelectorAll("[data-key]").forEach(i=>{
    i.onchange=async()=>{const v=i.type==="checkbox"?(i.checked?"an":"aus"):i.value.trim();
      const r=await act(path,{key:i.dataset.key,value:v});if(r)toast("Gespeichert ✔")};
  });
}
$("#cs-reset").onclick=()=>{if(confirm("Alle Stream-Einstellungen zurücksetzen?"))act("settings/client/reset",{},"Zurückgesetzt")};

function setFilter(v){SETQ=v;const i=$("#set-q");i.value=v;render()}
$("#set-q").oninput=e=>{SETQ=e.target.value;render()};
