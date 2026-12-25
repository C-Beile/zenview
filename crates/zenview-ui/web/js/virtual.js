"use strict";
/* Virtuelle Monitore (anlegen/entfernen) und die einmalige, optionale Einrichtung (Administrator). */

const SETUP_TEXT={
  vdisplay:{
    title:"Virtuelle Monitore",
    what:"Zusätzliche Bildschirme, auch ohne angeschlossenen Monitor – Freunde können sie wie echte Bildschirme öffnen.",
    list:[
      "Der quelloffene, signierte „Virtual Display Driver“ (MIT-Lizenz, Signatur: SignPath Foundation) wird als Gerät „Virtual Display Driver“ eingerichtet.",
      "Das Zertifikat dieses Herausgebers wird als vertrauenswürdig eingetragen (Windows-Speicher „Vertrauenswürdige Herausgeber“), damit Windows keine Rückfrage mitten in der Einrichtung zeigt.",
      "Der Ordner C:\\VirtualDisplayDriver wird angelegt (Benutzer dürfen darin die Einstellungen ändern, damit Zenview später ohne Admin Monitore anlegen kann).",
      "Anfangs gibt es keinen virtuellen Monitor; sie entstehen erst, wenn du (oder ein von dir erlaubter Gast) einen anlegst."]},
  camera:{
    title:"Virtuelle Kamera (experimentell)",
    what:"Die Webcam eines Gastes erscheint hier als Kamera „Zenview Kamera“ (Discord, Teams, OBS …). Braucht Windows 11.",
    list:[
      "Die Datei zenview-vcam.dll wird nach „C:\\Program Files\\Zenview“ kopiert.",
      "Sie wird in der Windows-Registrierung (HKLM, Klasse {C5D0F2A1-…}) als Kamera-Quelle eingetragen.",
      "Der Ordner C:\\ProgramData\\Zenview wird für den Austausch der Kamerabilder angelegt."]}
};

async function runSetup(keys,install){
  const body=keys.map(k=>SETUP_TEXT[k]).map(x=>`<h3>${x.title}</h3><p>${x.what}</p><ul class="plain">${x.list.map(l=>`<li>${esc(l)}</li>`).join("")}</ul>`).join("");
  const r=await ask(install?"Das wird eingerichtet":"Das wird entfernt",body+`<p>Windows fragt dafür einmal nach Administratorrechten. Zenview selbst läuft weiter ohne.</p>`,install?"Einrichten":"Entfernen",!install);
  if(!r)return;
  toast("Warte auf Windows …");
  if(await act("setup",{components:keys,flag:install}))toast(install?"Eingerichtet":"Entfernt");
}
DO.setup=d=>runSetup([d.key],d.install==="1");

/* Zeilen für die Einstellungen (nur Windows) */
function setupRows(){
  const row=(key,x,can)=>{const t=SETUP_TEXT[key],ready=x.state==="ready";
    return `<div class="item"><div class="grow">${t.title} ${ready?'<span class="tag ok">eingerichtet</span>':""}<div class="small muted">${esc(ready?t.what:x.text||t.what)}</div></div>${ready?`<button class="btn sec" data-do="setup" data-key="${key}" data-install="0">Entfernen</button>`:can?`<button class="btn sec" data-do="setup" data-key="${key}" data-install="1">Einrichten</button>`:""}</div>`};
  const V=S.vdisplay,C=S.camera;
  return(V&&V.state?row("vdisplay",V,V.state==="not_installed"&&V.bundled):"")+(C&&C.state?row("camera",C,C.state==="not_installed"):"");
}

/* Virtuelle Monitore anlegen/entfernen (nur, wenn der Treiber eingerichtet ist) */
function modeOptions(V){
  const d=V.default||{width:1920,height:1080,hz:60};
  return V.presets.map((m,i)=>`<option value="${i}" ${m.width===d.width&&m.height===d.height&&m.hz===d.hz?"selected":""}>${m.width}×${m.height} · ${m.hz} Hz${m.width===d.width&&m.height===d.height&&m.hz===d.hz?" (Standard)":""}</option>`).join("")+`<option value="custom">Eigene Auflösung …</option>`;
}
function renderVirtual(){
  const V=S.vdisplay,box=$("#this-vd");
  if(!V||!V.state||V.state==="unsupported"){setHTML(box,"");return}
  if(V.state!=="ready"){
    setHTML(box,`<h3>Virtuelle Bildschirme</h3><div class="card row"><div class="grow">Zusätzliche Bildschirme ohne echten Monitor.<div class="small muted">${esc(V.text||"")}</div></div>${V.state==="not_installed"&&V.bundled?'<button class="btn sec" data-do="setup" data-key="vdisplay" data-install="1">Einrichten</button>':""}</div>`);return}
  const list=V.displays||[],full=V.count>=V.max;
  setHTML(box,`<h3>Virtuelle Bildschirme</h3><div class="list">
    ${list.map(d=>`<div class="item"><span class="vdn">${d.index+1}</span><div class="grow"><b>Virtuell ${d.index+1}</b><div class="small muted">${d.width?`${d.width}×${d.height} · ${d.hz} Hz`:"Auflösung unbekannt"} · Windows: ${esc(d.name||"?")}</div></div><button class="btn sec" data-do="vdrm" data-i="${d.index}">Entfernen</button></div>`).join("")}
    <div class="item"><span class="vdn add">＋</span><div class="grow row"><select id="vd-mode" data-ch="vdmode">${modeOptions(V)}</select>
      <span id="vd-custom" class="row" hidden><input type="number" id="vd-w" value="1920" min="640" max="7680" step="2">×<input type="number" id="vd-h" value="1080" min="480" max="4320" step="2"><input type="number" id="vd-hz" value="60" min="24" max="240">Hz</span></div>
      <button class="btn" data-do="vdadd" ${full?"disabled":""}>Anlegen</button></div></div>
    <div class="small muted">${full?`Mehr als ${V.max} sind nicht vorgesehen. `:""}Gäste dürfen welche anlegen: <select data-ch="vdguests">${[["aus","nein"],["fragen","ja, ich bestätige"],["erlauben","ja, immer"]].map(([v,l])=>`<option value="${v}" ${V.guests===v?"selected":""}>${l}</option>`).join("")}</select></div>`);
}
CH.vdmode=v=>{$("#vd-custom").hidden=v!=="custom"};
CH.vdguests=v=>act("settings/host",{key:"vdisplay",value:v},"Gespeichert");
DO.vdadd=async(d,b)=>{
  const v=$("#vd-mode").value,m=v==="custom"?{width:+$("#vd-w").value,height:+$("#vd-h").value,hz:+$("#vd-hz").value}:S.vdisplay.presets[+v];
  b.textContent="Lege an …";
  if(await act("vdisplay/add",m))toast("Virtueller Bildschirm angelegt");
  b.textContent="Anlegen";
};
DO.vdrm=async d=>{const n=+d.i+1;if(await ask("Virtuell "+n+" entfernen?","Fenster darauf wandern auf einen anderen Bildschirm.","Entfernen",true))await act("vdisplay/remove",{monitor:+d.i},"Entfernt")};
