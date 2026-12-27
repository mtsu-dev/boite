// What draws the page: a tree of plain objects, put in the place of the one before it. A node that stays is the same
// one, so that a frame does not load again and a field keeps what is typed in it.
const h = (tag, props, ...kids) => ({ tag, props: props ?? {}, kids });
const SVG = 'http://www.w3.org/2000/svg';
const DIRECT = new Set(['value', 'checked', 'disabled', 'srcdoc']);

const icon = (name, size = 14, stroke = 1.8) =>
  h('svg', { width: size, height: size, viewBox: '0 0 24 24', fill: 'none', stroke: 'currentColor', 'stroke-width': stroke, 'stroke-linecap': 'round', 'stroke-linejoin': 'round', 'aria-hidden': 'true' },
    ICONS[name].map(([tag, props]) => h(tag, props)));

// Each child by a name that stays when the one before it goes.
const named = (kids, at = '') => kids.flatMap((kid, nth) => {
  if (kid === null || kid === undefined || kid === false) return [];
  if (Array.isArray(kid)) return named(kid, `${at}${nth}.`);
  return [[`${at}${kid.props?.key ?? nth}`, kid]];
});

const set = (node, name, next, before) => {
  if (next === before || name === 'key' || name === 'made') return;
  if (name.startsWith('on')) node[name] = next ?? null;
  else if (name === 'style') node.style.cssText = next ?? '';
  else if (DIRECT.has(name)) node[name] = next ?? '';
  else if (next === false || next === null || next === undefined) node.removeAttribute(name);
  else node.setAttribute(name, next === true ? '' : next);
};

const make = (kid, within) => {
  if (!kid.tag) return document.createTextNode('');
  const space = kid.tag === 'svg' || within.namespaceURI === SVG ? SVG : 'http://www.w3.org/1999/xhtml';
  return document.createElementNS(space, kid.tag);
};

const fit = (node, kid) => {
  if (!kid.tag) {
    if (node.data !== String(kid)) node.data = String(kid);
    return;
  }
  const before = node.drawn ?? {};
  for (const name of Object.keys(before)) if (!(name in kid.props)) set(node, name, undefined, before[name]);
  // What a field holds comes after the ends it has.
  const names = Object.keys(kid.props).sort((a, b) => DIRECT.has(a) - DIRECT.has(b));
  for (const name of names) set(node, name, kid.props[name], before[name]);
  node.drawn = kid.props;
  fill(node, kid.kids);
};

const fill = (node, kids) => {
  const next = named(kids);
  const old = new Map([...node.childNodes].map((one) => [one.called, one]));
  const kept = next.map(([name, kid]) => {
    const one = old.get(name);
    const same = one && (kid.tag ? one.nodeType === 1 && one.localName === kid.tag.toLowerCase() || one.localName === kid.tag : one.nodeType === 3);
    if (same) old.delete(name);
    return same ? one : null;
  });
  for (const one of old.values()) one.remove();
  let at = node.firstChild;
  next.forEach(([name, kid], nth) => {
    const one = kept[nth] ?? make(kid, node);
    one.called = name;
    if (one === at) at = at.nextSibling;
    else node.insertBefore(one, at);
    fit(one, kid);
    if (!kept[nth]) kid.props?.made?.(one);
  });
};

let waits = false;
// Draws once for all that one event changed.
const draw = () => {
  if (waits) return;
  waits = true;
  queueMicrotask(() => {
    waits = false;
    if (words) fill(root, page());
  });
};

const button = (props, ...kids) => h('button', { type: 'button', ...props }, ...kids);
// One that has no words of its own.
const mark = (name, said, props, size) => button({ title: said, 'aria-label': said, ...props }, icon(name, size));
