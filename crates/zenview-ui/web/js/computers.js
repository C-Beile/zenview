"use strict";
/* Bereich „Computer“: gekoppelte Computer, im Netzwerk gefundene, Hinzufügen. */
function renderComputers(){
  const list=S.client.hosts;
  const card=x=>{
    const mons=x.monitors||[],n=esc(x.name);
    const where=x.near?'<span class="dot on"></span>im Netzwerk':x.recent?"zuletzt "+ago(x.recent.at_unix):"noch nie verbunden";
    const screens=mons.length>1?`<div class="screens">${mons.map(m=>`<button class="scr ${m.virt?"virt":""}" data-do="open" data-name="${n}" data-mon="${m.index}" title="Nur diesen Bildschirm öffnen (${m.width}×${m.height})">${m.index+1}</button>`).join("")}<button class="scr wide" data-do="open" data-name="${n}" data-all="1">Alle</button></div>`:"";
    return `<div class="pc ${x.near?"near":""}"><button class="more" data-do="hostmenu" data-name="${n}" title="Mehr">⋯</button>
      <div class="pcicon">${icon(x.os)}</div><b class="name">${n}</b><div class="small muted">${where}</div>${screens}
      <button class="btn big" data-do="open" data-name="${n}">Verbinden</button></div>`};
  setHTML($("#hosts"),list.length?`<div class="grid">${list.map(card).join("")}</div>`
    :`<div class="empty"><div class="pcicon">${icon("windows")}</div><h2>Noch kein Computer</h2>
      <p>Starte Zenview auf dem Computer, den du steuern willst, und klicke dort auf<br><b>Dieser PC / Dieser Mac → ＋ Gerät zulassen</b>. Dann hier auf „Hinzufügen“.</p></div>`);
  setHTML($("#lan"),S.lan.length?`<h3>Im Netzwerk gefunden</h3><div class="list">${S.lan.map(f=>`<div class="item"><span class="ic">${icon(f.os)}</span><div class="grow"><b>${esc(f.name)}</b><div class="small muted">${esc(f.addr)}</div></div><button class="btn sec" data-do="pairlan" data-addr="${esc(f.addr)}" data-name="${esc(f.name)}">Koppeln</button></div>`).join("")}</div>`:"");
}

DO.open=d=>{
  const r=(S.client.hosts.find(h=>h.name===d.name)||{}).recent;
  const mon=d.mon!==undefined?+d.mon:(!d.all&&r?r.monitor:null);
  return act("client/connect",{name:d.name,monitor:mon,all:!!d.all||(d.mon===undefined&&!!(r&&r.all))},"Verbinde mit "+d.name+" …");
};
DO.hostmenu=async d=>{
  const h=S.client.hosts.find(x=>x.name===d.name);if(!h)return;
  const r=await sheet(`<h2>${esc(h.name)}</h2><div class="kv"><span>Adresse</span><b>${esc(h.addr||"–")}</b><span>Von unterwegs</span><b>${h.anywhere?"erreichbar":"nur im eigenen Netzwerk (wird nach der ersten Verbindung ergänzt)"}</b></div>
    <div class="foot"><button class="btn bad" data-do="ok">Entfernen</button><span class="grow"></span><button class="btn sec" data-do="cancel">Schließen</button></div>`);
  if(r&&await ask("„"+h.name+"“ entfernen?","Zum Verbinden musst du den Computer danach neu koppeln.","Entfernen",true))await act("client/forget",{name:h.name},"Entfernt");
};

/* Aus einem eingefügten Text Adresse und PIN heraussuchen. */
function parseInvite(t){
  const link=/zv:[0-9a-f]{40,}(@[^\s]+)?/i.exec(t),ip=/\b(\d{1,3}(?:\.\d{1,3}){3}(?::\d{2,5})?)\b/.exec(t);
  const pin=/PIN\D{0,3}(\d{6})\b/i.exec(t)||/(?:^|\s)(\d{6})(?:\s|$)/.exec(t);
  return{addr:link?link[0]:ip?ip[1]:"",pin:pin?pin[1]:""};
}
async function pairSheet(addr,name){
  const near=()=>S.lan.map(f=>`<button class="pick" type="button" data-addr="${esc(f.addr)}" data-name="${esc(f.name)}"><span class="ic">${icon(f.os)}</span>${esc(f.name)}</button>`).join("");
  await sheet(`<h2>${name?esc(name)+" koppeln":"Computer hinzufügen"}</h2>
    <p class="muted">Klicke auf dem anderen Computer in Zenview auf <b>Dieser PC / Dieser Mac → ＋ Gerät zulassen</b>. Dort erscheint eine PIN.</p>
    ${name?"":`<div class="picks">${near()}</div><label class="fld">Adresse oder ganze Einladung einfügen<input id="p-addr" autocomplete="off" spellcheck="false" placeholder="zv:…  oder  192.168.1.20"></label>`}
    <label class="fld">PIN<input id="p-pin" class="pinin" inputmode="numeric" maxlength="6" autocomplete="off" placeholder="––––––" ${name?"autofocus":""}></label>
    <div class="err small" id="p-err"></div>
    <div class="foot"><button class="btn sec" data-do="cancel">Abbrechen</button><button class="btn" id="p-go" disabled>Koppeln</button></div>`,s=>{
    const a=s.querySelector("#p-addr"),p=s.querySelector("#p-pin"),go=s.querySelector("#p-go"),err=s.querySelector("#p-err");
    const val=()=>a?(parseInvite(a.value).addr||a.value.trim()):addr;
    const check=()=>go.disabled=!(val()&&/^\d{6}$/.test(p.value));
    p.oninput=()=>{p.value=p.value.replace(/\D/g,"").slice(0,6);check()};
    if(a)a.oninput=()=>{const x=parseInvite(a.value);if(x.pin)p.value=x.pin;check();if(x.addr&&!x.pin)p.focus()};
    s.querySelectorAll(".pick").forEach(b=>b.onclick=()=>{a.value=b.dataset.addr;s.querySelectorAll(".pick").forEach(x=>x.classList.toggle("on",x===b));check();p.focus()});
    const run=async()=>{
      go.disabled=true;err.textContent="";go.textContent="Koppeln …";
      try{const r=await api("client/pair",{addr:val(),pin:p.value});closeSheet(true);toast("„"+r.host+"“ ist bereit");gotoTab("computers");await refresh()}
      catch(e){err.textContent=e.message;go.textContent="Koppeln";go.disabled=false;p.select()}
    };
    go.onclick=run;s.onkeydown=e=>{if(e.key==="Enter"&&!go.disabled)run()};
  });
}
$("#add").onclick=()=>pairSheet();
DO.pairlan=d=>{pairSheet(d.addr,d.name)};
