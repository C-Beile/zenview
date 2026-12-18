"use strict";
/* Tab „Verbinden“: gekoppelte Hosts, Schnellstart, Koppeln, Gerätename. */
function renderConnect(){
  const s=S;
  const defMon=+(((s.client_settings.find(e=>e.key==="monitor")||{}).value)||0);
  const hostRow=x=>{
    const mons=x.monitors||[];
    const monHtml=mons.length?`<div class="mons" style="margin:12px 0 2px">${monCards(mons,{pick:true,sel:defMon})}</div>`
      :`<div class="small muted" style="margin-top:10px">Die Bildschirme dieses Hosts erscheinen hier nach der ersten Verbindung.</div>`;
    return `<div class="hostcard"><div class="host">${ava(x.name)}
    <div class="grow"><b style="font-size:15px">${esc(x.name)}</b><div class="small muted" style="word-break:break-all">${x.recent?"zuletzt "+ago(x.recent.at_unix)+" · ":""}${esc(x.addr||"keine Adresse")}</div></div>
    <button class="btn" data-connect="${esc(x.name)}">Verbinden</button>
    ${mons.length>1?`<button class="btn sec" data-all="${esc(x.name)}" title="Alle ${mons.length} Bildschirme in eigenen Fenstern öffnen">Alle</button>`:""}
    <button class="btn sec icon" data-forget="${esc(x.name)}" title="Host entfernen">✕</button></div>${monHtml}</div>`};
  $("#hosts").innerHTML=s.client.hosts.length?s.client.hosts.map(hostRow).join(""):`<div class="empty">Noch kein Host gekoppelt – unten kannst du einen koppeln.</div>`;

  // Schnellstart: zuletzt verbundener Host, ein Klick
  const qh=s.client.hosts.find(x=>x.recent),qc=$("#quick-card");
  if(qh){
    const r=qh.recent;
    qc.style.display="block";
    qc.innerHTML=`<div class="quick">${ava(qh.name)}<div class="grow"><div class="small muted">Weiter wo du warst</div><h2>${esc(qh.name)}</h2><div class="small muted">zuletzt ${ago(r.at_unix)}${r.all?" · alle Bildschirme":(r.monitor!=null?" · Monitor "+(r.monitor+1):"")}</div></div>
      <button class="btn big" id="quick-go">Verbinden</button>${(qh.monitors||[]).length>1?`<button class="btn sec big" id="quick-all">Alle Bildschirme</button>`:""}</div>`;
    $("#quick-go").onclick=async e=>{e.target.disabled=true;await act("client/connect",{name:qh.name,monitor:r.all?null:r.monitor,all:!!r.all},"Öffne Fenster …");e.target.disabled=false};
    const qa=$("#quick-all");if(qa)qa.onclick=()=>act("client/connect",{name:qh.name,all:true},"Öffne alle Bildschirme …");
  }else qc.style.display="none";

  document.querySelectorAll("[data-connect]").forEach(b=>b.onclick=async()=>{b.disabled=true;await act("client/connect",{name:b.dataset.connect},"Öffne Fenster …");b.disabled=false});
  document.querySelectorAll("[data-all]").forEach(b=>b.onclick=()=>act("client/connect",{name:b.dataset.all,all:true},"Öffne alle Bildschirme …"));
  document.querySelectorAll(".hostcard").forEach(card=>{const name=card.querySelector("[data-connect]").dataset.connect;
    card.querySelectorAll("[data-mon]").forEach(m=>m.onclick=()=>act("client/connect",{name,monitor:+m.dataset.mon},"Monitor "+(+m.dataset.mon+1)+" öffnet …"))});
  document.querySelectorAll("[data-forget]").forEach(b=>b.onclick=()=>{if(confirm("Host „"+b.dataset.forget+"“ entfernen? Danach musst du neu koppeln."))act("client/forget",{name:b.dataset.forget},"Entfernt")});
  if(document.activeElement!==$("#dev-name"))$("#dev-name").value=s.client.name;
}

$("#pair-go").onclick=async()=>{
  const b=$("#pair-go");b.disabled=true;$("#pair-note").textContent="Koppeln … (der Host muss ggf. noch bestätigen, bis zu 100 s)";
  try{const r=await api("client/pair",{addr:$("#pair-addr").value,pin:$("#pair-pin").value});
    toast("Gekoppelt mit „"+r.host+"“");$("#pair-note").textContent="";$("#pair-pin").value="";$("#pair-addr").value="";await refresh()}
  catch(e){toast(e.message,true);$("#pair-note").textContent=e.message}
  b.disabled=false};
$("#dev-rename").onclick=()=>act("client/rename",{name:$("#dev-name").value},"Gerätename gespeichert (gilt für neue Kopplungen)");
