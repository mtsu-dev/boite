// What a person has done to a design.
const step64 = 0x8000;
const base64 = async (file) => {
  const bytes = new Uint8Array(await file.arrayBuffer());
  let all = '';
  for (let at = 0; at < bytes.length; at += step64) all += String.fromCharCode(...bytes.subarray(at, at + step64));
  return btoa(all);
};
const sourceOf = async (file) => {
  if (file.size > LARGEST) throw new Error(words.importTooLarge);
  const kind = /\.(fig|zip|html?)$/i.exec(file.name)?.[1].toLowerCase(), fileName = file.name;
  if (kind === 'fig') return { kind: 'figma-file', bytesBase64: await base64(file), fileName };
  if (kind === 'zip') return { kind: 'claude-design', zipBase64: await base64(file), fileName };
  return kind ? { kind: 'claude-design', html: await file.text(), fileName } : null;
};

const bring = async (source, title) => {
  const { document: doc, warnings } = await ask('design.import', { source, ...(title && { title }) });
  await load(doc.slug);
  if (warnings?.length) notice(warnings[0]);
};
const submitImport = async () => {
  const one = s.brings;
  Object.assign(one, { busy: true, wrong: null });
  draw();
  try {
    const { tab, file, url, token, html } = one;
    let source = { kind: 'figma-api', url: url.trim(), ...(token.trim() && { token: token.trim() }) };
    if (tab === 'file') source = await sourceOf(file);
    else if (tab === 'html') source = { kind: /\(figma\)|data-buffer=/.test(html) ? 'figma-clipboard' : 'claude-design', html: html.trim() };
    if (!source) throw new Error(words.importFileLabel);
    await bring(source, one.title.trim());
    one.busy = false;
    closeImport();
  } catch (why) {
    Object.assign(one, { busy: false, wrong: why.message });
    draw();
  }
};

const create = async () => {
  s.making = true;
  draw();
  try {
    const made = await ask('design.create', { title: s.title.trim(), fromProjectTokens: s.seeds });
    begin(false);
    await load(made.slug);
  } catch (why) {
    wrong(why);
  } finally {
    s.making = false;
    draw();
  }
};
// One that goes to the core alone, and after which the design is read again.
const does = (method, params, then) => async () => {
  try {
    await then(await ask(method, params));
  } catch (why) {
    wrong(why);
  }
};
const removeDesign = () => {
  const { slug } = s.doc;
  s.sure = false;
  draw();
  return does('design.delete', { slug }, () => load(s.list.find((one) => one.slug !== slug)?.slug))();
};
const extract = () => {
  const { slug } = s.doc;
  return does('design.extractSystem', { slug }, async ({ tokenCount }) => {
    await load(slug);
    notice(said(words.extractDone, { count: tokenCount }));
  })();
};

const SIZES = { desktop: [1280, 800, 'Desktop'], tablet: [820, 1080, 'Tablet'], mobile: [390, 844, 'Mobile'] };
const addFrame = (device) => {
  const { slug, frames } = s.doc, [width, height, label] = SIZES[device];
  let nth = frames.length + 1;
  while (frames.some((one) => one.id === `${device}-${nth}`)) nth++;
  const id = `${device}-${nth}`, title = `${label} ${nth}`;
  const frame = { id, title, file: `frames/${id}.html`, x: 0, y: 0, width, height, device };
  const html = `<!doctype html>\n<html><head><meta charset="utf-8"><link rel="stylesheet" href="../tokens.css"><style>body{margin:0;padding:32px;font-family:var(--font-sans,system-ui);background:var(--bg,Canvas);color:var(--text,CanvasText)}</style></head><body><h1>${title}</h1></body></html>\n`;
  return does('design.frame.write', { slug, frame, html }, () => load(slug, id))();
};
const twin = (frame) => {
  const { slug, frames } = s.doc, stem = `${frame.id.slice(0, 48)}-copy`, end = words.frameCopySuffix;
  let id = stem;
  for (let nth = 2; frames.some((one) => one.id === id); nth++) id = `${stem}-${nth}`;
  const copy = { ...frame, id, title: `${frame.title.slice(0, 119 - end.length)} ${end}`, file: `frames/${id}.html`, x: frame.x + frame.width + 64 };
  return does('design.frame.write', { slug, frame: copy, html: s.html[frame.id] ?? '' }, () => load(slug, id))();
};
const removeFrame = (id) => {
  const { slug } = s.doc;
  return does('design.frame.remove', { slug, frameId: id }, () => {
    for (const name of ['undo', 'redo']) s[name] = s[name].filter((one) => one.id !== id);
    return load(slug);
  })();
};

const annotate = (change) => write((slug) => ask('design.annotate', { slug, ...change }), () => {
  if (change.annotation) Object.assign(s, { pin: null, note: '', opens: true, tab: 'pins' });
});

const cardOf = (more) => ({ id: newName(), url: 'about:srcdoc', ...more });
const sendPins = () => {
  const { slug, title, frames, annotations } = s.doc, open = annotations.filter((one) => !one.resolved);
  const pins = open.slice(0, PINS).map((one) => {
    const frame = frames.find((other) => other.id === one.frameId);
    const design = {
      slug, frameId: one.frameId, pinId: one.id, title: title.slice(0, 200),
      ...(frame && { frameTitle: frame.title.slice(0, 200), frameFile: frame.file.slice(0, 240) }),
      ...(one.stroke?.length && { hasStroke: true }), ...(one.author && { author: one.author }),
    };
    return cardOf({ selector: (one.selector ?? '').slice(0, 1000), text: one.text, bounds: { x: Math.round(one.x), y: Math.round(one.y), width: 0, height: 0 }, design });
  });
  if (pins.length) tell({ pins: { slug, pins } });
  // What the message has now, once the window has put them there.
  s.sent = open.length;
};
const sent = (count) => {
  const text = count < s.sent ? words.pinsLimited : count === 1 ? words.pinAttached : words.pinsSent;
  notice(said(text, { count, total: s.sent, limit: PINS }));
};

const turn = ({ id, variable }, value, last) => {
  s.doc.frames.forEach((one) => post(one.id, { type: 'tweaks', vars: { [variable]: value } }));
  if (last) {
    delete s.tries[id];
    s.doc = { ...s.doc, tweaks: s.doc.tweaks.map((one) => (one.id === id ? { ...one, value } : one)) };
    void save();
  } else s.tries[id] = value;
  draw();
};

const rewrite = (id, html) => {
  s.html = { ...s.html, [id]: html };
  const known = s.doc.frames.find((one) => one.id === id);
  return write((slug) => ask('design.frame.write', { slug, frame: s.doc.frames.find((one) => one.id === id) ?? known, html }));
};
const edited = (id, html) => {
  s.undo = [...s.undo.slice(-24), { id, html: s.html[id] ?? '' }];
  s.redo = [];
  draw();
  return rewrite(id, restored(html, s.files));
};
const step = (redo) => {
  const [from, to] = redo ? [s.redo, s.undo] : [s.undo, s.redo], one = from.pop();
  if (!one || !s.doc.frames.some((frame) => frame.id === one.id)) return draw();
  to.push({ id: one.id, html: s.html[one.id] ?? '' });
  s.element = null;
  void rewrite(one.id, one.html);
  compose(one.id);
  draw();
};
