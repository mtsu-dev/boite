// Beside the canvas: the variables of the style, the element that is edited, and what was said.
const STYLES = [['fontSize', 'editFontSize'], ['fontWeight', 'editFontWeight'], ['padding', 'editPadding'], ['gap', 'editGap'], ['borderRadius', 'editRadius']];

const sixOf = (value) => {
  const short = /^#?([\da-f]{3}|[\da-f]{6})$/i.exec(value.trim())?.[1].toLowerCase();
  return short && `#${short.length === 3 ? [...short].map((one) => one + one).join('') : short}`;
};
const hexOf = (colour) => {
  const all = /^rgba?\(\s*(\d+)[\s,]+(\d+)[\s,]+(\d+)(?:\s*[,/]\s*1(?:\.0+)?)?\s*\)$/.exec(colour);
  return sixOf(colour) ?? (all && `#${all.slice(1, 4).map((one) => between(0, Number(one), 255).toString(16).padStart(2, '0')).join('')}`);
};
const inkOf = (name) => hexOf(getComputedStyle(document.documentElement).getPropertyValue(name).trim()) ?? '#000000';
const lightOf = (hex) => [0.2126, 0.7152, 0.0722].reduce((all, share, nth) => {
  const one = parseInt(hex.slice(1 + nth * 2, 3 + nth * 2), 16) / 255;
  return all + share * (one <= 0.04045 ? one / 12.92 : ((one + 0.055) / 1.055) ** 2.4);
}, 0);
const contrast = (a, b) => {
  const [low, high] = [lightOf(a), lightOf(b)].sort((x, y) => x - y);
  return (high + 0.05) / (low + 0.05);
};

const tweak = (one) => {
  const value = s.tries[one.id] ?? one.value;
  const goes = (last, unit = '') => (event) => turn(one, event.target.value + unit, last);
  let field;
  if (one.kind === 'color') {
    field = h('div', { class: 'row' },
      h('input', { type: 'color', 'aria-label': one.label, value: hexOf(value) ?? inkOf('--color-accent'), oninput: goes(false), onchange: goes(true) }),
      h('input', { type: 'text', 'aria-label': one.variable, value, onchange: goes(true) }));
  } else if (one.kind === 'range') {
    const unit = one.unit ?? 'px', number = parseFloat(value);
    field = h('div', { class: 'row' },
      h('input', { type: 'range', 'aria-label': one.label, min: one.min ?? 0, max: one.max ?? 48, step: one.step ?? 1, value: String(Number.isFinite(number) ? number : one.min ?? 0), oninput: goes(false, unit), onchange: goes(true, unit) }),
      h('span', { class: 'value' }, value));
  } else {
    const on = value === '1' || value === 'true', all = one.kind === 'choice' && one.options;
    const choice = (name, is, next) => button({ key: name, class: is ? 'choice on' : 'choice', 'aria-pressed': String(is), onclick: () => turn(one, next, true) }, name);
    field = h('div', { class: 'choices', role: 'group', 'aria-label': one.label }, all ? all.map((name) => choice(name, name === value, name)) : choice(value, on, on ? '0' : '1'));
  }
  return h('div', { key: one.id, class: 'tweak' }, h('div', { class: 'head' }, h('span', null, one.label), h('code', null, one.variable)), field);
};

const element = () => {
  const one = s.element, [ink, ground] = [hexOf(one.styles.color), hexOf(one.styles.backgroundColor)];
  const ratio = ink && ground && contrast(ink, ground);
  const ask = (what) => post(one.frameId, what);
  const colour = (prop, label, none) => h('label', null, h('span', null, label),
    h('span', { class: 'check' }, h('span', { style: `background:${one.styles[prop]}` },
      h('input', { type: 'color', value: hexOf(one.styles[prop]) ?? inkOf(none), oninput: (event) => ask({ type: 'patch-style', prop, value: event.target.value, commit: false }), onchange: (event) => ask({ type: 'patch-style', prop, value: event.target.value, commit: true }) }))));
  return [
    h('div', { class: 'chosen' }, h('code', null, `<${one.tag}>`), h('span', { title: one.selector }, one.selector)),
    ratio && h('div', { class: ratio >= 4.5 ? 'ratio good' : 'ratio low' }, h('span', null, words.editContrast), h('strong', null, `${ratio.toFixed(1)}:1 ${ratio >= 4.5 ? 'AA' : words.editContrastLow}`)),
    h('label', null, h('span', null, words.editText), h('input', { type: 'text', value: one.text, onchange: (event) => ask({ type: 'patch-text', text: event.target.value }) })),
    h('div', { class: 'two' }, colour('color', words.editColor, '--color-foreground'), colour('backgroundColor', words.editBackground, '--color-background')),
    h('div', { class: 'two' }, STYLES.map(([prop, name]) => h('label', { key: prop, class: prop === 'borderRadius' ? 'both' : null }, h('span', null, words[name]),
      h('input', { type: 'text', value: one.styles[prop], onchange: (event) => ask({ type: 'patch-style', prop, value: event.target.value, commit: true }) })))),
    h('div', { class: 'two' },
      button({ class: 'small', onclick: () => ask({ type: 'duplicate' }) }, icon('copy', 13), words.editDuplicate),
      button({ class: 'small danger', onclick() { ask({ type: 'delete' }); s.element = null; draw(); } }, icon('trash', 13), words.editDelete)),
  ];
};

const editing = () => {
  const frame = s.element?.frameId ?? s.frame;
  if (frame && scripted(s.html[frame] ?? '')) return empty(null, words.editScriptedDisabled);
  return [
    h('div', { class: 'two' },
      button({ class: 'small', disabled: !s.undo.length, onclick: () => step(false) }, icon('rotate-ccw', 13), words.editUndo),
      button({ class: 'small', disabled: !s.redo.length, onclick: () => step(true) }, icon('rotate-cw', 13), words.editRedo)),
    s.element ? element() : empty(null, words.noSelection),
  ];
};

const pins = (doc) => {
  const open = doc.annotations.filter((one) => !one.resolved).length;
  return [
    button({ class: open ? 'send accent' : 'send', disabled: !open, onclick: sendPins }, icon('send', 13), open ? counted(open) : words.sendPinsEmpty),
    !doc.annotations.length && empty(null, words.noPins),
    doc.annotations.map((one, nth) => h('div', { key: one.id, class: one.resolved ? 'said over' : 'said' },
      button({ class: 'goes', onclick: () => goTo(one) },
        h('span', { class: 'head' }, h('strong', null, `#${nth + 1}`), h('span', null, doc.frames.find((frame) => frame.id === one.frameId)?.title ?? one.frameId)),
        one.selector && h('code', null, one.selector),
        h('span', { class: 'text' }, one.text)),
      h('div', { class: 'foot' },
        button({ class: 'small', onclick: () => annotate({ resolveId: one.id, resolved: !one.resolved }) }, icon('check', 12, 2), one.resolved ? words.pinReopen : words.pinResolve),
        mark('trash', words.pinDelete, { class: 'small danger', onclick: () => annotate({ removeId: one.id }) }, 12)))),
  ];
};

const inspector = (doc) => {
  const open = doc.annotations.filter((one) => !one.resolved).length;
  const tab = (id, label, count, more) => button({ key: id, role: 'tab', 'aria-selected': String(s.tab === id), class: s.tab === id ? 'on' : null, onclick() { s.tab = id; draw(); } },
    h('span', null, label), count > 0 && h('small', { class: more }, String(count)));
  return h('aside', { key: 'inspector', class: s.small ? 'inspector over' : 'inspector', 'aria-label': words.inspector },
    h('div', { class: 'tabs', role: 'tablist' },
      tab('tweaks', words.tabTweaks, doc.tweaks.length), tab('edit', words.tabEdit, 0), tab('pins', words.tabPins, open, 'accent'),
      s.small && mark('x', words.closeInspector, { class: 'closes', onclick() { s.opens = false; draw(); } })),
    h('div', { key: s.tab, class: 'inside' },
      s.tab === 'edit' ? editing() : s.tab === 'pins' ? pins(doc) : [
        button({ onclick: extract }, icon('sparkles', 13), words.extractSystem),
        doc.tweaks.length ? doc.tweaks.map(tweak) : empty(null, words.noTweaks),
      ]));
};
