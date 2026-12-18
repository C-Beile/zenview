"use strict";
/* Freunde & Geräte (Host-Verwaltung) und die Banner für Rückfragen/aktive Sitzung. */
function renderBanners(){
  const h=S.host;
  setHTML($("#hdrstate"),h.session?`<span class="dot on"></span>${esc(h.session.friend)} verbunden`:(h.hosting_enabled&&S.host_available?`<span class="dot warn"></span>bereit`:""));
  let b="";
  for(const p of h.pending){
    b+=`<div class="banner"><div class="in row sp"><div><b>${esc(p.friend)}</b> (${esc(p.device)}) möchte ${p.kind==="pair"?"dieses neue Gerät koppeln":"sich jetzt verbinden"}.<span class="muted small"> (noch ca. <span class="cd"></span> s)</span></div>
      <div class="row"><button class="btn" data-do="allow" data-id="${p.id}">Zulassen</button><button class="btn sec" data-do="deny" data-id="${p.id}">Ablehnen</button></div></div></div>`;
  }
  if(h.session){
    b+=`<div class="banner sess"><div class="in row sp"><div><span class="live">LIVE</span><b>${esc(h.session.friend)}</b> (${esc(h.session.device)}) ist mit diesem PC verbunden · <span id="sess-time"></span></div>
      <button class="btn bad" data-do="kick">Trennen</button></div></div>`;
  }
  /* Das Banner wird nur neu gezeichnet, wenn sich etwas Wesentliches ändert; die tickenden Zahlen werden einzeln gesetzt. */
  setHTML($("#banners"),b);
  document.querySelectorAll("#banners .cd").forEach((el,i)=>{el.textContent=Math.max(0,90-h.pending[i].age_s)});
  const t=$("#sess-time");if(t&&h.session)t.textContent=Math.floor(h.session.seconds/60)+":"+String(h.session.seconds%60).padStart(2,"0");
}

function renderFriends(){
  const h=S.host;
  if(!h.friends.length){$("#friends").html=`<div class="empty">Noch keine Freunde. Erstelle oben eine Einladung.</div>`;return}
  $("#friends").html=h.friends.map(f=>{
    const q=esc(f.name);
    return `<div class="friend ${f.blocked?"blocked":""}" data-f="${q}">
      <div class="row sp"><div class="row">${ava(f.name)}<div><b style="font-size:15px">${q}</b> ${f.blocked?'<span class="tag bad">gesperrt</span>':""} <span class="small muted">${f.devices.length}/${f.max_devices} Geräte</span></div></div>
        <div class="row"><button class="btn sec small" data-act="blocked">${f.blocked?"Entsperren":"Sperren"}</button><button class="btn sec small" data-act="remove">Freund entfernen</button></div></div>
      <div class="row" style="margin-top:10px;gap:18px">${tog("allow_input","Tastatur/Maus",f.allow_input)}${tog("allow_gamepad","Gamepad",f.allow_gamepad)}${tog("ask_each_time","Jedes Mal fragen",f.ask_each_time)}
        <label class="small muted">max. Geräte <select data-k="max_devices">${[1,2,3,4,5,8,10].map(n=>`<option ${n===f.max_devices?"selected":""}>${n}</option>`).join("")}</select></label></div>
      ${f.devices.map(d=>`<div class="dev" data-d="${esc(d.id)}"><span class="dot ${d.online?"on":(d.blocked?"bad":"")}"></span><div class="grow"><b>${esc(d.name)}</b> ${d.blocked?'<span class="tag bad">gesperrt</span>':""}${d.online?'<span class="tag ok">verbunden</span>':""}
        <div class="small muted">zuletzt ${ago(d.last_seen_unix)} · ID ${esc(d.id.slice(0,12))}…</div></div>
        <button class="btn sec small" data-dact="block">${d.blocked?"Entsperren":"Sperren"}</button><button class="btn sec small" data-dact="remove">Entfernen</button></div>`).join("")||'<div class="small muted" style="margin-top:8px">Noch kein Gerät gekoppelt.</div>'}
    </div>`}).join("");
  document.querySelectorAll(".friend").forEach(el=>{
    const name=el.dataset.f,f=S.host.friends.find(x=>x.name===name);
    el.querySelectorAll("input[data-k]").forEach(i=>i.onchange=()=>act("friend",{friend:name,key:i.dataset.k,flag:i.checked}));
    el.querySelectorAll("select[data-k]").forEach(i=>{i.onchange=()=>{typing=false;act("friend",{friend:name,key:"max_devices",number:+i.value})};i.onfocus=()=>typing=true;i.onblur=()=>typing=false});
    el.querySelectorAll("[data-act]").forEach(b=>b.onclick=()=>{
      if(b.dataset.act==="blocked")act("friend",{friend:name,key:"blocked",flag:!f.blocked});
      else if(confirm(name+" und alle Geräte entfernen? Danach kommt niemand von ihnen mehr herein."))act("friend/remove",{friend:name},"Entfernt")});
    el.querySelectorAll(".dev").forEach(dv=>{const id=dv.dataset.d,d=f.devices.find(x=>x.id===id);
      dv.querySelector("[data-dact=block]").onclick=()=>act("device/block",{id,flag:!d.blocked});
      dv.querySelector("[data-dact=remove]").onclick=()=>{if(confirm("Gerät „"+d.name+"“ entfernen?"))act("device/remove",{id},"Entfernt")}});
  });
}
