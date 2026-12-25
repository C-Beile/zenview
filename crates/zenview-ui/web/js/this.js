"use strict";
/* Bereich „Dieser PC / Dieser Mac“: Fernzugriff an/aus, Erlaubnisse (Mac), zugelassene Geräte, Bildschirme. */
const OWNER="Ich";
function renderBanners(){
  const h=S.host;let b="";
  for(const p of h.pending)b+=`<div class="banner"><div class="grow"><b>${esc(p.friend)}</b> (${esc(p.device)}) möchte ${p.kind==="pair"?"dieses Gerät koppeln":"sich verbinden"}. <span class="muted small">noch <span class="cd"></span> s</span></div><button class="btn" data-do="decide" data-id="${p.id}" data-yes="1">Zulassen</button><button class="btn sec" data-do="decide" data-id="${p.id}">Ablehnen</button></div>`;
  if(h.session)b+=`<div class="banner"><span class="dot on"></span><div class="grow"><b>${esc(h.session.friend===OWNER?h.session.device:h.session.friend+" ("+h.session.device+")")}</b> sieht gerade diesen Bildschirm <span class="muted small" id="sess-time"></span></div><button class="btn bad" data-do="kick">Trennen</button></div>`;
  /* Tickende Zahlen getrennt setzen, damit die Knöpfe stehen bleiben. */
  setHTML($("#banners"),b);
  document.querySelectorAll("#banners .cd").forEach((el,i)=>{el.textContent=Math.max(0,90-h.pending[i].age_s)});
  const t=$("#sess-time");if(t&&h.session)t.textContent="· "+Math.floor(h.session.seconds/60)+":"+String(h.session.seconds%60).padStart(2,"0");
}
DO.decide=d=>act("decide",{number:+d.id,allow:!!d.yes});
DO.kick=()=>act("kick",{},"Getrennt");

function reachText(){
  const L=S.link,r=S.reach;
  if(L&&L.online)return["on","Von überall erreichbar"];
  if(r&&r.upnp==="ok")return["on","Von überall erreichbar (Router-Freigabe)"];
  if(r&&r.tailscale_ip)return["on","Erreichbar über Tailscale und im eigenen Netzwerk"];
  if(L)return["warn","Im eigenen Netzwerk erreichbar, Internet-Zugang startet …"];
  return["warn","Nur im eigenen Netzwerk erreichbar"];
}
function renderThis(){
  const h=S.host,on=h.hosting_enabled;
  $("#nav-this").textContent=thisName();$("#this-title").textContent=thisName();
  $("#invite").style.display=S.host_available?"":"none";
  if(!S.host_available){setHTML($("#this-main"),'<div class="card">Von diesem System aus kannst du andere Computer steuern, es selbst aber nicht freigeben.</div>');return}
  const [dot,txt]=reachText();
  setHTML($("#this-main"),(S.host_error?`<div class="card warnbox"><b>Fernzugriff funktioniert gerade nicht</b><div class="small">${esc(S.host_error)}</div></div>`:"")+
    `<div class="card hero ${on?"on":""}"><div class="pcicon">${icon(S.platform)}</div><div class="grow"><h2>${esc(h.host_name)} <button class="link" data-do="rename" title="Umbenennen">✎</button></h2>
      <div class="muted">${on?`<span class="dot ${dot}"></span>${txt}`:"Niemand kann sich verbinden"}</div></div>
      <div class="big-sw"><span>Fernzugriff</span>${sw("hosting",on)}</div></div>`);
  renderPerms();renderDevices();renderScreens();renderVirtual();
}
CH.hosting=v=>act("host/enable",{flag:v},v?"Fernzugriff ist an":"Fernzugriff ist aus");
DO.rename=async()=>{
  const v=await sheet(`<h2>Name dieses Computers</h2><label class="fld">So heißt er bei anderen<input id="nm" maxlength="32" value="${esc(S.host.host_name)}" autofocus></label><div class="foot"><button class="btn sec" data-do="cancel">Abbrechen</button><button class="btn" id="nm-ok">Speichern</button></div>`,
    s=>{const i=s.querySelector("#nm"),go=()=>closeSheet(i.value.trim());i.select();s.querySelector("#nm-ok").onclick=go;i.onkeydown=e=>{if(e.key==="Enter")go()}});
  if(v&&await act("host/rename",{name:v}))await act("client/rename",{name:v},"Gespeichert");
};

/* macOS: zwei Erlaubnisse, die nur der Benutzer selbst geben kann. */
function renderPerms(){
  const p=S.permissions;
  if(!p||(p.screen&&p.control)){setHTML($("#this-perms"),"");return}
  const step=(ok,key,t,d)=>`<div class="item"><span class="step ${ok?"ok":""}">${ok?"✓":"!"}</span><div class="grow"><b>${t}</b><div class="small muted">${d}</div></div>${ok?"":`<button class="btn" data-do="perm" data-key="${key}">Erlauben</button>`}</div>`;
  setHTML($("#this-perms"),`<div class="card warnbox"><h2>${p.screen||p.control?"Noch ein Klick":"Noch zwei Klicks"}</h2><p class="muted small">macOS verlangt, dass du das selbst erlaubst. Schalte in dem Fenster, das sich öffnet, <b>Zenview</b> ein.</p><div class="list">
    ${step(p.screen,"screen","Bildschirm zeigen","Bildschirm- & Systemaudioaufnahme")}${step(p.control,"control","Maus und Tastatur steuern","Bedienungshilfen")}</div>
    <p class="small muted">Eingeschaltet, aber hier fehlt noch der Haken? <button class="link" data-do="restart">Zenview neu starten</button></p></div>`);
}
DO.perm=d=>act("permission",{key:d.key});
DO.restart=async()=>{try{await api("restart",{})}catch(e){}dead=true;document.body.innerHTML='<div class="bye">Zenview startet neu …</div>'};

function renderDevices(){
  const rows=[];
  for(const f of S.host.friends){
    const own=f.name===OWNER;
    for(const d of f.devices){
      const st=d.online?'<span class="tag ok">verbunden</span>':d.blocked||f.blocked?'<span class="tag bad">gesperrt</span>':"";
      rows.push(`<div class="item"><span class="ava">${esc((own?d.name:f.name)[0].toUpperCase())}</span><div class="grow"><b>${esc(d.name)}</b> ${st}<div class="small muted">${[own?"":esc(f.name),d.last_seen_unix?"zuletzt "+ago(d.last_seen_unix):"noch nie verbunden"].filter(Boolean).join(" · ")}</div></div><button class="more" data-do="device" data-id="${esc(d.id)}" data-friend="${esc(f.name)}">⋯</button></div>`);
    }
  }
  setHTML($("#this-devices"),`<h3>Zugelassene Geräte</h3>`+(rows.length?`<div class="list">${rows.join("")}</div>`:'<div class="card muted">Noch keins. Mit „＋ Gerät zulassen“ bekommst du eine PIN für das andere Gerät.</div>'));
}
DO.device=async d=>{
  const f=S.host.friends.find(x=>x.name===d.friend),v=f&&f.devices.find(x=>x.id===d.id);if(!v)return;
  const own=f.name===OWNER,who=own?"Alle deine Geräte":"Alles von "+esc(f.name);
  const opt=(k,t,h)=>`<div class="item"><div class="grow">${t}<div class="small muted">${h}</div></div>${sw("friendopt",f[k],`data-friend="${esc(f.name)}" data-key="${k}"`)}</div>`;
  const r=await sheet(`<h2>${esc(v.name)}</h2><p class="muted small">${who}:</p><div class="list">
    ${opt("allow_input","Darf steuern","Maus und Tastatur; sonst nur zusehen")}${isMac()?"":opt("allow_gamepad","Gamepad","Controller wird hier eingesteckt simuliert")}${opt("ask_each_time","Jedes Mal fragen","Du bestätigst jede Verbindung hier")}</div>
    <div class="foot"><button class="btn bad" id="dv-rm">Entfernen</button><button class="btn sec" id="dv-bl">${v.blocked?"Entsperren":"Sperren"}</button><span class="grow"></span><button class="btn" data-do="cancel">Fertig</button></div>`,s=>{
      s.querySelector("#dv-rm").onclick=()=>closeSheet("rm");s.querySelector("#dv-bl").onclick=()=>closeSheet("bl")});
  if(r==="bl")await act("device/block",{id:v.id,flag:!v.blocked},v.blocked?"Entsperrt":"Gesperrt");
  if(r==="rm"&&await ask("„"+v.name+"“ entfernen?","Das Gerät kommt nur mit einer neuen PIN wieder herein.","Entfernen",true)){
    await act("device/remove",{id:v.id},"Entfernt");
    const g=S.host.friends.find(x=>x.name===d.friend);if(g&&!g.devices.length)await act("friend/remove",{friend:g.name});
  }
};
CH.friendopt=(v,d)=>act("friend",{friend:d.friend,key:d.key,flag:v});

function renderScreens(){
  const m=S.host_monitors||[];
  setHTML($("#this-screens"),m.length?`<h3>Bildschirme</h3><div class="scrs">${m.map(x=>`<div class="mon ${x.virt?"virt":""}"><div class="pane" style="aspect-ratio:${x.width}/${x.height}">${x.index+1}</div><div class="small muted">${x.width}×${x.height}${x.virt?" · virtuell":""}</div></div>`).join("")}</div>`:"");
}

/* Gerät zulassen: PIN anzeigen, Einladung kopieren. */
function bestAddress(){const r=S.reach;return S.link?S.link.address:((r&&r.public_ip)||(r&&r.lan_ip)||S.addresses[0]||"")+":"+S.host_port}
function inviteText(){const i=S.host.invite;return `Zenview-Einladung von ${S.host.host_name}\nAdresse: ${bestAddress()}\nPIN: ${i.pin}\n(In Zenview: Computer → Hinzufügen → diesen Text einfügen. Gilt ${Math.ceil(i.expires_in_s/60)} Minuten.)`}
const pinHTML=()=>{const i=S.host.invite;return i?`<div class="pin">${i.pin.slice(0,3)} ${i.pin.slice(3)}</div>`:""};
$("#invite").onclick=async()=>{
  const who=await sheet(`<h2>Wer bekommt Zugriff?</h2><div class="choice"><button class="btn sec big" id="w-me" autofocus>Ich selbst<span>eigenes Gerät</span></button><button class="btn sec big" id="w-other">Jemand anderes<span>du bestätigst danach noch</span></button></div>
    <label class="fld" id="w-name" hidden>Name<input maxlength="32" placeholder="z. B. Anna" list="w-list"><datalist id="w-list">${S.host.friends.filter(f=>f.name!==OWNER).map(f=>`<option value="${esc(f.name)}">`).join("")}</datalist></label>
    <div class="foot"><button class="btn sec" data-do="cancel">Abbrechen</button><button class="btn" id="w-go" hidden>Weiter</button></div>`,s=>{
      const n=s.querySelector("#w-name"),i=n.querySelector("input"),g=s.querySelector("#w-go"),go=()=>{if(i.value.trim())closeSheet(i.value.trim())};
      s.querySelector("#w-me").onclick=()=>closeSheet(OWNER);
      s.querySelector("#w-other").onclick=()=>{n.hidden=g.hidden=false;i.focus()};
      g.onclick=go;i.onkeydown=e=>{if(e.key==="Enter")go()}});
  if(!who)return;
  if(!await act("invite",{friend:who===OWNER?"":who,ttl_s:900}))return;
  const before=S.host.friends.reduce((n,f)=>n+f.devices.length,0);
  let timer;
  await sheet(`<h2>PIN eingeben</h2><p class="muted">Auf dem anderen Gerät: <b>Zenview → Computer</b>. Im selben Netzwerk erscheint <b>${esc(S.host.host_name)}</b> dort von selbst; sonst schick die Einladung.</p>
    <div id="pinbox">${pinHTML()}</div><div class="small muted center" id="pinleft"></div>
    <div class="foot"><button class="btn sec" data-do="cancel">Fertig</button><span class="grow"></span><button class="btn" id="inv-copy">Einladung kopieren</button></div>`,s=>{
      s.querySelector("#inv-copy").onclick=()=>{if(S.host.invite)copyText(inviteText(),"Einladung kopiert")};
      timer=setInterval(()=>{
        const i=S.host.invite,now=S.host.friends.reduce((n,f)=>n+f.devices.length,0);
        if(now>before){toast("Gerät ist gekoppelt");return closeSheet(true)}
        if(!i){if(!S.host.pending.length)s.querySelector("#pinleft").textContent="PIN abgelaufen oder verbraucht";return}
        s.querySelector("#pinleft").textContent=`gilt noch ${Math.ceil(i.expires_in_s/60)} min · ${i.attempts_left} Versuche`;
      },500)});
  clearInterval(timer);
  if(S.host.invite)act("invite/cancel",{});
};
