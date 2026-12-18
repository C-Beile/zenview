"use strict";
/* Grundbausteine: Token, API-Aufruf, Hinweise, kleine Helfer. */
const TOKEN=(location.hash||"").slice(1)||sessionStorage.getItem("zv")||"";
if(TOKEN){sessionStorage.setItem("zv",TOKEN);history.replaceState(null,"",location.pathname)}
const $=s=>document.querySelector(s);
const esc=s=>String(s).replace(/[&<>"']/g,c=>({"&":"&amp;","<":"&lt;",">":"&gt;",'"':"&quot;","'":"&#39;"}[c]));
let S=null,typing=false,dead=false;

async function api(path,body){
  const r=await fetch("/api/"+path,{method:body===undefined?"GET":"POST",headers:{"X-Zenview-Token":TOKEN,"Content-Type":"application/json"},body:body===undefined?undefined:JSON.stringify(body)});
  let j={};try{j=await r.json()}catch(e){}
  if(!r.ok)throw new Error(j.error||("Fehler "+r.status));
  return j;
}
function toast(msg,bad){const t=$("#toast");t.textContent=msg;t.className="show"+(bad?" err":"");clearTimeout(toast.t);toast.t=setTimeout(()=>t.className="",bad?5200:2600)}
async function act(path,body,okmsg){try{const r=await api(path,body);if(okmsg)toast(okmsg);await refresh();return r}catch(e){toast(e.message,true);await refresh().catch(()=>{});return null}}
async function refresh(){S=await api("state");render()}

/* innerHTML nur setzen, wenn sich der Inhalt wirklich geändert hat: Die Oberfläche fragt jede Sekunde ab; würde sie
   jedes Mal neu zeichnen, ginge ein Klick verloren (Knopf wird zwischen Drücken und Loslassen ausgetauscht). */
function setHTML(el,html){if(el._html===html)return false;el._html=html;el.innerHTML=html;return true}
Object.defineProperty(Element.prototype,"html",{set(v){setHTML(this,v)}});
/* Knöpfe in erzeugtem HTML: data-do statt onclick (die Content-Security-Policy erlaubt keine Inline-Handler). */
document.addEventListener("click",e=>{
  const b=e.target.closest("[data-do]");if(!b)return;
  const d=b.dataset.do,id=+b.dataset.id;
  if(d==="allow")act("decide",{number:id,allow:true});
  else if(d==="deny")act("decide",{number:id,allow:false});
  else if(d==="kick")act("kick",{},"Getrennt");
  else if(d==="copy-link"&&S&&S.link)copyText(S.link.address);
});
function gotoTab(t){
  document.querySelectorAll("#nav button").forEach(x=>x.classList.toggle("on",x.dataset.t===t));
  document.querySelectorAll("section").forEach(s=>s.classList.toggle("on",s.id==="t-"+t));
}
document.querySelectorAll("#nav button").forEach(b=>b.onclick=()=>gotoTab(b.dataset.t));

function ava(n){return `<div class="ava">${esc((String(n)[0]||"?").toUpperCase())}</div>`}
function ago(u){if(!u)return"noch nie";const d=Math.max(0,Date.now()/1000-u);if(d<90)return"gerade eben";if(d<5400)return"vor "+Math.round(d/60)+" min";if(d<172800)return"vor "+Math.round(d/3600)+" h";return"vor "+Math.round(d/86400)+" Tagen"}
function tog(id,label,checked,disabled){return `<label class="tog"><input type="checkbox" ${checked?"checked":""} ${disabled?"disabled":""} data-k="${id}"><span>${label}</span></label>`}
function copyText(t){(navigator.clipboard?navigator.clipboard.writeText(t):Promise.reject()).then(()=>toast("Kopiert"),()=>{const a=document.createElement("textarea");a.value=t;document.body.appendChild(a);a.select();try{document.execCommand("copy");toast("Kopiert")}catch(e){toast("Kopieren nicht möglich",true)}a.remove()})}

/* Monitor-Karten. opts: pick (klickbar), sel (gewählter Index), live (gestreamter Index), remove (Entfernen-Knopf bei virtuellen) */
function monCards(list,opts){
  opts=opts||{};
  return list.map(m=>{const i=m.index,hz=m.hz||m.refresh_hz,v=!!m.virt;
    return `<div class="mon ${v?"virt":""} ${opts.pick?"pick":""} ${opts.sel===i?"sel":""}" ${opts.pick?`data-mon="${i}" title="Diesen Bildschirm streamen"`:""}>
      ${opts.live===i?'<span class="live">LIVE</span>':""}
      <div class="scr">${i+1}</div><div class="lbl">${v?"Virtuell":"Monitor"} ${i+1}</div><div class="sub2">${m.width}×${m.height}${hz?` · ${hz} Hz`:""}</div></div>`}).join("");
}
