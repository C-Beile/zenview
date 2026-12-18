"use strict";
/* Akzentfarbe: beliebige Farbe, Hintergründe nehmen den Farbton an. Rechnet wie zenview-proto/src/theme.rs. */
const BASE={bg:[14,13,20],surface:[22,20,31],card:[31,28,44],cardHot:[43,38,63],line:[50,45,72],mute:[134,128,158]},ACC0=[124,92,196];
function toHsl([r,g,b]){r/=255;g/=255;b/=255;const mx=Math.max(r,g,b),mn=Math.min(r,g,b),l=(mx+mn)/2;
  if(Math.abs(mx-mn)<1e-6)return[0,0,l];const d=mx-mn,s=l>0.5?d/(2-mx-mn):d/(mx+mn);
  let h=mx===r?(((g-b)/d)%6+6)%6:mx===g?(b-r)/d+2:(r-g)/d+4;return[h*60,s,l]}
function fromHsl(h,s,l){const c=(1-Math.abs(2*l-1))*s,hp=(((h%360)+360)%360)/60,x=c*(1-Math.abs(hp%2-1));
  const t=[[c,x,0],[x,c,0],[0,c,x],[0,x,c],[x,0,c],[c,0,x]][Math.floor(hp)]||[c,0,x],m=l-c/2;
  return t.map(v=>Math.min(255,Math.max(0,Math.round((v+m)*255))))}
const normAccent=c=>{const[h,s,l]=toHsl(c);return fromHsl(h,s,Math.min(0.68,Math.max(0.40,l)))};
const hex2=c=>"#"+c.map(v=>v.toString(16).padStart(2,"0")).join("");
const unhex=s=>{const m=/^#?([0-9a-f]{6})$/i.exec(s||"");if(!m)return null;const v=parseInt(m[1],16);return[v>>16&255,v>>8&255,v&255]};
function applyAccent(hex){
  const a=unhex(hex)||ACC0,acc=normAccent(a),r=document.documentElement.style;
  const same=acc.join()===ACC0.join(),delta=toHsl(acc)[1]<0.08?0:toHsl(acc)[0]-toHsl(ACC0)[0];
  const rot=c=>same?c:fromHsl(toHsl(c)[0]+delta,toHsl(c)[1],toHsl(c)[2]);
  const set=(k,c)=>r.setProperty(k,hex2(c));
  set("--bg",rot(BASE.bg));set("--surface",rot(BASE.surface));set("--card",rot(BASE.card));set("--card-hot",rot(BASE.cardHot));
  set("--line",rot(BASE.line));set("--mute",rot(BASE.mute));set("--accent",acc);
  set("--accent-dim",same?[74,56,120]:acc.map(v=>Math.round(v*0.6)));
  return hex2(acc);
}
