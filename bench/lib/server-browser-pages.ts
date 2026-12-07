/**
 * The made-up pages `bench/server-browser.ts` serves, for any bench of the
 * server browser: no real site, no account. Every page but `geometry` shows two
 * witness squares whose colours count the input it got (`window.__bump`).
 */
export type PageName = 'text' | 'form' | 'anim' | 'video' | 'scripts' | 'wide';

export const WITNESS = `<style>.bench-w{position:fixed;top:1vw;width:5vw;height:5vw;z-index:2147483647;pointer-events:none}#bench-a{left:1vw}#bench-b{left:6.5vw}</style>
<div class=bench-w id=bench-a></div><div class=bench-w id=bench-b></div>
<script>(()=>{const P=['#000000','#ffffff','#ff0000','#00c000','#0000ff','#ffff00','#00ffff','#ff00ff','#ff8000','#8000ff','#808080','#006060'];
let w=0;const ev=window.__ev=[];const a=document.getElementById('bench-a'),b=document.getElementById('bench-b');
const show=()=>{a.style.background=P[Math.floor(w/12)%12];b.style.background=P[w%12]};
window.__bump=(type,x)=>{w=(w+1)%144;show();const e={type,w,at:Date.now(),x,y:scrollY,sx:scrollX};ev.push(e);if(ev.length>6000)ev.splice(0,3000);if(type==='tick')e.raf=e.at;else requestAnimationFrame(()=>{e.raf=Date.now()})};
show();let n=0,since=performance.now();window.__fps=0;(function t(){n++;const now=performance.now();if(now-since>=1000){window.__fps=n*1000/(now-since);n=0;since=now}if(window.__tick)__bump('tick');requestAnimationFrame(t)})();
addEventListener('click',()=>__bump('click'),true);addEventListener('scroll',()=>__bump('scroll'),true);addEventListener('input',()=>__bump('input'),true);
addEventListener('mousemove',e=>{if(e.buttons&1)__bump('drag',e.clientX)},true);})()</script>`;
const VOCABULARY = 'le la les un une des du de et à au aux en dans sur sous avec sans pour par entre vers chez maison jardin rivière montagne ville village route chemin soleil nuit matin soir hiver été printemps automne lumière ombre vent pluie neige mer forêt arbre feuille pierre sable eau feu terre ciel nuage étoile lune voyage histoire mémoire silence musique couleur parfum regard parole pensée rêve travail repos fête marché atelier bibliothèque carnet lettre fenêtre porte escalier toit mur rue place pont gare port phare île colline vallée plaine champ verger vigne blé pain fromage pomme poire cerise'.split(' ');
export function words(seed: number, count: number): string {
  let s = seed, out = '';
  for (let i = 0; i < count; i++) { s = (s * 1103515245 + 12345) & 0x7fffffff; out += (i ? ' ' : '') + VOCABULARY[s % VOCABULARY.length]; }
  return out.charAt(0).toUpperCase() + out.slice(1) + '.';
}
export const PAGE_HTML: Record<PageName | 'geometry', string> = {
  text: `<!doctype html><meta charset=utf-8><title>Carnet de route</title><style>body{font:18px/1.6 Georgia,serif;margin:0 auto;max-width:760px;padding:24px 24px 24px 15vw;background:#fbfaf7;color:#222}h2{font:600 24px system-ui;margin-top:40px}.fig{height:180px;border-radius:10px;background:linear-gradient(120deg,#9ad,#f3c,#fd7)}</style>
<h1>Carnet de route</h1>${Array.from({ length: 150 }, (_, i) => `<h2>Étape ${i + 1}</h2><p>${words(i * 3, 70)}</p>${i % 5 === 0 ? '<div class=fig></div>' : ''}<p>${words(i * 3 + 1, 60)}</p><p>${words(i * 3 + 2, 50)}</p>`).join('')}${WITNESS}`,
  form: `<!doctype html><meta charset=utf-8><title>Formulaire</title><style>html,body{margin:0;height:100%;overflow:hidden;font:16px system-ui;background:#f4f6fb;color:#123}
textarea{position:fixed;left:15vw;right:4vw;top:12vh;height:30vh;font:20px system-ui;box-sizing:border-box}
.fields{position:fixed;left:15vw;right:4vw;top:44vh;display:grid;grid-template-columns:1fr 1fr;gap:8px}.fields input{height:32px}
#pad{position:fixed;left:4vw;right:4vw;top:60vh;bottom:4vh;border-radius:12px;background:repeating-linear-gradient(45deg,#dde4f4 0 20px,#e9eefa 20px 40px)}</style>
<textarea id=t placeholder="Écrire ici"></textarea><div class=fields>${Array.from({ length: 6 }, (_, i) => `<input placeholder="Champ ${i + 1}">`).join('')}</div><div id=pad></div>${WITNESS}`,
  anim: `<!doctype html><meta charset=utf-8><title>Tableau de bord</title><style>html,body{margin:0;height:100%;overflow:hidden;font:15px system-ui;background:#10131a;color:#dde}
.grid{position:fixed;inset:10vh 3vw 3vh 3vw;display:grid;grid-template-columns:repeat(3,1fr);gap:16px}.card{background:#1b2030;border-radius:12px;padding:12px;overflow:hidden;position:relative}
.spin{width:12vmin;height:12vmin;border-radius:50%;background:conic-gradient(#f55,#fd5,#5f8,#5df,#85f,#f55);animation:s 1.2s linear infinite}@keyframes s{to{transform:rotate(1turn)}}
.bar{position:absolute;left:0;bottom:0;height:8px;width:40%;background:#5df;animation:b 1.6s ease-in-out infinite alternate}@keyframes b{from{left:0}to{left:60%}}
.marquee{white-space:nowrap;animation:m 6s linear infinite}@keyframes m{from{transform:translateX(100%)}to{transform:translateX(-100%)}}canvas{width:100%;height:100%}</style>
<div class=grid>${Array.from({ length: 4 }, (_, i) => `<div class=card><div class=spin style="animation-duration:${1 + i * 0.3}s"></div><div class=bar></div></div>`).join('')}<div class=card style="grid-column:span 2"><canvas id=chart></canvas></div><div class=card><p class=marquee>${words(7, 30)}</p></div></div>
<script>const c=chart,g=c.getContext('2d');let t=0;(function d(){c.width=c.clientWidth*devicePixelRatio;c.height=c.clientHeight*devicePixelRatio;g.strokeStyle='#5f8';g.lineWidth=3;g.beginPath();for(let x=0;x<c.width;x+=6){const y=c.height/2+Math.sin((x+t)/40)*c.height/3*Math.cos((x-t)/170);x?g.lineTo(x,y):g.moveTo(x,y)}g.stroke();t+=8;requestAnimationFrame(d)})()</script>${WITNESS}`,
  video: `<!doctype html><meta charset=utf-8><title>Vidéo</title><style>html,body{margin:0;height:100%;overflow:hidden;background:#000;color:#ccc;font:15px system-ui}video,canvas{position:fixed;left:0;top:8vh;width:100%;height:84vh;object-fit:contain}</style>
<video id=v src="/clip.webm" autoplay muted loop playsinline></video><script>v.onerror=()=>{const c=document.createElement('canvas');c.width=1280;c.height=720;v.replaceWith(c);const g=c.getContext('2d');let t=0;(function d(){for(let i=0;i<8;i++){g.fillStyle='hsl('+((t*3+i*45)%360)+',80%,50%)';g.fillRect(i*160,0,160,720)}g.fillStyle='#fff';g.fillRect((t*7)%1280,300,80,120);t++;requestAnimationFrame(d)})()}</script>${WITNESS}`,
  scripts: `<!doctype html><meta charset=utf-8><title>Application chargée</title><style>body{margin:0;padding:8vh 3vw 3vh 15vw;font:14px system-ui;background:#fff;color:#222}li{padding:2px 0;border-bottom:1px solid #eee}.spin{position:fixed;right:4vw;top:4vh;width:40px;height:40px;border:5px solid #ddd;border-top-color:#38f;border-radius:50%;animation:s .8s linear infinite}@keyframes s{to{transform:rotate(1turn)}}</style>
<div class=spin></div><ul id=list></ul><script>const L=Array.from({length:1500},(_, i)=>({i,v:Math.random()}));function render(){list.innerHTML=L.map(x=>'<li>Ligne '+x.i+' — '+x.v.toFixed(4)+'</li>').join('')}render();
setInterval(()=>{const end=performance.now()+30;while(performance.now()<end){Math.sqrt(Math.random())}},50);setInterval(()=>{for(let k=0;k<40;k++)L[(Math.random()*L.length)|0].v=Math.random();render()},250)</script>${WITNESS}`,
  wide: `<!doctype html><meta charset=utf-8><title>Grand tableau</title><style>body{margin:0;padding:8vh 0 0 15vw;font:14px system-ui;background:#fff;color:#222}table{border-collapse:collapse;min-width:3000px}td,th{border:1px solid #ccd;padding:6px 10px;white-space:nowrap}th{background:#eef}</style>
<table><tr>${Array.from({ length: 30 }, (_, i) => `<th>Colonne ${i + 1}</th>`).join('')}</tr>${Array.from({ length: 160 }, (_, r) => `<tr>${Array.from({ length: 30 }, (_, c) => `<td>${(r * 31 + c * 17) % 1000} ${VOCABULARY[(r + c) % VOCABULARY.length]}</td>`).join('')}</tr>`).join('')}</table>${WITNESS}`,
  geometry: `<!doctype html><meta charset=utf-8><title>Géométrie</title><style>html,body{margin:0;height:100%;background:#fff}body{height:400vh}
#c{position:fixed;left:50%;top:50%;width:40vmin;height:40vmin;margin:-20vmin 0 0 -20vmin;border-radius:50%;background:#e00000}.k{position:fixed;width:4vmin;height:4vmin;background:#0000e0}</style>
<div id=c></div><div class=k style="left:0;top:0"></div><div class=k style="right:0;top:0"></div><div class=k style="left:0;bottom:0"></div><div class=k style="right:0;bottom:0"></div>
<p style="padding:30vh 10vw">${words(11, 200)}</p>`,
};