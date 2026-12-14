/**
 * Builds sandboxed `srcdoc` HTML for each artboard iframe (`sandbox="allow-scripts"`,
 * never `allow-same-origin`) and injects a lightweight postMessage bridge for:
 * - 60 fps live CSS-variable Tweaks updates without reloading the iframe
 * - `@element` hover/click picker sending `PreviewSelection`-compatible data
 * - Direct Edit (inline text editing, element style inspection & patching, duplicate/delete)
 * - Highlighting an element referenced from chat
 */
import { markFeature, type DesignTweak } from '@boite/contracts';

markFeature('boite-feature:design');

/** Frames with `<script>` tags render/mutate their DOM at runtime and cannot round-trip cleanly via Direct Edit. */
export function frameHasScripts(html: string): boolean {
  return /<script\b/i.test(html);
}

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

// Serialized into srcdoc after bundling. Keep this function self-contained so
// the iframe can run it without importing the host or sharing its origin.
function artboardBridge({ frameId, nonce, accent, editable }: { frameId: string; nonce: string; accent: string; editable: boolean }) {
  let mode: DesignBridgeMode = 'idle';
  let selected: Element | null = null;
  let box: HTMLDivElement | undefined;

  function send(type: DesignBridgeMessage['type'], data: Partial<DesignBridgeMessage>) {
    parent.postMessage({ channel: 'boite-design-bridge', nonce, frameId, type, ...data }, '*');
  }

  function cssPath(el: Element) {
    if (el.id) return '#' + CSS.escape(el.id);
    const parts: string[] = [];
    for (let node: Element | null = el; node && node !== document.documentElement && parts.length < 5; node = node.parentElement) {
      const tag = node.tagName;
      let segment = tag.toLowerCase();
      const classes = [...node.classList].filter(c => !c.startsWith('boite-')).slice(0, 2);
      for (const name of classes) segment += '.' + CSS.escape(name);
      if (node.parentElement) {
        const siblings = [...node.parentElement.children].filter(other => other.tagName === tag);
        if (siblings.length > 1) segment += ':nth-of-type(' + (siblings.indexOf(node) + 1) + ')';
      }
      parts.unshift(segment);
    }
    return parts.join(' > ') || 'body';
  }

  function showRect(el: Element) {
    if (!box) {
      box = document.createElement('div');
      box.dataset.boiteOverlay = '1';
      box.style.cssText = `position:fixed;pointer-events:none;z-index:2147483647;border:2px solid ${accent};background:color-mix(in srgb, ${accent} 14%, transparent);border-radius:3px;transition:all 40ms ease`;
      document.documentElement.appendChild(box);
    }
    const { left, top, width, height } = el.getBoundingClientRect();
    Object.assign(box.style, {
      display: el === document.documentElement ? 'none' : 'block',
      left: left + 'px', top: top + 'px', width: width + 'px', height: height + 'px'
    });
  }

  function describe(el: Element, type: 'picked' | 'selected' = 'selected') {
    showRect(el);
    const { left, top, width, height } = el.getBoundingClientRect();
    const { color, backgroundColor, fontSize, fontWeight, padding, gap, borderRadius } = getComputedStyle(el);
    send(type, {
      selector: cssPath(el),
      tag: el.tagName.toLowerCase(),
      text: ((el as HTMLElement).innerText || el.textContent || '').trim().slice(0, 160),
      bounds: { x: Math.round(left), y: Math.round(top), width: Math.round(width), height: Math.round(height) },
      styles: { color, backgroundColor, fontSize, fontWeight, padding, gap, borderRadius }
    });
  }

  function emitHtml() {
    if (!editable) return;
    const clone = document.documentElement.cloneNode(true) as HTMLElement;
    clone.querySelectorAll('meta[data-boite-tokens-href]').forEach((n) => {
      const href = n.getAttribute('data-boite-tokens-href');
      if (href) {
        const link = document.createElement('link');
        link.setAttribute('rel', 'stylesheet');
        link.setAttribute('href', href);
        n.replaceWith(link);
      } else {
        n.remove();
      }
    });
    clone.querySelectorAll('[data-boite-bridge],[data-boite-overlay],[data-boite-tokens]').forEach(n => n.remove());
    clone.querySelectorAll('[contenteditable]').forEach(n => n.removeAttribute('contenteditable'));
    send('edited', { html: '<!doctype html>\n' + clone.outerHTML });
  }

  document.addEventListener('wheel', e => {
    const { ctrlKey, metaKey, shiftKey, deltaX, deltaY, deltaMode, clientX, clientY } = e;
    if (ctrlKey || metaKey || mode !== 'idle') {
      e.preventDefault();
      send('wheel', { ctrlKey, metaKey, shiftKey, deltaX, deltaY, deltaMode, clientX, clientY });
    }
  }, { passive: false });

  function target(e: Event) {
    const el = e.target;
    return mode !== 'idle' && el instanceof Element && el !== box ? el : null;
  }
  document.addEventListener('pointermove', e => {
    const el = target(e);
    if (el) showRect(el);
  }, true);
  document.addEventListener('click', e => {
    const el = target(e);
    if (!el) return;
    e.preventDefault();
    e.stopPropagation();
    selected = el;
    describe(el, mode === 'pick' ? 'picked' : 'selected');
  }, true);
  document.addEventListener('dblclick', e => {
    const el = target(e);
    if (!editable || mode !== 'edit' || !(el instanceof HTMLElement)) return;
    e.preventDefault();
    e.stopPropagation();
    selected = el;
    el.contentEditable = 'true';
    el.focus();
    el.addEventListener('blur', () => {
      el.removeAttribute('contenteditable');
      describe(el);
      emitHtml();
    }, { once: true });
  }, true);

  window.addEventListener('message', e => {
    const m = e.data;
    if (e.source !== parent || m?.channel !== 'boite-design-host' || m.nonce !== nonce || m.frameId !== frameId) return;
    if (m.type === 'mode') {
      mode = m.mode;
      if (mode === 'idle' && box) box.style.display = 'none';
    } else if (m.type === 'tweaks' && m.vars) {
      let live = document.querySelector<HTMLStyleElement>('style[data-boite-live]');
      if (!live) {
        live = document.createElement('style');
        live.dataset.boiteLive = live.dataset.boiteTokens = '1';
        document.head.appendChild(live);
        live.sheet!.insertRule(':root {}', 0);
      }
      const rule = live.sheet!.cssRules[0] as CSSStyleRule;
      for (const key of Object.keys(m.vars)) rule.style.setProperty(key, m.vars[key]);
    } else if (m.type === 'highlight' && m.selector) {
      let el: Element | null;
      try { el = document.querySelector(m.selector); } catch { return; }
      if (!el) return;
      el.scrollIntoView({ block: 'center', behavior: 'smooth' });
      showRect(el);
      setTimeout(() => { if (mode === 'idle' && box) box.style.display = 'none'; }, 1600);
    } else if (editable && selected && mode === 'edit') {
      if (m.type === 'patch-style' && m.prop) {
        Object.assign((selected as HTMLElement).style, { [m.prop]: m.value || '' });
      } else if (m.type === 'patch-text') {
        selected.textContent = m.text || '';
      } else if (m.type === 'duplicate' && selected.parentElement) {
        const copy = selected.cloneNode(true) as Element;
        selected.after(copy);
        selected = copy;
      } else if (m.type === 'delete' && selected.parentElement && selected !== document.body) {
        const container = selected.parentElement;
        selected.remove();
        selected = container;
      } else return;
      describe(selected);
      if (m.commit !== false) emitHtml();
    }
  });
}

function bridgeScript(frameId: string, nonce: string, accentColor: string | undefined, editable: boolean): string {
  const args = JSON.stringify({ frameId, nonce, accent: sanitizeAccent(accentColor), editable }).replaceAll('<', '\\u003c');
  return `<script data-boite-bridge="1">(${artboardBridge})(${args});</script>`;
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
  const editable = !frameHasScripts(options.html);
  let html = options.html || '<!doctype html><html><head><meta charset="utf-8"></head><body></body></html>';

  // Rewrite `../assets/...` or `assets/...` inside URL attributes and CSS url(...).
  html = rewriteAssetUrlsInHtml(html, assetUrls, httpOrigin);
  // Swap external link to ../tokens.css for an inert placeholder while live tokens + tweaks are inlined;
  // Direct Edit restores the original <link> before saving back to disk.
  html = html.replace(
    /<link[^>]*href=["']((?:\.\.\/|\.\/)?tokens\.css)["'][^>]*>/gi,
    '<meta data-boite-tokens-href="$1">',
  );

  const safeTokens = sanitizeStyleBlock(tokensCss);
  const tweakDecls = tweaks
    .map((t) => {
      const val = sanitizeTweakValue(t.value);
      return val ? `  ${t.variable}: ${val};` : '';
    })
    .filter(Boolean)
    .join('\n');
  const injectedStyle = `<style data-boite-tokens="1">\n${safeTokens}\n:root {\n${tweakDecls}\n}\n</style>`;
  const script = bridgeScript(frameId, nonce, accentColor, editable);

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
