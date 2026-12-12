/**
 * Builds sandboxed `srcdoc` HTML for each artboard iframe (`sandbox="allow-scripts"`,
 * never `allow-same-origin`) and injects a lightweight postMessage bridge for:
 * - 60 fps live CSS-variable Tweaks updates without reloading the iframe
 * - `@element` hover/click picker sending `PreviewSelection`-compatible data
 * - Direct Edit (inline text editing, element style inspection & patching, duplicate/delete)
 * - Highlighting an element referenced from chat
 */
import type { DesignTweak } from '@boite/contracts';

export type DesignBridgeMode = 'idle' | 'pick' | 'edit';

export interface SelectedElementInfo {
  frameId: string;
  selector: string;
  tag: string;
  text: string;
  styles: {
    color: string;
    backgroundColor: string;
    fontSize: string;
    fontWeight: string;
    padding: string;
    gap: string;
    borderRadius: string;
  };
  bounds: { x: number; y: number; width: number; height: number };
}

export interface DesignBridgeMessage {
  channel: 'boite-design-bridge';
  nonce: string;
  frameId: string;
  type: 'picked' | 'selected' | 'edited' | 'wheel';
  selector?: string;
  tag?: string;
  text?: string;
  bounds?: { x: number; y: number; width: number; height: number };
  styles?: SelectedElementInfo['styles'];
  html?: string;
  deltaX?: number;
  deltaY?: number;
  deltaMode?: number;
  clientX?: number;
  clientY?: number;
  ctrlKey?: boolean;
  metaKey?: boolean;
  shiftKey?: boolean;
}

function resolveAssetUrl(url: string, httpOrigin: string): string {
  if (/^(https?:|data:|blob:)/i.test(url)) return url;
  if (httpOrigin && url.startsWith('/')) return `${httpOrigin.replace(/\/$/, '')}${url}`;
  return url;
}

function sanitizeStyleBlock(css: string): string {
  return css.replace(/<\/style/gi, '<\\/style');
}

function sanitizeTweakValue(value: string): string {
  return value.replace(/<\/style/gi, '').replace(/[;{}]/g, '').trim();
}

function sanitizeAccent(accent?: string): string {
  const clean = (accent ?? '').replace(/['";<>\\]/g, '').trim();
  return clean || 'currentColor';
}

function bridgeScript(frameId: string, nonce: string, accentColor?: string): string {
  const accent = sanitizeAccent(accentColor);
  // Inline IIFE kept tiny and dependency-free inside the sandboxed artboard.
  return `<script data-boite-bridge="1">(function(){
var FID=${JSON.stringify(frameId)},NONCE=${JSON.stringify(nonce)},ACCENT=${JSON.stringify(accent)},mode='idle',sel=null,box=null;
function ensureBox(){
  if(box)return box;
  box=document.createElement('div');
  box.setAttribute('data-boite-overlay','1');
  box.style.cssText='position:fixed;pointer-events:none;z-index:2147483647;border:2px solid '+ACCENT+';background:color-mix(in srgb, '+ACCENT+' 14%, transparent);border-radius:3px;display:none;transition:all 40ms ease;';
  document.documentElement.appendChild(box);
  return box;
}
function cssPath(el){
  if(!el||el.nodeType!==1)return'body';
  if(el.id)return'#'+CSS.escape(el.id);
  var parts=[],cur=el;
  while(cur&&cur.nodeType===1&&cur!==document.documentElement&&parts.length<5){
    var seg=cur.tagName.toLowerCase();
    if(cur.classList&&cur.classList.length){
      var cls=Array.from(cur.classList).filter(function(c){return!/^boite-/.test(c)}).slice(0,2);
      if(cls.length)seg+='.'+cls.map(function(c){return CSS.escape(c)}).join('.');
    }
    var p=cur.parentElement;
    if(p){
      var same=Array.from(p.children).filter(function(c){return c.tagName===cur.tagName});
      if(same.length>1)seg+=':nth-of-type('+(same.indexOf(cur)+1)+')';
    }
    parts.unshift(seg);
    cur=p;
  }
  return parts.join(' > ')||'body';
}
function showRect(el){
  var b=ensureBox();
  if(!el||el===document.documentElement){b.style.display='none';return;}
  var r=el.getBoundingClientRect();
  b.style.display='block';
  b.style.left=r.left+'px';b.style.top=r.top+'px';b.style.width=r.width+'px';b.style.height=r.height+'px';
}
function describe(el){
  var r=el.getBoundingClientRect(),cs=getComputedStyle(el);
  return {
    selector:cssPath(el),
    tag:el.tagName.toLowerCase(),
    text:(el.innerText||el.textContent||'').trim().slice(0,160),
    bounds:{x:Math.round(r.left),y:Math.round(r.top),width:Math.round(r.width),height:Math.round(r.height)},
    styles:{
      color:cs.color,backgroundColor:cs.backgroundColor,fontSize:cs.fontSize,
      fontWeight:cs.fontWeight,padding:cs.padding,gap:cs.gap,borderRadius:cs.borderRadius
    }
  };
}
function emitSelected(el){
  if(!el||el.nodeType!==1)return;
  var info=describe(el);
  parent.postMessage({channel:'boite-design-bridge',nonce:NONCE,frameId:FID,type:'selected',selector:info.selector,tag:info.tag,text:info.text,bounds:info.bounds,styles:info.styles},'*');
}
function emitHtml(){
  var clone=document.documentElement.cloneNode(true);
  clone.querySelectorAll('[data-boite-bridge],[data-boite-overlay],[data-boite-tokens]').forEach(function(n){n.remove()});
  clone.querySelectorAll('[contenteditable]').forEach(function(n){n.removeAttribute('contenteditable')});
  parent.postMessage({channel:'boite-design-bridge',nonce:NONCE,frameId:FID,type:'edited',html:'<!doctype html>\\n'+clone.outerHTML},'*');
}
document.addEventListener('wheel',function(e){
  if(e.ctrlKey||e.metaKey||mode!=='idle'){
    e.preventDefault();
    parent.postMessage({channel:'boite-design-bridge',nonce:NONCE,frameId:FID,type:'wheel',deltaX:e.deltaX,deltaY:e.deltaY,deltaMode:e.deltaMode,clientX:e.clientX,clientY:e.clientY,ctrlKey:e.ctrlKey,metaKey:e.metaKey,shiftKey:e.shiftKey},'*');
  }
},{passive:false});
document.addEventListener('pointermove',function(e){
  if(mode!=='pick'&&mode!=='edit')return;
  var t=e.target;
  if(!t||t.nodeType!==1||t.hasAttribute('data-boite-overlay'))return;
  showRect(t);
},true);
document.addEventListener('click',function(e){
  if(mode!=='pick'&&mode!=='edit')return;
  var t=e.target;
  if(!t||t.nodeType!==1||t.hasAttribute('data-boite-overlay'))return;
  e.preventDefault();e.stopPropagation();
  sel=t;showRect(t);
  var info=describe(t);
  parent.postMessage({channel:'boite-design-bridge',nonce:NONCE,frameId:FID,type:mode==='pick'?'picked':'selected',selector:info.selector,tag:info.tag,text:info.text,bounds:info.bounds,styles:info.styles},'*');
},true);
document.addEventListener('dblclick',function(e){
  if(mode!=='edit')return;
  var t=e.target;
  if(!t||t.nodeType!==1||t.hasAttribute('data-boite-overlay'))return;
  e.preventDefault();e.stopPropagation();
  sel=t;t.setAttribute('contenteditable','true');t.focus();
  var done=function(){t.removeAttribute('contenteditable');t.removeEventListener('blur',done);emitSelected(t);emitHtml();};
  t.addEventListener('blur',done);
},true);
window.addEventListener('message',function(e){
  var m=e.data;if(!m||m.channel!=='boite-design-host'||m.nonce!==NONCE||m.frameId!==FID)return;
  if(m.type==='mode'){mode=m.mode||'idle';if(mode==='idle'&&box)box.style.display='none';}
  else if(m.type==='tweaks'&&m.vars){
    var live=document.querySelector('style[data-boite-live]');
    if(!live){
      live=document.createElement('style');live.setAttribute('data-boite-live','1');
      live.setAttribute('data-boite-tokens','1');document.head.appendChild(live);
      live.sheet.insertRule(':root {}',0);
    }
    var rule=live.sheet.cssRules[0].style;
    Object.keys(m.vars).forEach(function(k){rule.setProperty(k,m.vars[k]);});
  }else if(m.type==='highlight'&&m.selector){
    try{var el=document.querySelector(m.selector);if(el){el.scrollIntoView({block:'center',behavior:'smooth'});showRect(el);setTimeout(function(){if(mode==='idle'&&box)box.style.display='none';},1600);}}catch(err){}
  }else if(m.type==='patch-style'&&sel&&m.prop){
    sel.style[m.prop]=m.value||'';showRect(sel);emitSelected(sel);if(m.commit!==false)emitHtml();
  }else if(m.type==='patch-text'&&sel){
    sel.textContent=m.text||'';showRect(sel);emitSelected(sel);emitHtml();
  }else if(m.type==='duplicate'&&sel&&sel.parentElement){
    var copy=sel.cloneNode(true);sel.parentElement.insertBefore(copy,sel.nextSibling);sel=copy;showRect(sel);emitSelected(sel);emitHtml();
  }else if(m.type==='delete'&&sel&&sel.parentElement&&sel!==document.body){
    var prev=sel.parentElement;sel.remove();sel=prev;showRect(sel);emitHtml();
  }
});
})();</script>`;
}

/** Finds the index of a closing tag outside `<script>...</script>` blocks. */
function findTagOutsideScripts(html: string, tagRegex: RegExp, pickLast = false): number {
  const masked = html.replace(/<script\b[^>]*>[\s\S]*?<\/script>/gi, (m) => ' '.repeat(m.length));
  const re = new RegExp(tagRegex.source, 'gi');
  let found = -1;
  let match: RegExpExecArray | null;
  while ((match = re.exec(masked)) !== null) {
    found = match.index;
    if (!pickLast) break;
  }
  return found;
}

/** Rewrites asset paths only inside HTML URL attributes and CSS url(...) calls. */
function rewriteAssetUrlsInHtml(html: string, assetUrls: Record<string, string>, httpOrigin: string): string {
  const entries = Object.entries(assetUrls);
  if (entries.length === 0) return html;
  const map = new Map<string, string>();
  for (const [rel, rawUrl] of entries) {
    const resolved = resolveAssetUrl(rawUrl, httpOrigin);
    map.set(rel, resolved);
    map.set(`./${rel}`, resolved);
    map.set(`../${rel}`, resolved);
  }
  const replaceRef = (ref: string): string => map.get(ref.trim()) ?? ref;

  return replaceAssetRefs(html, replaceRef);
}

/** Restore project-relative asset paths before saving an edited preview. */
export function restoreDesignAssets(html: string, assets: Record<string, string>, origin: string): string {
  const paths = new Map<string, string>();
  for (const [file, url] of Object.entries(assets)) {
    if (url.startsWith('/file/')) paths.set(resolveAssetUrl(url, origin), `../${file}`);
  }
  return paths.size ? replaceAssetRefs(html, ref => paths.get(ref.trim()) ?? ref) : html;
}

function replaceAssetRefs(html: string, replaceRef: (ref: string) => string): string {
  let out = html.replace(
    /(\b(?:src|href|poster)\s*=\s*)(["'])([^"']+)\2/gi,
    (full, prefix: string, quote: string, ref: string) => {
      const next = replaceRef(ref);
      return next === ref ? full : `${prefix}${quote}${next}${quote}`;
    },
  );
  out = out.replace(
    /(\b(?:src|href|poster)\s*=\s*)([^\s"'=<>`]+)/gi,
    (full, prefix: string, ref: string) => {
      const next = replaceRef(ref);
      return next === ref ? full : `${prefix}${next}`;
    },
  );
  out = out.replace(
    /(\bsrcset\s*=\s*)(["'])([^"']+)\2/gi,
    (full, prefix: string, quote: string, list: string) => {
      const next = list
        .split(',')
        .map((part) => {
          const trimmed = part.trim();
          const sp = trimmed.search(/\s/);
          if (sp < 0) return replaceRef(trimmed);
          return `${replaceRef(trimmed.slice(0, sp))}${trimmed.slice(sp)}`;
        })
        .join(', ');
      return next === list ? full : `${prefix}${quote}${next}${quote}`;
    },
  );
  out = out.replace(
    /url\(\s*(["']?)([^"')]+)\1\s*\)/gi,
    (full, quote: string, ref: string) => {
      const next = replaceRef(ref);
      return next === ref ? full : `url(${quote}${next}${quote})`;
    },
  );
  return out;
}

/** Composes the final sandboxed `srcdoc` for an artboard iframe. */
export function buildFrameSrcdoc(options: {
  frameId: string;
  nonce: string;
  html: string;
  tokensCss: string;
  tweaks: readonly DesignTweak[];
  assetUrls: Record<string, string>;
  httpOrigin?: string;
  localOnly?: boolean;
  accentColor?: string;
}): string {
  const { frameId, nonce, tokensCss, tweaks, assetUrls, httpOrigin = '', accentColor } = options;
  let html = options.html || '<!doctype html><html><head><meta charset="utf-8"></head><body></body></html>';

  // Rewrite `../assets/...` or `assets/...` inside URL attributes and CSS url(...).
  html = rewriteAssetUrlsInHtml(html, assetUrls, httpOrigin);
  // Remove external link to ../tokens.css because we inline live tokens + tweaks below.
  html = html.replace(/<link[^>]*href=["'](?:\.\.\/|\.\/)?tokens\.css["'][^>]*>/gi, '');

  const safeTokens = sanitizeStyleBlock(tokensCss);
  const tweakDecls = tweaks
    .map((t) => {
      const val = sanitizeTweakValue(t.value);
      return val ? `  ${t.variable}: ${val};` : '';
    })
    .filter(Boolean)
    .join('\n');
  const injectedStyle = `<style data-boite-tokens="1">\n${safeTokens}\n:root {\n${tweakDecls}\n}\n</style>`;
  const script = bridgeScript(frameId, nonce, accentColor);

  const headCloseIdx = findTagOutsideScripts(html, /<\/head>/i, false);
  if (headCloseIdx >= 0) {
    html = `${html.slice(0, headCloseIdx)}${injectedStyle}\n${html.slice(headCloseIdx)}`;
  } else {
    const doctypeMatch = /^\s*<!doctype\b[^>]*>/i.exec(html);
    if (doctypeMatch) {
      const afterDoctype = doctypeMatch[0].length;
      html = `${html.slice(0, afterDoctype)}\n${injectedStyle}\n${html.slice(afterDoctype)}`;
    } else {
      html = `${injectedStyle}\n${html}`;
    }
  }

  const bodyCloseIdx = findTagOutsideScripts(html, /<\/body>/i, true);
  if (bodyCloseIdx >= 0) {
    html = `${html.slice(0, bodyCloseIdx)}${script}\n${html.slice(bodyCloseIdx)}`;
  } else {
    html = `${html}\n${script}`;
  }

  if (options.localOnly) {
    const files = httpOrigin ? new URL('/file/', httpOrigin).href : '';
    const csp = `default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data: blob: ${files}; font-src data: ${files}; media-src data: blob: ${files}`;
    const meta = `<meta data-boite-bridge="1" http-equiv="Content-Security-Policy" content="${csp}">`;
    html = html.replace(/^(\s*<!doctype\b[^>]*>)?/i, match => match + meta);
  }
  return html;
}
