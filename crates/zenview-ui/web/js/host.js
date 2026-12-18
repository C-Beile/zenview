"use strict";
/* Tab „Hosten“: Status, Bildschirme, Internet-Zugang, Ton, Einladung, Ereignisse. */
function renderHost(){
  const s=S,h=s.host;
  $("#host-unavail").style.display=s.host_available?"none":"block";
  $("#host-dot").className="dot "+(h.session?"on":(h.hosting_enabled&&s.host_available?"warn":"bad"));
  $("#host-title").textContent=h.host_name;
  $("#host-addr").html=`Port ${s.host_port} (TCP+UDP)`;
  $("#host-error").style.display=s.host_error?"block":"none";
  if(s.host_error)$("#host-error-msg").textContent=s.host_error+" – Freunde können sich deshalb NICHT verbinden.";
  if(document.activeElement!==$("#host-on"))$("#host-on").checked=h.hosting_enabled;
  renderMonitors();renderAudio();renderReady();renderReach();renderSetup();
  $("#friend-names").html=h.friends.map(f=>`<option value="${esc(f.name)}">`).join("");
  const inv=h.invite;
  $("#qb-copy").disabled=!inv;
  $("#invite-form").style.display=inv?"none":"flex";$("#invite-box").style.display=inv?"block":"none";
  if(inv){$("#inv-pin").textContent=inv.pin;$("#inv-for").textContent=inv.friend;$("#inv-left").textContent=inv.expires_in_s;$("#inv-att").textContent=inv.attempts_left;
    $("#inv-addr").html=addrLines()}
  const ev=h.events||[];
  $("#events-card").style.display=ev.length?"block":"none";
  $("#events").html=ev.slice().reverse().map(e=>`<div><span class="muted">${new Date(e[0]*1000).toLocaleTimeString()}</span> ${esc(e[1])}</div>`).join("");
}

function renderMonitors(){
  const s=S,mons=s.host_monitors||[];
  $("#mon-card").style.display=s.host_available?"block":"none";
  const nv=mons.filter(m=>m.virt).length;
  $("#mon-sub").textContent=mons.length?`Dieser PC hat ${mons.length-nv} Bildschirm${mons.length-nv===1?"":"e"}${nv?` und ${nv} virtuelle${nv===1?"n":""}`:""}. Freunde können jeden davon ansehen.`:"Bildschirme werden ermittelt …";
  $("#host-mons").html=monCards(mons,{});
  renderVirtual();
}

function renderAudio(){
  const A=S.audio;
  if(!A){$("#audio-box").html="";return}
  const cable=A.cable;
  $("#audio-box").html=(A.outputs.length?`<div class="note ok">Ton: ${A.outputs.length} Ausgabegerät${A.outputs.length>1?"e":""} gefunden – der Mitschnitt nutzt dein Standardgerät.</div>`:`<div class="note warn">Kein Ausgabegerät gefunden – ohne Soundkarte gibt es keinen Ton zum Gast.</div>`)+
    (cable?`<div class="note ok">Mikrofon bereit: Ausgabe auf <b>${esc(cable)}</b>. Wähle in Discord/Teams als Mikrofon das <b>zugehörige Eingabegerät</b> (bei VB-CABLE: „CABLE Output“).</div>`
      :`<div class="note warn">Noch kein virtuelles Audiokabel gefunden – ohne das kann der Gast sein Mikrofon nicht zu deinen Programmen schicken. Installiere z. B. das kostenlose <b>VB-CABLE</b> (vb-audio.com/Cable, braucht einmalig Adminrechte) und starte Zenview neu. Zenview bringt dafür keinen eigenen Treiber mit: ein von Windows akzeptierter Treiber muss von Microsoft signiert werden, das geht nur mit einem Entwicklerkonto. Alternativ trägst du unter Optionen → „Mikrofon-Ausgabe“ den Namen deines Kabels ein.</div>`);
}

function renderReady(){
  const s=S,h=s.host,L=s.link,r=s.reach;
  const net=(L&&L.online)||(r&&(r.upnp==="ok"||r.tailscale_ip));
  const hasDev=h.friends.some(f=>f.devices.length>0);
  const checks=[
    [h.hosting_enabled&&s.host_available&&!s.host_error,"Hosten ist an"],
    [!!net,"Internet-Zugang bereit"],
    [h.friends.length>0||!!h.invite,"Freund eingeladen"],
    [hasDev,"Gerät gekoppelt"]];
  const n=checks.filter(c=>c[0]).length;
  $("#ready-bar").style.width=(n*25)+"%";
  $("#ready-n").textContent=n+" / 4";
  $("#ready-title").textContent=n===4?"Startklar – dein Freund kann sich verbinden":"Startklar-Check";
  $("#ready").html=checks.map(c=>`<div class="chk ${c[0]?"ok":""}">${c[0]?"✓ ":""}${c[1]}</div>`).join("");
}

function addrLines(){
  const s=S,r=s.reach,port=s.host_port,L=[];
  const row=(label,ip,note)=>`<div class="small"><span class="muted">${label}:</span> <b>${esc(ip)}:${port}</b>${note?` <span class="muted">${note}</span>`:""}</div>`;
  if(s.link)L.push(`<div class="small"><span class="muted">Zenview-Netz (empfohlen, überall):</span> <b style="word-break:break-all">${esc(s.link.address)}</b></div>`);
  if(r&&r.public_ip)L.push(row("Aus dem Internet",r.public_ip,r.upnp==="ok"?"(Router-Freigabe aktiv)":"(nur wenn Port im Router weitergeleitet ist)"));
  if(r&&r.tailscale_ip)L.push(row("Mit Tailscale",r.tailscale_ip,"(beide im selben Tailscale-Netz)"));
  const lan=(r&&r.lan_ip)||s.addresses[0];
  if(lan)L.push(row("Im selben WLAN/LAN",lan,""));
  return L.join("")||'<div class="small muted">keine Adresse ermittelt</div>';
}

function renderReach(){
  const s=S,r=s.reach,box=$("#reach-status");
  $("#reach-card").style.display=s.host_available?"block":"none";
  if(!r){box.html="";return}
  const linkOk=s.link&&s.link.online;
  let dot="warn",msg="";
  const L=s.link;
  if(L&&L.online){dot="on";msg=`<b>Zenview-Netz online.</b> Freunde können dich überall erreichen – auch ohne Router-Einstellungen, auch hinter CGNAT. Direkt (Hole-Punching) wenn möglich, sonst über einen Relay.`+(r.cgnat?` <span class="muted">(Dein Anschluss erlaubt keine direkten Verbindungen – das ist hier kein Problem.)</span>`:"")}
  else if(L&&!L.online){dot="warn";msg=`Zenview-Netz startet … (braucht Internet; falls das lange dauert, blockiert eine Firewall oder ein Proxy die Verbindung).`}
  else if(r.cgnat){dot="bad";msg=`<b>Dein Internetanschluss erlaubt keine eingehenden Verbindungen</b> (CGNAT/DS-Lite: dein Router hat nur die Adresse ${esc(r.external_ip)}). Portweiterleitung hilft hier nie. <b>Nutze Tailscale</b> (siehe unten).`}
  else if(r.upnp==="ok"){dot="on";msg=`<b>Bereit:</b> ${esc(r.detail)}. Freunde können sich über deine öffentliche Adresse verbinden.`}
  else if(r.upnp==="searching"){msg="Suche Router …"}
  else{dot=r.tailscale_ip?"on":"warn";msg=esc(r.detail||"Noch nicht geprüft.")}
  box.html=`<div><span class="dot ${dot}"></span>${msg}</div>`+
    (r.tailscale_ip?`<div class="small" style="margin-top:6px"><span class="dot on"></span>Tailscale erkannt – damit klappt es auch hinter CGNAT.</div>`:`<details style="margin-top:8px" class="small" ${r.cgnat&&!linkOk?"open":""}><summary class="muted" style="cursor:pointer">Alternative: Tailscale (kostenloses VPN)</summary>
    <ol class="plain"><li>Du und dein Freund installiert <b>Tailscale</b> (tailscale.com/download) und meldet euch an.</li><li>Lade deinen Freund in dein Tailscale-Netz ein (Admin-Konsole → Users → Invite, oder „Share node“).</li><li>Starte Zenview neu – deine Tailscale-Adresse (100.x.y.z) erscheint hier. Dein Freund koppelt mit <b>dieser</b> Adresse.</li></ol></details>`);
  $("#reach-addrs").html=addrLines();
}

$("#reach-retry").onclick=()=>act("reach/retry",{},"Router wird erneut gefragt …");
$("#reach-lookup").onclick=async()=>{if(!confirm("Zenview fragt jetzt api.ipify.org nach deiner öffentlichen IP-Adresse. Dabei erfährt dieser Dienst deine IP. Fortfahren?"))return;try{const r=await api("reach/lookup",{});toast("Deine öffentliche IP: "+r.ip);await refresh()}catch(e){toast(e.message,true)}};
$("#host-on").onchange=e=>act("host/enable",{flag:e.target.checked});
$("#inv-go").onclick=async()=>{const n=$("#inv-name").value.trim();if(!n)return toast("Bitte einen Namen eingeben",true);const r=await act("invite",{friend:n,ttl_s:+$("#inv-ttl").value});if(r)$("#inv-name").value=""};
$("#qb-copy").onclick=()=>{const i=S.host.invite;if(!i)return;const r=S.reach,a=S.link?S.link.address:((r&&r.public_ip)||(r&&r.lan_ip)||S.addresses[0]||"")+":"+S.host_port;
  copyText(`Zenview-Einladung von ${S.host.host_name}\nAdresse: ${a}\nPIN: ${i.pin}\n(PIN gilt ${Math.ceil(i.expires_in_s/60)} Min.; in Zenview: Verbinden → Neuen Host koppeln)`)};
$("#inv-cancel").onclick=()=>act("invite/cancel",{});

/* Schnellleiste oben im Tab „Hosten“ (bleibt beim Scrollen sichtbar) */
$("#qb-new").onclick=()=>{$("#inv-card").scrollIntoView({behavior:"smooth",block:"center"});const n=$("#inv-name");if(n&&n.offsetParent)setTimeout(()=>n.focus(),250)};
$("#qb-friends").onclick=()=>$("#friends-card").scrollIntoView({behavior:"smooth",block:"start"});
