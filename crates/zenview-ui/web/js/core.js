"use strict";
/* Grundbausteine: Token, API-Aufruf, Hinweise, Dialoge, kleine Helfer. */
const TOKEN=(location.hash||"").slice(1)||sessionStorage.getItem("zv")||"";
if(TOKEN){sessionStorage.setItem("zv",TOKEN);history.replaceState(null,"",location.pathname)}
const $=s=>document.querySelector(s);
const esc=s=>String(s??"").replace(/[&<>"']/g,c=>({"&":"&amp;","<":"&lt;",">":"&gt;",'"':"&quot;","'":"&#39;"}[c]));
let S=null,dead=false;
const isMac=()=>S&&S.platform==="mac";
const thisName=()=>isMac()?"Dieser Mac":"Dieser PC";

async function api(path,body){
  const r=await fetch("/api/"+path,{method:body===undefined?"GET":"POST",headers:{"X-Zenview-Token":TOKEN,"Content-Type":"application/json"},body:body===undefined?undefined:JSON.stringify(body)});
  let j={};try{j=await r.json()}catch(e){}
  if(!r.ok)throw new Error(j.error||("Fehler "+r.status));
  return j;
}
function toast(msg,bad){const t=$("#toast");t.textContent=msg;t.className="show"+(bad?" err":"");clearTimeout(toast.t);toast.t=setTimeout(()=>t.className="",bad?5200:2400)}
async function act(path,body,okmsg){try{const r=await api(path,body);if(okmsg)toast(okmsg);await refresh();return r}catch(e){toast(e.message,true);await refresh().catch(()=>{});return null}}
async function refresh(){S=await api("state");render()}

/* innerHTML nur setzen, wenn sich der Inhalt wirklich geändert hat: Die Oberfläche fragt jede Sekunde ab; würde sie
   jedes Mal neu zeichnen, ginge ein Klick verloren (Knopf wird zwischen Drücken und Loslassen ausgetauscht).
   Ein offenes Eingabefeld wird nie unter den Fingern weggezogen. */
function setHTML(el,html){
  if(el._html===html)return false;
  const a=document.activeElement;
  if(el.contains(a)&&(a.tagName==="SELECT"||(a.tagName==="INPUT"&&a.type!=="checkbox")))return false;
  el._html=html;el.innerHTML=html;return true}

/* Klicks: Knöpfe tragen data-do="name" (die Content-Security-Policy erlaubt keine Inline-Handler). */
const DO={};
document.addEventListener("click",async e=>{
  const b=e.target.closest("[data-do]");if(!b||b.disabled)return;
  const f=DO[b.dataset.do];if(!f)return;
  e.preventDefault();
  if(b.tagName==="BUTTON"){b.disabled=true;try{await f(b.dataset,b)}finally{b.disabled=false}}else f(b.dataset,b);
});
/* Schalter und Auswahlfelder: data-ch="name" */
const CH={};
document.addEventListener("change",e=>{const i=e.target.closest("[data-ch]");if(i&&CH[i.dataset.ch])CH[i.dataset.ch](i.type==="checkbox"?i.checked:i.value.trim(),i.dataset,i)});

/* Dialog. `done(wert)` schließt ihn; Esc, Klick daneben und „Abbrechen“ liefern null. */
let sheetDone=null;
function sheet(html,onOpen){
  return new Promise(res=>{
    if(sheetDone)sheetDone(null);
    const m=$("#modal"),s=m.firstElementChild,back=document.activeElement;
    s._html="";s.innerHTML=html;m.hidden=false;
    sheetDone=v=>{sheetDone=null;m.hidden=true;s.innerHTML="";if(back&&back.focus)back.focus();res(v)};
    const f=s.querySelector("[autofocus]")||s.querySelector("button");if(f)f.focus();
    if(onOpen)onOpen(s);
  });
}
const closeSheet=v=>{if(sheetDone)sheetDone(v)};
$("#modal").addEventListener("mousedown",e=>{if(e.target.id==="modal")closeSheet(null)});
document.addEventListener("keydown",e=>{if(e.key==="Escape")closeSheet(null)});
DO.cancel=()=>closeSheet(null);
DO.ok=()=>closeSheet(true);
const ask=(title,text,yes,bad)=>sheet(`<h2>${esc(title)}</h2><div class="muted">${text}</div><div class="foot"><button class="btn sec" data-do="cancel">Abbrechen</button><button class="btn ${bad?"bad":""}" data-do="ok">${esc(yes)}</button></div>`);

function gotoTab(t){
  document.querySelectorAll("#nav button").forEach(x=>x.classList.toggle("on",x.dataset.t===t));
  document.querySelectorAll("section").forEach(s=>s.classList.toggle("on",s.id==="t-"+t));
  scrollTo(0,0);
}
document.querySelectorAll("#nav button").forEach(b=>b.onclick=()=>gotoTab(b.dataset.t));

function ago(u){if(!u)return"";const d=Math.max(0,Date.now()/1000-u);if(d<90)return"gerade eben";if(d<5400)return"vor "+Math.round(d/60)+" min";if(d<172800)return"vor "+Math.round(d/3600)+" h";return"vor "+Math.round(d/86400)+" Tagen"}
const sw=(ch,on,data)=>`<label class="sw"><input type="checkbox" data-ch="${ch}" ${on?"checked":""} ${data||""}><i></i></label>`;
function copyText(t,msg){(navigator.clipboard?navigator.clipboard.writeText(t):Promise.reject()).then(()=>toast(msg||"Kopiert"),()=>{const a=document.createElement("textarea");a.value=t;document.body.appendChild(a);a.select();try{document.execCommand("copy");toast(msg||"Kopiert")}catch(e){toast("Kopieren nicht möglich",true)}a.remove()})}
const ICON={
  windows:'<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6"><rect x="3" y="4" width="18" height="12" rx="2"/><path d="M8 20h8M12 16v4" stroke-linecap="round"/></svg>',
  mac:'<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6"><rect x="4.5" y="5" width="15" height="10.5" rx="1.8"/><path d="M2.5 18.5h19" stroke-linecap="round" stroke-width="2"/></svg>'};
const icon=os=>ICON[os==="mac"?"mac":"windows"];
const clientSetting=k=>((S.client_settings.find(e=>e.key===k)||{}).value);
const hostSetting=k=>((S.host_settings.find(e=>e.key===k)||{}).value);
