"use strict";
/* Zusammenbau: alles zeichnen, Info-Tab füllen, Aktualisierungsschleife. */
function render(){
  $("#ver").textContent="v"+S.version;$("#cfgdir").textContent=S.config_dir;
  renderBanners();
  renderConnect();
  renderHost();
  if(!typing)renderFriends();
  renderSettings("#cs",S.client_settings,"settings/client",false);
  renderSettings("#hs",S.host_settings,"settings/host",true);
  if($("#help-q").value)renderHelp();
}
$("#quit").onclick=async()=>{if(confirm("Zenview beenden? Laufende Verbindungen werden getrennt.")){try{await api("quit",{})}catch(e){}document.body.innerHTML='<div style="padding:60px;text-align:center" class="muted">Zenview wurde beendet. Du kannst dieses Fenster schließen.</div>';dead=true}};

async function loop(){
  while(!dead){
    try{await refresh()}
    catch(e){if(!dead)$("#hdrstate").innerHTML='<span class="dot bad"></span>keine Verbindung zu Zenview'}
    await new Promise(r=>setTimeout(r,1000));
  }
}
loop();
