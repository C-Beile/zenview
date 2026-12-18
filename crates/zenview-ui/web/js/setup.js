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

function setupConfirm(keys,install){
  const t=keys.map(k=>SETUP_TEXT[k]);
  const body=t.map(x=>x.title+":\n  • "+x.list.join("\n  • ")).join("\n\n");
  return confirm((install?"Das wird einmalig eingerichtet (Windows fragt nach Administratorrechten):\n\n":"Das wird wieder entfernt (Windows fragt nach Administratorrechten):\n\n")+body+(install?"\n\nZenview selbst läuft weiterhin ohne Administratorrechte. Du kannst alles jederzeit wieder entfernen.":""));
}

async function runSetup(keys,install,btn){
  if(!setupConfirm(keys,install))return;
  if(btn){btn.disabled=true;btn.textContent="Warte auf Windows …"}
  const r=await act("setup",{components:keys,flag:install});
  if(r)toast(install?"Eingerichtet ✔":"Entfernt ✔");
}

function renderSetup(){
  const s=S,C=s.camera,V=s.vdisplay;
  $("#setup-card").style.display=(s.host_available&&(C||V))?"block":"none";
  const rows=[];
  const comp=(key,st,text,canInstall)=>{
    const t=SETUP_TEXT[key];
    const ready=st==="ready";
    const cls=ready?"ok":(st==="unsupported"?"warn":"warn");
    return `<div class="note ${cls}"><div class="row sp"><div class="grow"><b>${t.title}</b> ${ready?'<span class="tag ok">eingerichtet</span>':""}
      <div class="small muted">${esc(text||t.what)}</div></div>
      ${ready?`<button class="btn sec small" data-setup="${key}" data-install="0">Entfernen</button>`
        :(canInstall?`<button class="btn small" data-setup="${key}" data-install="1">Einrichten</button>`:"")}</div></div>`;
  };
  if(V)rows.push(comp("vdisplay",V.state,V.text,V.state==="not_installed"&&V.bundled));
  if(C)rows.push(comp("camera",C.state,C.text,C.state==="not_installed"));
  const open=[];
  if(V&&V.state==="not_installed"&&V.bundled)open.push("vdisplay");
  if(C&&C.state==="not_installed")open.push("camera");
  $("#setup-box").html=rows.join("")+(open.length>1?`<div class="row" style="margin-top:10px"><button class="btn" id="setup-all">Alles einrichten (eine Abfrage)</button><span class="small muted">Zeigt dir vorher, was installiert wird.</span></div>`:"");
  document.querySelectorAll("[data-setup]").forEach(b=>b.onclick=()=>runSetup([b.dataset.setup],b.dataset.install==="1",b));
  const all=$("#setup-all");if(all)all.onclick=()=>runSetup(open,true,all);
}

/* Virtuelle Monitore anlegen/entfernen (nur, wenn der Treiber eingerichtet ist) */
function modeOptions(V){
  return V.presets.map((m,i)=>`<option value="${i}">${m.width}×${m.height} · ${m.hz} Hz</option>`).join("")+`<option value="custom">Eigene …</option>`;
}
function renderVirtual(){
  const V=S.vdisplay,box=$("#vd-box");
  if(!S.host_available){box.html='<div class="note warn">Virtuelle Monitore gibt es nur auf einem Windows-PC, der hosten kann.</div>';return}
  if(!V){box.html="";return}
  if(box.contains(document.activeElement)&&document.activeElement.tagName!=="BUTTON")return; // nicht stören, während getippt wird
  if(V.state!=="ready"){
    if(V.state==="not_installed"){
      box.html=`<div class="note warn"><div class="row sp"><div class="grow"><b>Noch nicht eingerichtet.</b><div class="small muted">${V.bundled?"Einmalig nötig: Windows fragt nach Administratorrechten, davor siehst du genau, was installiert wird. Zenview selbst bleibt ohne Admin. Rückgängig jederzeit möglich.":"Das Treiberpaket (Ordner „vdd“ neben der Zenview.exe) fehlt in diesem Download."}</div></div>
        ${V.bundled?'<button class="btn" id="vd-install">Jetzt einrichten</button>':""}</div></div>`;
      const b=$("#vd-install");if(b)b.onclick=()=>runSetup(["vdisplay"],true,b);
    }else box.html=`<div class="note warn">${esc(V.text||"")}</div>`;
    return;
  }
  const mode=V.guests;
  box.html=`<h3>Virtuellen Monitor anlegen</h3>
    <div class="row">
      <select id="vd-mode">${modeOptions(V)}</select>
      <span id="vd-custom" class="row" style="display:none;gap:6px"><input type="number" id="vd-w" value="1920" min="640" max="7680" step="2" style="width:84px"> × <input type="number" id="vd-h" value="1080" min="480" max="4320" step="2" style="width:84px"> <input type="number" id="vd-hz" value="60" min="24" max="240" style="width:70px"> Hz</span>
      <button class="btn" id="vd-add" ${V.count>=V.max?"disabled":""}>Anlegen</button>
      <button class="btn sec" id="vd-rm" ${V.count===0?"disabled":""}>Letzten entfernen</button>
      <span class="small muted">${V.count} von ${V.max} angelegt</span>
    </div>
    <div class="row" style="margin-top:12px"><span>Gäste dürfen virtuelle Monitore anlegen:</span>
      <select id="vd-guests"><option value="aus" ${mode==="aus"?"selected":""}>Nein</option><option value="fragen" ${mode==="fragen"?"selected":""}>Ja, ich bestätige jedes Mal</option><option value="erlauben" ${mode==="erlauben"?"selected":""}>Ja, ohne Nachfrage</option></select></div>
    <div class="small muted" style="margin-top:8px"><button class="btn sec small" id="vd-uninstall">Treiber entfernen</button></div>
    <div class="small muted" style="margin-top:8px">Hinweis: Damit ein virtueller Monitor gestreamt werden kann, muss er an deiner Grafikkarte hängen; Zenview nutzt dafür die Standard-Einstellung des Treibers.</div>`;
  const sel=$("#vd-mode");
  sel.onchange=()=>$("#vd-custom").style.display=sel.value==="custom"?"flex":"none";
  $("#vd-add").onclick=async e=>{
    let m;
    if(sel.value==="custom")m={width:+$("#vd-w").value,height:+$("#vd-h").value,hz:+$("#vd-hz").value};
    else m=V.presets[+sel.value];
    e.target.disabled=true;e.target.textContent="Lege an …";
    const r=await act("vdisplay/add",m);
    if(r)toast("Virtueller Monitor angelegt ✔");
  };
  $("#vd-rm").onclick=async e=>{e.target.disabled=true;const r=await act("vdisplay/remove",{});if(r)toast("Virtueller Monitor entfernt")};
  $("#vd-uninstall").onclick=e=>runSetup(["vdisplay"],false,e.target);
  $("#vd-guests").onchange=e=>act("settings/host",{key:"vdisplay",value:e.target.value},"Gespeichert ✔");
}
