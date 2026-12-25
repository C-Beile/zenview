"use strict";
/* Zusammenbau und Aktualisierungsschleife. */
function render(){
  renderBanners();renderComputers();renderThis();renderSettings();
  const h=S.host;
  setHTML($("#state"),!S.host_available?"":h.session?'<span class="dot on"></span>jemand ist verbunden':h.hosting_enabled?"":'<span class="dot"></span>Fernzugriff aus');
}
async function loop(){
  while(!dead){
    try{await refresh()}catch(e){if(!dead)setHTML($("#state"),'<span class="dot bad"></span>keine Verbindung zu Zenview')}
    await new Promise(r=>setTimeout(r,1000));
  }
}
loop();
