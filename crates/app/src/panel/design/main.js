// What the page knows, what it asks of the core through the window, and what a person does. The window knows which
// conversation this is, and takes no order but those of its list. Each comes with a word that no frame can read.
const ROOT = '.boite/designs', PINS = 24, LARGEST = 25 * 1024 * 1024;
const ipc = window.ipc, root = document.querySelector('main');
let words = null, count = 0, seq = 0;
const calls = new Map(), nonces = new Map();
const s = {
  loads: true, list: [], doc: null, html: {}, pages: {}, tokens: '', files: {},
  frame: null, element: null, tool: 'select', space: false, tab: 'tweaks', opens: true, small: null,
  rims: {}, tries: {}, undo: [], redo: [], menu: null, help: false,
  creates: false, title: '', seeds: true, making: false, sure: false, brings: null, notice: null, error: null,
  pin: null, note: '', stroke: null, lifts: null, drags: null, maps: false,
};

const said = (text, given) => text.replace(/\{(\w+)\}/g, (full, name) => given[name] ?? full);
const tell = (what) => ipc.postMessage(JSON.stringify({ key: KEY, ...what }));
const ask = (method, params) => new Promise((resolve, reject) => {
  calls.set(++count, { resolve, reject });
  tell({ ask: { id: count, method, params } });
});
const notice = (text) => {
  s.notice = text;
  setTimeout(() => { if (s.notice === text) { s.notice = null; draw(); } }, 3200);
  draw();
};
const wrong = (why) => {
  const text = said(words.actionFailed, { reason: why?.message ?? String(why) });
  s.error = text;
  setTimeout(() => { if (s.error === text) { s.error = null; draw(); } }, 6000);
  draw();
};

const toolNow = () => (s.space ? 'hand' : s.tool);
const shielded = () => cam.busy || s.drags !== null || !['pick', 'edit'].includes(toolNow());
// A page that has no address has no `randomUUID`.
const newName = () => Array.from(crypto.getRandomValues(new Uint8Array(16)), (one) => one.toString(16).padStart(2, '0')).join('');
const nonceOf = (id) => {
  if (!nonces.has(id)) nonces.set(id, newName());
  return nonces.get(id);
};
const frameOf = (id) => root.querySelector(`[data-frame="${CSS.escape(id)}"] iframe`);
const post = (id, what) => frameOf(id)?.contentWindow?.postMessage({ channel: 'boite-design-host', nonce: nonceOf(id), frameId: id, ...what }, '*');
const modes = () => s.doc?.frames.forEach((one) => mode(one.id));
const mode = (id) => post(id, { type: 'mode', mode: ['pick', 'edit'].includes(toolNow()) ? toolNow() : 'idle' });
const vary = (id) => {
  const vars = Object.fromEntries(s.doc.tweaks.map((one) => [one.variable, s.tries[one.id] ?? one.value]));
  if (s.doc.tweaks.length) post(id, { type: 'tweaks', vars });
};
const ready = (id) => {
  if (!s.doc?.frames.some((one) => one.id === id)) return;
  mode(id);
  vary(id);
};
const take = (tool) => {
  Object.assign(s, { tool, menu: null });
  modes();
  draw();
};

// A page that is made again has another nonce: one that is as it was before an edit is still drawn again.
const compose = (id) => {
  nonces.delete(id);
  const { tokens, files, doc } = s, accent = inkOf('--color-accent');
  s.pages[id] = documentOf({ frameId: id, nonce: nonceOf(id), html: s.html[id] ?? '', tokens, tweaks: doc.tweaks, files, accent });
};

// The changes go one at a time, each on what the core had after the one before it.
const edits = { last: Promise.resolve(), waits: 0, heard: new Set(), disk: false };
const write = (what, then) => {
  const slug = s.doc.slug;
  edits.waits++;
  edits.last = edits.last.then(async () => {
    try {
      if (s.doc?.slug !== slug) return;
      const before = s.doc;
      const saved = await what(slug);
      edits.heard.delete(saved.updatedAt);
      if (s.doc?.slug !== slug) return;
      if (s.doc.updatedAt !== before.updatedAt) return wrong(words.editInterrupted);
      // What the person changed since stays, and goes after it.
      const { frames, tweaks } = s.doc;
      s.doc = { ...whole(saved), ...(frames !== before.frames && { frames }), ...(tweaks !== before.tweaks && { tweaks }) };
      then?.();
      draw();
    } catch (why) {
      if (s.doc?.slug === slug) await load(slug, null, why);
    } finally {
      if (--edits.waits === 0 && (edits.heard.size || edits.disk)) {
        edits.heard.clear();
        edits.disk = false;
        void load(s.doc?.slug);
      }
    }
  });
  return edits.last;
};
const save = () => write((slug) => ask('design.save', { slug, document: s.doc }));

// The core leaves out what is empty.
const whole = (doc) => ({ ...doc, frames: doc.frames ?? [], edges: doc.edges ?? [], tweaks: doc.tweaks ?? [], annotations: doc.annotations ?? [] });

const reset = () => Object.assign(s, { pin: null, note: '', stroke: null, element: null, undo: [], redo: [], tries: {}, sure: false });

// Reads the list, then the one that is wanted or the last that changed.
const load = async (slug = s.doc?.slug, frame, why) => {
  const turn = ++seq, stale = () => turn !== seq;
  s.loads = !s.doc;
  try {
    s.list = await ask('design.list', {});
    if (stale()) return;
    const known = s.list.some((one) => one.slug === slug);
    if (!known && why && s.doc) wrong(said(words.editMissing, { title: s.doc.title }));
    const next = known ? slug : s.list[0]?.slug;
    if (!next) {
      reset();
      return void Object.assign(s, { doc: null, html: {}, pages: {}, frame: null });
    }
    const { document: doc, frames, tokensCss, assetUrls } = await ask('design.get', { slug: next });
    if (stale()) return;
    if (why && known) wrong(why);
    show(whole(doc), frames, tokensCss, assetUrls, frame);
  } catch (problem) {
    if (!stale()) wrong(problem);
  } finally {
    if (!stale()) s.loads = false;
    draw();
  }
};

const show = (doc, html, tokens, files, frame) => {
  const other = s.doc?.slug !== doc.slug, has = (id) => doc.frames.some((one) => one.id === id);
  const same = !other && tokens === s.tokens && JSON.stringify(files) === JSON.stringify(s.files);
  const before = same ? s.html : {};
  if (other) {
    reset();
    s.pages = {};
    cam.moved = false;
    tell({ slug: doc.slug });
  }
  Object.assign(s, { doc, html, tokens, files });
  for (const { id } of doc.frames) if (!(id in s.pages) || before[id] !== html[id]) compose(id);
  for (const name of ['pin', 'stroke', 'element']) if (s[name] && !has(s[name].frameId)) s[name] = null;
  if (other || !has(s.frame)) s.frame = doc.frames[0]?.id ?? null;
  draw();
  queueMicrotask(() => {
    if (frame && has(frame)) goFrame(frame, true);
    else if (other) fitAll(true);
    doc.frames.forEach((one) => vary(one.id));
  });
};

const fitAll = (instant) => {
  const box = boundsOf(s.doc?.frames ?? []);
  cam.moved = false;
  if (box) cam.flyTo(cam.frame(box), instant === true);
};
const actual = () => {
  cam.moved = true;
  cam.flyTo({ ...cam.view, k: 1 });
};
const goFrame = (id, instant) => {
  const one = s.doc.frames.find((frame) => frame.id === id);
  if (!one) return;
  s.frame = id;
  cam.moved = true;
  cam.flyTo(cam.frame(one), instant);
};
const goTo = (one) => {
  goFrame(one.frameId);
  if (s.small) s.opens = false;
  if (one.selector) post(one.frameId, { type: 'highlight', selector: one.selector });
  draw();
};

// A press on the canvas moves it, one on a frame moves the frame.
const startPan = (event) => {
  const { target, currentTarget } = event;
  const bare = target === currentTarget || target.classList.contains('world') || target.classList.contains('empty');
  if (event.button !== 1 && (event.button !== 0 || (toolNow() !== 'hand' && !bare))) return;
  cam.moved = true;
  s.drags = { mode: 'pan', x: event.clientX, y: event.clientY, from: cam.view };
  cam.hold(true);
  cam.track(event.clientX, event.clientY, true);
  currentTarget.setPointerCapture(event.pointerId);
};
const grab = (what, frame, event, from = { x: event.clientX, y: event.clientY }) => {
  if (event.type === 'pointerdown' && event.button !== 0) return;
  event.stopPropagation();
  s.drags = { mode: what, ...from, from: { ...frame }, id: frame.id };
  cam.hold(true);
  root.querySelector('.canvas').setPointerCapture(event.pointerId);
};
const dragged = (event) => {
  if (!s.drags) return;
  const { mode: what, x, y, from, id } = s.drags, left = event.clientX - x, down = event.clientY - y;
  if (what === 'pan') {
    cam.track(event.clientX, event.clientY);
    return cam.panTo({ k: cam.view.k, x: from.x + left, y: from.y + down });
  }
  const dx = left / cam.view.k, dy = down / cam.view.k;
  const next = what === 'frame'
    ? { x: Math.round(from.x + dx), y: Math.round(from.y + dy) }
    : { width: between(120, Math.round(from.width + dx), 8000), height: between(80, Math.round(from.height + dy), 12000) };
  s.drags.went = true;
  s.doc = { ...s.doc, frames: s.doc.frames.map((one) => (one.id === id ? { ...one, ...next } : one)) };
  draw();
};
const dropped = () => {
  const was = s.drags;
  letGo();
  if (was?.mode === 'pan') cam.fling();
  else if (was?.went) void save();
};
const letGo = () => {
  if (!s.drags) return;
  s.drags = null;
  cam.hold(false);
};
