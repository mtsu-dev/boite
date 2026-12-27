// What is over the canvas: the bar of its tools, what it asks and what it says.
const TOOLS = [
  ['select', 'mouse-pointer-2', 'toolSelect'],
  ['hand', 'hand', 'toolHand'],
  ['pick', 'crosshair', 'toolPick'],
  ['pin', 'message-square-plus', 'toolPin'],
  ['draw', 'pencil', 'toolDraw'],
  ['edit', 'pen-tool', 'toolEdit'],
];
const counted = (count) => said(count === 1 ? words.sendPin : words.sendPins, { count });

const close = (back) => {
  const name = s.menu;
  s.menu = null;
  draw();
  if (back) root.querySelector(`[data-menu="${name}"]`)?.focus();
};

const menu = (name, title, items, ...shown) => {
  const open = s.menu === name;
  const rows = () => [...root.querySelectorAll('[role=menuitem]')];
  const move = (event) => {
    if (!open || event.isComposing) return;
    const all = rows(), at = all.indexOf(document.activeElement), end = all.length - 1;
    const to = { ArrowDown: at < end ? at + 1 : 0, ArrowUp: at > 0 ? at - 1 : end, Home: 0, End: end }[event.key];
    if (event.key === 'Escape') close(true);
    else if (event.key === 'Tab') return close();
    else if (to !== undefined) all[to].focus();
    else return;
    event.preventDefault();
    event.stopPropagation();
  };
  return h('div', { class: 'menu', onkeydown: move },
    button({
      class: 'chip', title, 'aria-label': title, 'aria-haspopup': 'menu', 'aria-expanded': String(open), 'data-menu': name,
      onclick(event) {
        if (open) return close();
        s.menu = name;
        draw();
        if (!event.detail) queueMicrotask(() => rows()[0]?.focus());
      },
    }, ...shown),
    open && h('div', { class: 'list', role: 'menu', 'aria-label': title }, items.map(({ id, label, hint, act }) =>
      button({ key: id, role: 'menuitem', tabindex: '-1', onclick() { close(true); act(); } }, h('span', null, label), hint && h('small', null, hint)))));
};

const toolbar = () => {
  const { doc } = s, open = doc ? doc.annotations.filter((one) => !one.resolved).length : 0, now = toolNow();
  const known = s.list.map((one) => ({ id: one.slug, label: one.title, hint: String(one.frameCount), act: () => load(one.slug) }));
  const sizes = [['desktop', words.frameDesktop], ['tablet', words.frameTablet], ['mobile', words.frameMobile]];
  const kind = doc?.source?.kind;
  return h('header', { key: 'bar', class: 'bar tools' },
    h('div', { class: 'group' },
      known.length
        ? menu('designs', words.selectDesign, known, icon('layout-grid', 13), h('span', { class: 'name' }, doc?.title ?? words.heading))
        : h('span', { class: 'name' }, words.heading),
      kind && kind !== 'boite' && h('span', { class: 'badge', title: said(words.sourceBadge, { source: kind }) }, kind),
      mark('plus', words.newDesign, { onclick: () => begin(!s.creates) }),
      button({ title: words.import, 'aria-label': words.import, onclick: openImport }, icon('file-up'), h('span', { class: 'wide' }, words.import)),
      doc && menu('add', words.addFrame, sizes.map(([id, label]) => ({ id, label, act: () => addFrame(id) })), icon('plus', 13), h('span', { class: 'wide' }, words.addFrame)),
      doc && mark('trash', words.deleteDesign, { class: 'danger', onclick() { s.sure = !s.sure; draw(); } }, 13)),
    doc && h('div', { class: 'group', role: 'toolbar', 'aria-label': words.heading }, TOOLS.map(([id, sign, name]) =>
      mark(sign, words[name], { key: id, class: now === id ? 'on' : null, 'aria-pressed': String(now === id), onclick: () => take(s.tool === id && id !== 'hand' ? 'select' : id) }))),
    doc && h('div', { class: 'group' },
      open > 0 && button({ class: 'accent', title: counted(open), 'aria-label': counted(open), onclick: sendPins }, icon('send', 13), String(open)),
      mark('panel-right', words.inspector, { class: s.opens ? 'on' : null, 'aria-pressed': String(s.opens), onclick() { s.opens = !s.opens; draw(); } })));
};

const begin = (creates) => {
  Object.assign(s, { creates, title: '' });
  draw();
  if (creates) queueMicrotask(() => root.querySelector('.creates input')?.focus());
};

const onEscape = (act) => (event) => {
  if (event.key !== 'Escape' || event.isComposing) return;
  event.preventDefault();
  event.stopPropagation();
  act();
  root.querySelector('.canvas')?.focus();
};

const banners = () => [
  s.creates && h('form', {
    key: 'creates', class: 'bar creates', onkeydown: onEscape(() => begin(false)),
    onsubmit(event) {
      event.preventDefault();
      if (s.title.trim() && !s.making) create();
    },
  },
    h('input', { type: 'text', placeholder: words.newDesignPlaceholder, 'aria-label': words.newDesignTitle, value: s.title, oninput: (event) => { s.title = event.target.value; draw(); } }),
    h('label', null, h('input', { type: 'checkbox', checked: s.seeds, onchange: (event) => { s.seeds = event.target.checked; draw(); } }), h('span', null, words.createFromProject)),
    h('button', { type: 'submit', class: 'accent', disabled: !s.title.trim() || s.making }, words.create),
    button({ onclick: () => begin(false) }, words.cancel)),
  s.sure && s.doc && h('div', { key: 'sure', class: 'bar sure', role: 'alertdialog', 'aria-label': words.deleteDesign, onkeydown: onEscape(() => { s.sure = false; draw(); }) },
    h('span', { class: 'says' }, said(words.deleteConfirm, { title: s.doc.title })),
    button({ class: 'removes', onclick: removeDesign }, words.deleteDesign),
    button({ onclick() { s.sure = false; draw(); } }, words.cancel)),
  s.notice && h('div', { key: 'notice', class: 'toast', role: 'status' }, s.notice),
  s.error && h('div', { key: 'error', class: 'toast wrong', role: 'alert' }, h('span', null, s.error),
    mark('x', words.close, { class: 'small', onclick() { s.error = null; draw(); } }, 12)),
];

const pinForm = () => h('form', {
  key: 'pin', class: 'bar note', onkeydown: onEscape(() => { Object.assign(s, { pin: null, note: '' }); draw(); }),
  onsubmit(event) {
    event.preventDefault();
    if (s.note.trim()) annotate({ annotation: { ...s.pin, text: s.note.trim() } });
  },
},
  h('input', { type: 'text', made: (one) => one.focus(), placeholder: words.pinPrompt, 'aria-label': words.pinPrompt, value: s.note, oninput: (event) => { s.note = event.target.value; draw(); } }),
  h('button', { type: 'submit', class: 'accent', disabled: !s.note.trim() }, words.pinAdd),
  button({ onclick() { Object.assign(s, { pin: null, note: '' }); draw(); } }, words.cancel));

const empty = (title, body, ...acts) => h('div', { key: 'empty', class: 'empty' },
  title && h('h3', null, title), h('p', null, body), acts.length > 0 && h('div', { class: 'group' }, acts));

const nothing = () => h('div', { key: 'nothing', class: 'none' },
  empty(words.emptyTitle, words.emptyBody,
    button({ class: 'accent', onclick: () => begin(true) }, icon('plus'), words.newDesign),
    button({ onclick: openImport }, icon('file-up'), words.import)),
  h('small', null, words.importDropHint));

// What another tool made comes in by a file, an address or its text.
const openImport = () => {
  s.brings = { tab: 'file', file: null, url: '', token: '', html: '', title: '', busy: false, wrong: null, from: document.activeElement };
  draw();
};
const closeImport = () => {
  if (s.brings?.busy) return;
  const { from } = s.brings;
  s.brings = null;
  draw();
  queueMicrotask(() => (from?.isConnected ? from : root.querySelector('.canvas'))?.focus());
};

const importDialog = () => {
  const one = s.brings, busy = one.busy;
  const has = { file: one.file, url: one.url.trim(), html: one.html.trim() }[one.tab];
  const typed = (name, label, tag, props) => h('label', { key: name }, h('span', null, label),
    h(tag, { ...props, value: one[name], oninput: (event) => { one[name] = event.target.value; draw(); } }));
  const tab = (id, sign, label) => button({ key: id, role: 'tab', 'aria-selected': String(one.tab === id), class: one.tab === id ? 'on' : null, onclick() { Object.assign(one, { tab: id, wrong: null }); draw(); } }, icon(sign, 13), label);
  const keys = (event) => {
    if (event.key === 'Escape' && !event.isComposing) closeImport();
    else if (event.key === 'Tab') {
      const all = [...event.currentTarget.querySelectorAll('button,input,textarea')].filter((field) => !field.disabled);
      const last = event.shiftKey ? all[0] : all.at(-1);
      if (document.activeElement !== last && document.activeElement !== event.currentTarget) return;
      (event.shiftKey ? all.at(-1) : all[0]).focus();
    } else return;
    event.preventDefault();
    event.stopPropagation();
  };
  return h('div', { key: 'import', class: 'behind', onclick: (event) => event.target === event.currentTarget && closeImport() },
    h('div', { class: 'dialog', role: 'dialog', 'aria-modal': 'true', 'aria-label': words.importTitle, tabindex: '-1', made: (node) => node.focus(), onkeydown: keys },
      h('header', null, h('h3', null, words.importTitle), mark('x', words.close, { class: 'small', disabled: busy, onclick: closeImport }, 15)),
      h('div', { class: 'tabs', role: 'tablist' }, tab('file', 'file-up', words.importTabFile), tab('url', 'link-2', words.importTabFigmaUrl), tab('html', 'code-xml', words.importTabHtml)),
      h('div', { class: 'fields' },
        one.tab === 'file' && h('label', { class: 'drop' }, icon('file-up', 20, 1.6), h('span', null, one.file?.name ?? words.importFileLabel),
          h('input', { type: 'file', accept: '.fig,.zip,.html,.htm', 'aria-label': words.importFileLabel, onchange: (event) => { one.file = event.target.files?.[0] ?? null; draw(); } })),
        one.tab === 'url' && [
          typed('url', words.importFigmaUrlLabel, 'input', { type: 'url', placeholder: words.importFigmaUrlPlaceholder }),
          typed('token', words.importFigmaTokenLabel, 'input', { type: 'password', placeholder: words.importFigmaTokenPlaceholder }),
        ],
        one.tab === 'html' && typed('html', words.importHtmlLabel, 'textarea', { rows: 6, placeholder: words.importHtmlPlaceholder }),
        typed('title', words.importTitleLabel, 'input', { type: 'text' }),
        one.wrong && h('p', { class: 'why', role: 'alert' }, one.wrong)),
      h('footer', null,
        button({ disabled: busy, onclick: closeImport }, words.cancel),
        button({ class: 'accent', disabled: busy || !has, onclick: submitImport }, busy ? words.importing : words.importAction))));
};
