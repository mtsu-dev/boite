// The page of a frame, made for its box: `frame-doc.ts`. It has no origin and loads nothing but the files of its design.
// What it says of itself comes by messages, each with the word that only this page and that one have.
const OPEN = '<', SCRIPT = `${OPEN}script`, ENDS = `${OPEN}/script>`;
const scripted = (html) => new RegExp(`${SCRIPT}\\b`, 'i').test(html);

// Runs in the frame.
const bridge = ({ frameId, nonce, accent, editable }) => {
  let mode = 'idle', selected = null, box;
  const send = (type, data) => parent.postMessage({ channel: 'boite-design-bridge', nonce, frameId, type, ...data }, '*');
  const cssPath = (el) => {
    if (el.id) return '#' + CSS.escape(el.id);
    const parts = [];
    for (let node = el; node && node !== document.documentElement && parts.length < 5; node = node.parentElement) {
      const tag = node.tagName;
      let segment = tag.toLowerCase();
      for (const name of [...node.classList].filter((c) => !c.startsWith('boite-')).slice(0, 2)) segment += '.' + CSS.escape(name);
      const siblings = [...(node.parentElement?.children ?? [])].filter((other) => other.tagName === tag);
      if (siblings.length > 1) segment += ':nth-of-type(' + (siblings.indexOf(node) + 1) + ')';
      parts.unshift(segment);
    }
    return parts.join(' > ') || 'body';
  };
  const showRect = (el) => {
    if (!box) {
      box = document.createElement('div');
      box.dataset.boiteOverlay = '1';
      box.style.cssText = `position:fixed;pointer-events:none;z-index:2147483647;border:2px solid ${accent};background:color-mix(in srgb, ${accent} 14%, transparent);border-radius:3px;transition:all 40ms ease`;
      document.documentElement.appendChild(box);
    }
    const { left, top, width, height } = el.getBoundingClientRect();
    const display = el === document.documentElement ? 'none' : 'block';
    Object.assign(box.style, { display, left: left + 'px', top: top + 'px', width: width + 'px', height: height + 'px' });
  };
  const describe = (el, type = 'selected') => {
    showRect(el);
    const { left, top, width, height } = el.getBoundingClientRect();
    const { color, backgroundColor, fontSize, fontWeight, padding, gap, borderRadius } = getComputedStyle(el);
    send(type, {
      selector: cssPath(el),
      tag: el.tagName.toLowerCase(),
      text: (el.innerText || el.textContent || '').trim().slice(0, 160),
      bounds: { x: Math.round(left), y: Math.round(top), width: Math.round(width), height: Math.round(height) },
      styles: { color, backgroundColor, fontSize, fontWeight, padding, gap, borderRadius },
    });
  };
  const emitHtml = () => {
    if (!editable) return;
    const clone = document.documentElement.cloneNode(true);
    for (const one of clone.querySelectorAll('meta[data-boite-tokens-href]')) {
      const link = document.createElement('link');
      link.setAttribute('rel', 'stylesheet');
      // One of the links `documentOf` sets aside, and no other word of the page.
      const was = one.getAttribute('data-boite-tokens-href')?.toLowerCase();
      link.setAttribute('href', ['../tokens.css', './tokens.css'].find((href) => href === was) ?? 'tokens.css');
      one.replaceWith(link);
    }
    clone.querySelectorAll('[data-boite-bridge],[data-boite-overlay],[data-boite-tokens]').forEach((one) => one.remove());
    clone.querySelectorAll('[contenteditable]').forEach((one) => one.removeAttribute('contenteditable'));
    send('edited', { html: '<!doctype html>\n' + clone.outerHTML });
  };
  document.addEventListener('wheel', (event) => {
    const { ctrlKey, metaKey, shiftKey, deltaX, deltaY, deltaMode, clientX, clientY } = event;
    if (!ctrlKey && !metaKey && mode === 'idle') return;
    event.preventDefault();
    send('wheel', { ctrlKey, metaKey, shiftKey, deltaX, deltaY, deltaMode, clientX, clientY });
  }, { passive: false });
  const target = ({ target: el }) => (mode !== 'idle' && el instanceof Element && el !== box ? el : null);
  document.addEventListener('pointermove', (event) => {
    const el = target(event);
    if (el) showRect(el);
  }, true);
  document.addEventListener('click', (event) => {
    const el = target(event);
    if (!el) return;
    event.preventDefault();
    event.stopPropagation();
    selected = el;
    describe(el, mode === 'pick' ? 'picked' : 'selected');
  }, true);
  document.addEventListener('dblclick', (event) => {
    const el = target(event);
    if (!editable || mode !== 'edit' || !(el instanceof HTMLElement)) return;
    event.preventDefault();
    event.stopPropagation();
    selected = el;
    el.contentEditable = 'true';
    el.focus();
    el.addEventListener('blur', () => {
      el.removeAttribute('contenteditable');
      describe(el);
      emitHtml();
    }, { once: true });
  }, true);
  document.addEventListener('keydown', (event) => {
    if (event.key !== 'Escape' || event.defaultPrevented || event.isComposing) return;
    if (document.activeElement?.isContentEditable) document.activeElement.blur();
    else send('escape', {});
  });
  const tweaks = (vars) => {
    let live = document.querySelector('style[data-boite-live]');
    if (!live) {
      live = document.createElement('style');
      live.dataset.boiteLive = live.dataset.boiteTokens = '1';
      document.head.appendChild(live);
      live.sheet.insertRule(':root {}', 0);
    }
    for (const [key, value] of Object.entries(vars)) live.sheet.cssRules[0].style.setProperty(key, value);
  };
  const point = (selector) => {
    let el;
    try { el = document.querySelector(selector); } catch { return; }
    if (!el) return;
    el.scrollIntoView({ block: 'center' });
    showRect(el);
    setTimeout(() => { if (mode === 'idle' && box) box.style.display = 'none'; }, 1600);
  };
  const change = (said) => {
    const within = selected.parentElement;
    if (said.type === 'patch-style' && said.prop) Object.assign(selected.style, { [said.prop]: said.value || '' });
    else if (said.type === 'patch-text') selected.textContent = said.text || '';
    else if (said.type === 'duplicate' && within) {
      const copy = selected.cloneNode(true);
      selected.after(copy);
      selected = copy;
    } else if (said.type === 'delete' && within && selected !== document.body) {
      selected.remove();
      selected = within;
    } else return;
    describe(selected);
    if (said.commit !== false) emitHtml();
  };
  addEventListener('message', ({ source, data }) => {
    if (source !== parent || data?.channel !== 'boite-design-host' || data.nonce !== nonce || data.frameId !== frameId) return;
    if (data.type === 'mode') {
      mode = data.mode;
      if (mode === 'idle' && box) box.style.display = 'none';
    } else if (data.type === 'tweaks') tweaks(data.vars ?? {});
    else if (data.type === 'highlight') point(data.selector);
    else if (editable && selected && mode === 'edit') change(data);
  });
};

// Where a tag is, outside the scripts.
const placeOf = (html, tag, last) => {
  const masked = html.replace(new RegExp(`${SCRIPT}\\b[^>]*>[\\s\\S]*?${ENDS}`, 'gi'), (one) => ' '.repeat(one.length));
  const all = [...masked.matchAll(tag)].map((one) => one.index);
  return (last ? all.at(-1) : all[0]) ?? -1;
};
const put = (html, at, what) => html.slice(0, at) + what + html.slice(at);

// Puts others in the place of the addresses that a page has.
const readdress = (html, to) => {
  const same = (full, before, ref, make) => (to(ref) === ref ? full : make(before, to(ref)));
  const listed = (list) => list.split(',').map((part) => {
    const [ref, ...rest] = part.trim().split(/(?=\s)/);
    return to(ref) + rest.join('');
  }).join(', ');
  return html
    .replace(/(\b(?:src|href|poster)\s*=\s*)(["'])([^"']+)\2/gi, (full, before, quote, ref) => same(full, before, ref, (a, b) => a + quote + b + quote))
    .replace(/(\b(?:src|href|poster)\s*=\s*)([^\s"'=<>`]+)/gi, (full, before, ref) => same(full, before, ref, (a, b) => a + b))
    .replace(/(\bsrcset\s*=\s*)(["'])([^"']+)\2/gi, (full, before, quote, list) => (listed(list) === list ? full : before + quote + listed(list) + quote))
    .replace(/url\(\s*(["']?)([^"')]+)\1\s*\)/gi, (full, quote, ref) => same(full, '', ref, (_, b) => `url(${quote}${b}${quote})`));
};
const served = (address) => (address.startsWith('/') ? CORE + address : address);

// The addresses of the files as the design has them, before a page is written down.
const restored = (html, files) => {
  const paths = new Map(Object.entries(files).filter(([, at]) => at.startsWith('/file/')).map(([file, at]) => [served(at), `../${file}`]));
  return paths.size ? readdress(html, (ref) => paths.get(ref.trim()) ?? ref) : html;
};

const documentOf = ({ frameId, nonce, html, tokens, tweaks, files, accent }) => {
  const editable = !scripted(html), known = new Map();
  for (const [file, at] of Object.entries(files)) for (const lead of ['', './', '../']) known.set(lead + file, served(at));
  html ||= '<!doctype html><html><head><meta charset="utf-8"></head><body></body></html>';
  if (known.size) html = readdress(html, (ref) => known.get(ref.trim()) ?? ref);
  html = html.replace(/<link[^>]*href=["']((?:\.\.\/|\.\/)?tokens\.css)["'][^>]*>/gi, '<meta data-boite-tokens-href="$1">');
  const said = tweaks.map((one) => [one.variable, one.value.replace(/<\/style/gi, '').replace(/[;{}]/g, '').trim()]);
  const own = said.filter(([, value]) => value).map(([name, value]) => `  ${name}: ${value};`).join('\n');
  const style = `<style data-boite-tokens="1">\n${tokens.replace(/<\/style/gi, '<\\/style')}\n:root {\n${own}\n}\n</style>`;
  const head = placeOf(html, /<\/head>/gi), first = /^\s*<!doctype\b[^>]*>/i.exec(html)?.[0].length ?? 0;
  html = put(html, head < 0 ? first : head, `${style}\n`);
  const args = JSON.stringify({ frameId, nonce, accent, editable }).replaceAll('<', '\\u003c');
  const script = `${SCRIPT} data-boite-bridge="1">(${bridge})(${args});${ENDS}\n`;
  const body = placeOf(html, /<\/body>/gi, true);
  return put(html, body < 0 ? html.length : body, script);
};
