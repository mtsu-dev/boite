// What comes from outside: the frames, the keyboard, a file, the window.
const page = () => {
  const { doc } = s;
  return [
    toolbar(), ...banners(), s.pin && pinForm(),
    h('div', { key: 'main', class: 'main' },
      doc ? canvas(doc) : s.loads ? h('div', { key: 'loads', class: 'none', role: 'status', 'aria-label': words.loading }) : nothing(),
      doc && s.opens && inspector(doc)),
    s.brings && importDialog(),
  ];
};

const measured = (node) => {
  let before = null;
  new ResizeObserver(() => {
    const { left, top, width, height } = node.getBoundingClientRect();
    if (!width || !height) return;
    const resized = !before || Math.abs(width - before[0]) > 8 || Math.abs(height - before[1]) > 8;
    before = [width, height];
    Object.assign(cam, { w: width, h: height, left, top });
    if (!resized) return;
    if (!cam.moved) fitAll(true);
    else if (s.aims) goFrame(s.aims, true);
    s.aims = null;
    draw();
  }).observe(node);
};
new ResizeObserver(([{ contentRect: { width } }]) => {
  const small = width < 625;
  if (!width || small === s.small) return;
  Object.assign(s, { small, opens: !small });
  draw();
}).observe(root);

const heard = {
  wheel(id, one) {
    const box = frameOf(id).getBoundingClientRect(), k = cam.view.k;
    const { deltaX = 0, deltaY = 0, deltaMode = 0, ctrlKey, metaKey, shiftKey } = one;
    cam.wheel({ preventDefault() {}, clientX: box.left + (one.clientX ?? 0) * k, clientY: box.top + (one.clientY ?? 0) * k, deltaX, deltaY, deltaMode, ctrlKey, metaKey, shiftKey });
  },
  picked(id, { selector, bounds, text }) {
    if (toolNow() !== 'pick' || !selector || !bounds) return;
    tell({ refer: cardOf({ selector, text: text ?? '', bounds, design: { slug: s.doc.slug, frameId: id } }) });
    take('select');
  },
  selected(id, { selector, tag = 'div', text = '', styles, bounds }) {
    if (!selector || !styles || !bounds) return;
    const other = s.element?.frameId !== id || s.element.selector !== selector;
    Object.assign(s, { frame: id, element: { frameId: id, selector, tag, text, styles, bounds } }, other && { opens: true, tab: 'edit' });
    draw();
  },
  edited(id, { html }) {
    if (toolNow() === 'edit' && typeof html === 'string' && !scripted(s.html[id] ?? '')) void edited(id, html);
  },
  escape: () => leave() || ipc.postMessage('escape'),
};
addEventListener('message', ({ source, data }) => {
  if (data?.channel !== 'boite-design-bridge' || !s.doc?.frames.some((one) => one.id === data.frameId)) return;
  if (data.nonce !== nonces.get(data.frameId) || source !== frameOf(data.frameId)?.contentWindow) return;
  if (Object.hasOwn(heard, data.type)) heard[data.type](data.frameId, data);
});

// Escape lets go of what is held, one thing at a time, and then of the page, which `keys.js` says.
const leave = () => {
  if (s.help) s.help = false;
  else if (s.drags || s.stroke) {
    letGo();
    s.stroke = null;
  } else if (s.tool !== 'select') take('select');
  else return false;
  draw();
  return true;
};
const types = (node) => node instanceof HTMLElement && (node.isContentEditable || ['INPUT', 'TEXTAREA'].includes(node.tagName));
const KEYS = {
  v: () => take('select'), h: () => take('hand'), c: () => take('pick'), p: () => take('pin'), d: () => take('draw'), e: () => take('edit'),
  1: () => fitAll(), 0: () => actual(), '-': () => cam.zoomAt(cam.w / 2, cam.h / 2, 0.8),
  '+': () => cam.zoomAt(cam.w / 2, cam.h / 2, 1.25), '=': () => cam.zoomAt(cam.w / 2, cam.h / 2, 1.25),
};
document.addEventListener('keydown', (event) => {
  if (event.defaultPrevented || event.isComposing) return;
  if (event.key === 'Escape') {
    if (types(event.target)) root.querySelector('.canvas')?.focus();
    else if (!leave()) return;
    return event.preventDefault();
  }
  if (types(event.target) || s.brings || !s.doc) return;
  if (event.code === 'Space') {
    // A button that has the keyboard is pressed by it.
    if (event.target.closest?.('button')) return;
    event.preventDefault();
    if (s.space) return;
    s.space = true;
    return draw();
  }
  const name = event.key.toLowerCase();
  if (event.ctrlKey || event.metaKey) {
    const redo = name === 'y' || (name === 'z' && event.shiftKey);
    if (event.altKey || !['y', 'z'].includes(name) || !s[redo ? 'redo' : 'undo'].length) return;
    event.preventDefault();
    return step(redo);
  }
  if (event.altKey || !Object.hasOwn(KEYS, name)) return;
  event.preventDefault();
  KEYS[name]();
});
const unspace = () => {
  if (!s.space) return;
  s.space = false;
  draw();
};
addEventListener('keyup', ({ code }) => code === 'Space' && unspace());
addEventListener('blur', () => {
  unspace();
  if (!s.menu) return;
  // A frame took the keyboard, or the window did.
  s.menu = null;
  draw();
});
addEventListener('dragover', (event) => event.preventDefault());
addEventListener('drop', async (event) => {
  event.preventDefault();
  const file = event.dataTransfer?.files?.[0];
  try {
    const source = file && await sourceOf(file);
    if (source) await bring(source);
  } catch (why) {
    wrong(why);
  }
});
addEventListener('paste', (event) => {
  const html = event.clipboardData?.getData('text/html') ?? '';
  if (types(event.target) || !['data-buffer=', '(figma)', '<svg'].some((one) => html.includes(one))) return;
  event.preventDefault();
  bring({ kind: 'figma-clipboard', html }).catch(wrong);
});

// A frame speaks when the last one drawn has it: its colours follow the theme.
window.boite = {
  at() {},
  be(what) {
    const { style } = document.documentElement, before = inkOf('--color-accent'), first = !words;
    for (const [name, value] of Object.entries(what.theme.vars)) style.setProperty(name, value);
    style.colorScheme = what.theme.scheme;
    document.documentElement.lang = what.lang;
    words = what.words;
    if (s.doc && before !== inkOf('--color-accent')) s.doc.frames.forEach((one) => compose(one.id));
    draw();
    if (!first) return;
    s.aims = what.frame;
    void load(what.slug, what.frame);
  },
  answer(id, value, why) {
    const one = calls.get(id);
    calls.delete(id);
    if (why === undefined) one?.resolve(value);
    else one?.reject(new Error(why));
  },
  // The core says a change before it answers the one who made it.
  updated({ slug, at, disk }) {
    if (s.doc?.slug === slug && edits.waits) {
      if (disk) edits.disk = true;
      else edits.heard.add(at);
    } else if (!s.doc || s.doc.slug === slug) void load(slug);
    else ask('design.list', {}).then((list) => { s.list = list; draw(); }, () => {});
  },
  // It was out of sight, or the core was away: what changed meanwhile was not said.
  again: () => edits.waits ? (edits.disk = true) : void load(),
  aim: (slug, frame) => void load(slug, frame),
  sent,
  picked: (name) => notice(said(words.pickedAdded, { label: name })),
  refused: (why) => wrong(new Error(why)),
};
