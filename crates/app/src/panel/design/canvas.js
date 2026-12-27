// The canvas: the frames where they are, the arrows between them, and what was said of them.
const SIDES = { top: [0.5, 0], right: [1, 0.5], bottom: [0.5, 1], left: [0, 0.5] };
const NORMAL = { top: [0, -1], right: [1, 0], bottom: [0, 1], left: [-1, 0] };

const sidesOf = (a, b) => {
  const dx = b.x + b.width / 2 - (a.x + a.width / 2), dy = b.y + b.height / 2 - (a.y + a.height / 2);
  if (Math.abs(dx) * a.height > Math.abs(dy) * a.width) return dx > 0 ? ['right', 'left'] : ['left', 'right'];
  return dy > 0 ? ['bottom', 'top'] : ['top', 'bottom'];
};

const curve = (edge, a, b) => {
  const [from, to] = sidesOf(a, b), s1 = edge.fromSide ?? from, s2 = edge.toSide ?? to;
  const on = (box, side) => [box.x + box.width * SIDES[side][0], box.y + box.height * SIDES[side][1]];
  const p1 = on(a, s1), p2 = on(b, s2);
  const dist = between(40, Math.hypot(p2[0] - p1[0], p2[1] - p1[1]) / 2, 200);
  const c1 = p1.map((at, nth) => at + NORMAL[s1][nth] * dist), c2 = p2.map((at, nth) => at + NORMAL[s2][nth] * dist);
  return { d: `M${p1} C${c1} ${c2} ${p2}`, mid: p1.map((at, nth) => (at + p2[nth] + 3 * (c1[nth] + c2[nth])) / 8) };
};

const edges = (doc) => {
  const scale = between(0.75, 1 / Math.max(0.15, cam.view.k), 3.5);
  const of = (id) => doc.frames.find((one) => one.id === id);
  return h('svg', { class: 'edges', 'aria-hidden': 'true' },
    h('defs', null, h('marker', { id: 'arrow', viewBox: '0 0 10 10', refX: 8, refY: 5, markerWidth: 6, markerHeight: 6, orient: 'auto-start-reverse' }, h('path', { d: 'M 1 2 L 8 5 L 1 8 z' }))),
    doc.edges.filter((edge) => of(edge.from) && of(edge.to)).map((edge) => {
      const { d, mid } = curve(edge, of(edge.from), of(edge.to));
      return h('g', { key: edge.id },
        h('path', { class: 'edge', d, 'marker-end': 'url(#arrow)' }),
        edge.label && h('g', { transform: `translate(${mid}) scale(${scale})` },
          h('rect', { x: -42, y: -11, width: 84, height: 22, rx: 11 }),
          h('text', { 'text-anchor': 'middle', 'dominant-baseline': 'central' }, edge.label)));
    }));
};

const line = (points) => points.map((one, nth) => `${nth ? 'L' : 'M'}${one.x},${one.y}`).join(' ');

// Where the pointer is in a frame, in its own pixels.
const within = (event, frame) => {
  const box = event.currentTarget.getBoundingClientRect();
  const at = (from, size, all) => between(0, Math.round((from * all) / Math.max(1, size)), all);
  return { x: at(event.clientX - box.left, box.width, frame.width), y: at(event.clientY - box.top, box.height, frame.height) };
};

const glass = (frame) => {
  const tool = toolNow();
  return h('div', {
    class: 'glass',
    'data-tool': tool,
    onpointerdown(event) {
      if (tool === 'hand' || event.button !== 0) return;
      event.stopPropagation();
      s.frame = frame.id;
      if (tool === 'select') s.lifts = { x: event.clientX, y: event.clientY, id: event.pointerId };
      if (tool === 'pin') s.pin = { frameId: frame.id, ...within(event, frame) };
      if (tool === 'draw') {
        event.currentTarget.setPointerCapture(event.pointerId);
        s.stroke = { frameId: frame.id, points: [within(event, frame)] };
      }
      draw();
    },
    onpointermove(event) {
      if (s.lifts) {
        const { x, y, id } = s.lifts;
        if (!(event.buttons & 1) || event.pointerId !== id) s.lifts = null;
        else if (Math.hypot(event.clientX - x, event.clientY - y) >= 4) {
          s.lifts = null;
          grab('frame', frame, event, { x, y });
        }
      } else if (s.stroke?.frameId === frame.id && s.stroke.points.length < 360) {
        s.stroke.points.push(within(event, frame));
        draw();
      }
    },
    onpointerup: () => endStroke(true),
    onpointercancel: () => endStroke(false),
    ondblclick(event) {
      if (tool !== 'select') return;
      event.stopPropagation();
      Object.assign(s, { frame: frame.id, tool: 'edit', opens: true, tab: 'edit' });
      modes();
      draw();
    },
  });
};

const endStroke = (whole) => {
  s.lifts = null;
  const { stroke } = s;
  if (!stroke) return;
  if (whole && stroke.points.length > 1) s.pin = { frameId: stroke.frameId, ...stroke.points[0], stroke: stroke.points };
  s.stroke = null;
  draw();
};

const board = (doc, frame) => {
  const own = doc.annotations.filter((one) => one.frameId === frame.id && !one.resolved);
  const pin = s.pin?.frameId === frame.id && s.pin;
  const strokes = [...own.filter((one) => one.stroke?.length > 1).map((one) => ['stroke', one.stroke])];
  if (pin?.stroke) strokes.push(['stroke now', pin.stroke]);
  if (s.stroke?.frameId === frame.id && s.stroke.points.length > 1) strokes.push(['stroke now', s.stroke.points]);
  const rim = s.rims[frame.id] ? (frame.device === 'mobile' ? ' phone' : ' screen') : '';
  const does = (name, said, act, more = '') => mark(name, said, { class: `small${more}`, onclick: act }, 12);
  return h('div', { key: frame.id, class: `board${s.frame === frame.id ? ' on' : ''}${rim}`, 'data-frame': frame.id, style: `transform:translate3d(${frame.x}px,${frame.y}px,0);width:${frame.width}px` },
    h('header', {
      onpointerdown(event) {
        s.frame = frame.id;
        if (toolNow() !== 'hand') grab('frame', frame, event);
        draw();
      },
    },
      h('span', { class: 'title', title: frame.title }, frame.title),
      h('span', { class: 'size' }, `${frame.width}×${frame.height}`),
      h('div', { class: 'acts', onpointerdown: (event) => event.stopPropagation() },
        does('smartphone', words.frameBezel, () => { s.rims[frame.id] = !s.rims[frame.id]; draw(); }),
        does('file-code', words.frameOpenSource, () => tell({ source: `${ROOT}/${doc.slug}/${frame.file}` })),
        does('copy', words.frameDuplicate, () => twin(frame)),
        does('trash', words.frameDelete, () => removeFrame(frame.id), ' danger'))),
    h('div', { class: 'stage', style: `width:${frame.width}px;height:${frame.height}px` },
      h('iframe', { title: frame.title, sandbox: 'allow-scripts', referrerpolicy: 'no-referrer', allow: "camera 'none'; microphone 'none'; geolocation 'none'", width: frame.width, height: frame.height, srcdoc: s.pages[frame.id] ?? '', onload: () => ready(frame.id) }),
      shielded() && glass(frame),
      h('svg', { class: 'strokes', viewBox: `0 0 ${frame.width} ${frame.height}`, 'aria-hidden': 'true' }, strokes.map(([kind, points]) => h('path', { class: kind, d: line(points) }))),
      own.map((one) => button({
        key: one.id, class: 'pin', style: `left:${one.x}px;top:${one.y}px`, title: one.text, 'aria-label': one.text,
        onclick(event) {
          event.stopPropagation();
          s.frame = frame.id;
          draw();
        },
      }, String(doc.annotations.indexOf(one) + 1))),
      pin && h('span', { class: 'pin now', style: `left:${pin.x}px;top:${pin.y}px`, 'aria-hidden': 'true' }, '•'),
      s.frame === frame.id && h('div', { class: 'corner', onpointerdown: (event) => grab('corner', frame, event) })));
};

const MAP = { w: 148, h: 92, pad: 10 };
const minimap = (doc) => {
  const v = cam.view, seen = { x: -v.x / v.k, y: -v.y / v.k, width: cam.w / v.k, height: cam.h / v.k };
  const all = boundsOf([...doc.frames, seen]), wide = all.width + 240, tall = all.height + 240;
  const scale = Math.min((MAP.w - MAP.pad * 2) / wide, (MAP.h - MAP.pad * 2) / tall);
  const ox = (MAP.w - wide * scale) / 2 - (all.x - 120) * scale, oy = (MAP.h - tall * scale) / 2 - (all.y - 120) * scale;
  const box = (one, least) => ({ x: one.x * scale + ox, y: one.y * scale + oy, width: Math.max(least, one.width * scale), height: Math.max(least * 0.75, one.height * scale), rx: 2 });
  const go = (event) => {
    const at = event.currentTarget.getBoundingClientRect();
    const x = (event.clientX - at.left - ox) / scale, y = (event.clientY - at.top - oy) / scale;
    cam.panTo({ k: v.k, x: cam.w / 2 - x * v.k, y: cam.h / 2 - y * v.k });
  };
  const end = () => {
    if (!s.maps) return;
    s.maps = false;
    cam.hold(false);
  };
  return h('div', { class: 'map card', title: words.minimap, onpointerdown: (event) => event.stopPropagation() },
    h('svg', {
      width: MAP.w, height: MAP.h, viewBox: `0 0 ${MAP.w} ${MAP.h}`, role: 'img', 'aria-label': words.minimap,
      onpointerdown(event) {
        if (event.button !== 0) return;
        s.maps = true;
        cam.hold(true);
        event.currentTarget.setPointerCapture(event.pointerId);
        go(event);
      },
      onpointermove: (event) => s.maps && go(event),
      onpointerup: end,
      onlostpointercapture: end,
      ondblclick: fitAll,
    },
      doc.frames.map((one) => h('rect', { key: one.id, class: one.id === s.frame ? 'on' : 'frame', ...box(one, 4) })),
      doc.annotations.filter((one) => !one.resolved).map((one) => {
        const of = doc.frames.find((frame) => frame.id === one.frameId);
        return of && h('circle', { key: one.id, cx: (of.x + one.x) * scale + ox, cy: (of.y + one.y) * scale + oy, r: 2.4 });
      }),
      h('rect', { class: 'seen', ...box(seen, 8) })));
};

const zoomBar = () => {
  const by = (factor) => () => cam.zoomAt(cam.w / 2, cam.h / 2, factor);
  const share = new Intl.NumberFormat(document.documentElement.lang, { style: 'percent', maximumFractionDigits: 0 });
  return h('div', { class: 'zoom card', onpointerdown: (event) => event.stopPropagation() },
    mark('minus', words.zoomOut, { onclick: by(1 / 1.25) }, 13),
    button({ class: 'share', title: words.zoomReset, onclick: () => actual() }, share.format(cam.view.k)),
    mark('plus', words.zoomIn, { onclick: by(1.25) }, 13),
    h('span', { class: 'rule' }),
    mark('maximize-2', words.zoomFit, { onclick: fitAll }, 13),
    mark('circle-question-mark', words.shortcuts, { class: s.help ? 'on' : null, 'aria-expanded': String(s.help), onclick() { s.help = !s.help; draw(); } }, 13),
    s.help && h('div', { class: 'help card', role: 'dialog', 'aria-label': words.shortcuts },
      h('strong', null, words.shortcuts),
      ['shortcutPan', 'shortcutZoom', 'shortcutFit', 'shortcutTools', 'shortcutPaste'].map((name) => h('span', null, words[name]))));
};

const canvas = (doc) => {
  const { x, y, k } = cam.view, step = Math.max(12, 24 * k);
  return h('div', {
    key: 'canvas', class: `canvas ${toolNow()}`, role: 'application', 'aria-label': doc.title, tabindex: '0',
    style: `background-position:${x}px ${y}px;background-size:${step}px ${step}px`,
    made: measured,
    onwheel: (event) => cam.wheel(event),
    onpointerdown: startPan, onpointermove: dragged, onpointerup: dropped, onpointercancel: letGo, onlostpointercapture: letGo,
  },
    !doc.frames.length && empty(words.noFramesTitle, words.noFramesBody, button({ class: 'accent', onclick: () => addFrame('desktop') }, icon('plus'), words.addFrame)),
    doc.frames.length > 0 && h('div', { class: 'world', style: `--inv-k:${between(0.75, 1 / Math.max(0.15, k), 4.5)};transform:translate3d(${x}px,${y}px,0) scale(${k})` },
      edges(doc), doc.frames.map((frame) => board(doc, frame))),
    doc.frames.length > 0 && zoomBar(),
    doc.frames.length > 0 && minimap(doc));
};
