// What Boite does inside a page, in a world of its own: it reads the page's elements, and no script of the page can
// see it. Rust calls one function at a time and receives plain data. An error thrown here is a sentence for the agent.
(() => {
  if (globalThis.boite) return;
  // An element keeps its ref for as long as it stays in the page. `listed` is what each was shown as, to find it again.
  const refs = new Map(), ids = new WeakMap(), listed = new Map();
  let last = 0, changed = performance.now();
  new MutationObserver(() => { changed = performance.now(); })
    .observe(document, { subtree: true, childList: true, attributes: true, characterData: true });

  // --- What an element is ---

  const TAGS = { A: 'link', BUTTON: 'button', TEXTAREA: 'textbox', SUMMARY: 'button', H1: 'heading', H2: 'heading', H3: 'heading', H4: 'heading', H5: 'heading', H6: 'heading', NAV: 'navigation', MAIN: 'main', FORM: 'form', UL: 'list', OL: 'list', LI: 'listitem', TABLE: 'table', TR: 'row', TD: 'cell', TH: 'columnheader', DIALOG: 'dialog', ASIDE: 'complementary', OPTION: 'option', IFRAME: 'iframe', FRAME: 'iframe', FIELDSET: 'group' };
  const INPUTS = { checkbox: 'checkbox', radio: 'radio', button: 'button', submit: 'button', reset: 'button', image: 'button', file: 'button', range: 'slider', number: 'spinbutton', search: 'searchbox', hidden: null };
  const ACTS = new Set(['link', 'button', 'textbox', 'searchbox', 'checkbox', 'radio', 'combobox', 'listbox', 'option', 'slider', 'spinbutton', 'switch', 'tab', 'menuitem', 'menuitemcheckbox', 'menuitemradio', 'treeitem', 'clickable']);
  const HOLDS = new Set(['navigation', 'main', 'form', 'list', 'listitem', 'table', 'row', 'cell', 'columnheader', 'dialog', 'complementary', 'region', 'banner', 'contentinfo', 'group', 'tablist', 'menu', 'menubar', 'tree', 'grid']);
  const WRAPS = new Set(['link', 'button', 'listitem', 'option', 'tab', 'menuitem', 'treeitem']);
  const TICKS = new Set(['checkbox', 'radio', 'switch', 'menuitemcheckbox', 'menuitemradio']);
  const TYPED = new Set(['textbox', 'searchbox', 'spinbutton', 'slider']);
  const SILENT = new Set(['SCRIPT', 'STYLE', 'NOSCRIPT', 'TEMPLATE', 'HEAD', 'META', 'LINK', 'svg', 'SVG']);
  const PLAIN = new Set(['DIV', 'SPAN', 'LI', 'TD', 'I', 'IMG', 'P', 'SECTION', 'ARTICLE']);
  const CONTROLS = 'a[href],button,input,select,textarea,[role=button],[role=link],[role=checkbox],[role=menuitem],[role=option],[role=tab]';

  const line = (text, most) => {
    const flat = String(text ?? '').replace(/\s+/g, ' ').trim();
    return flat.length > most ? flat.slice(0, most - 3) + '...' : flat;
  };
  const styleOf = el => getComputedStyle(el);
  const visible = el => el.checkVisibility({ visibilityProperty: true });
  const sized = el => { const box = el.getBoundingClientRect(); return box.width > 0 && box.height > 0; };
  const drawn = el => visible(el) && sized(el);
  const role = el => {
    const said = el.getAttribute('role');
    if (said) return said.split(' ')[0];
    switch (el.tagName) {
      case 'INPUT': return el.type in INPUTS ? INPUTS[el.type] : 'textbox';
      case 'A': return el.hasAttribute('href') ? 'link' : null;
      case 'SELECT': return el.multiple || el.size > 1 ? 'listbox' : 'combobox';
      case 'IMG': return el.alt ? 'img' : null;
      case 'HEADER': return el.closest('article,aside,main,nav,section') ? null : 'banner';
      case 'FOOTER': return el.closest('article,aside,main,nav,section') ? null : 'contentinfo';
      case 'SECTION': return el.matches('[aria-label],[aria-labelledby]') ? 'region' : null;
    }
    return el.isContentEditable && el.hasAttribute('contenteditable') ? 'textbox' : TAGS[el.tagName] ?? null;
  };
  // An element that only a script made clickable: a card, a cell of a calendar. The hand is inherited, so only the
  // element that sets it counts, and one that holds real controls leaves it to them.
  const clickable = el => {
    if (!PLAIN.has(el.tagName)) return false;
    const stop = el.getAttribute('tabindex');
    if (!el.hasAttribute('onclick') && !(stop !== null && Number(stop) >= 0)) {
      if (styleOf(el).cursor !== 'pointer') return false;
      if (el.parentElement && styleOf(el.parentElement).cursor === 'pointer') return false;
    }
    return !el.querySelector(CONTROLS) && sized(el);
  };
  const kind = el => role(el) ?? (visible(el) && clickable(el) ? 'clickable' : null);
  const isLong = el => line(el.innerText, 200).length > 100;
  const name = (el, is, acting) => {
    const label = (el.getAttribute('aria-labelledby') ?? '').split(/\s+/).map(id => id && el.ownerDocument.getElementById(id)?.innerText).filter(Boolean).join(' ');
    const said = el.getAttribute('aria-label') || label;
    if (said) return line(said, 100);
    if (el.tagName === 'IMG' || el.type === 'image') return line(el.alt, 100);
    if (el.matches('input,textarea,select')) {
      const own = el.labels?.[0]?.innerText;
      if (own) return line(own, 100);
      if (['button', 'submit', 'reset'].includes(el.type)) return line(el.value || (el.type === 'submit' ? 'Submit' : ''), 100);
      return line(el.title || el.getAttribute('placeholder') || el.name, 100);
    }
    if (is === 'iframe') return line(el.title || el.name || el.getAttribute('src'), 100);
    // The text of a container is listed under it.
    if ((HOLDS.has(is) && is !== 'columnheader') || (is === 'clickable' && !acting && isLong(el))) return line(el.title, 100);
    const icon = () => { const inner = el.querySelector('img[alt],[aria-label],svg title'); return inner?.getAttribute('alt') || inner?.getAttribute('aria-label') || inner?.textContent || el.title; };
    return line(el.innerText || el.textContent, 100) || line(icon(), 100);
  };
  const ticked = el => el.tagName === 'INPUT' ? el.checked : el.getAttribute('aria-checked') === 'true';
  const quoted = text => JSON.stringify(text);
  const describe = (el, is, called, ref, urls, hint) => {
    const held = ' [' + (is === 'heading' ? 'level=' + (el.getAttribute('aria-level') || el.tagName.slice(1)) : ticked(el) ? 'checked' : 'unchecked') + ']';
    let text = is + (called && ' ' + quoted(called)) + (ref ? ` [ref=${ref}]` : '') + (is === 'heading' || TICKS.has(is) ? held : '');
    if (el.disabled || el.getAttribute('aria-disabled') === 'true') text += ' [disabled]';
    if (el.hasAttribute('aria-expanded')) text += ` [expanded=${el.getAttribute('aria-expanded')}]`;
    if (el.getAttribute('aria-selected') === 'true' || (is === 'tab' && el.hasAttribute('aria-current'))) text += ' [selected]';
    if (urls && is === 'link' && el.href) text += ` [url=${el.href}]`;
    if (hint) text += ' hint=' + quoted(hint);
    if (el.tagName === 'SELECT') {
      const options = [...el.options], more = options.length > 25 ? ` +${options.length - 25}` : '';
      return `${text}: ${quoted(line([...el.selectedOptions].map(one => one.text).join(', '), 80))} [options=${quoted(options.slice(0, 25).map(one => line(one.text, 40)))}${more}]`;
    }
    if (!TYPED.has(is)) return text;
    // Never what a password is, only that there is one.
    const value = el.type === 'password' ? el.value && '\u2022\u2022\u2022\u2022' : el.isContentEditable ? el.innerText : el.value;
    const wanted = line(el.getAttribute('placeholder'), 60);
    return value ? `${text}: ${quoted(line(value, 120))}` : wanted && wanted !== called ? `${text} [placeholder=${quoted(wanted)}]` : text;
  };
  // What tells apart two controls of one name, or one that has none: its icon, its picture, its id, the text of its row.
  const hintOf = el => {
    const icon = el.querySelector('svg use')?.getAttribute('href')?.split('#').pop() || el.querySelector('svg[id]')?.id
      || el.querySelector('[data-icon]')?.dataset.icon || [...el.querySelectorAll('svg[class],i[class]')].flatMap(one => [...one.classList]).find(one => /^(lucide|fa|bi|mdi|ri|ti|icon)-/.test(one));
    const file = el.querySelector('img[src]:not([src^="data:"])')?.getAttribute('src').split(/[?#]/)[0].split('/').pop().replace(/\.\w+$/, '');
    const key = ['data-testid', 'name', 'id'].find(key => /^(?!.*\d{3})[a-z][\w-]*$/i.test(el.getAttribute(key) ?? ''));
    const row = el.closest('tr,li,article,[role=row],[role=listitem]');
    const near = row && row !== el && line((row.innerText ?? '').replace(el.innerText || '\0', ''), 200);
    return [icon && 'icon:' + icon, file && 'img:' + file, key && `${key}:${el.getAttribute(key)}`, near && 'in:' + near].filter(Boolean).map(part => part.slice(0, 48)).join('; ');
  };

  // --- Refs ---

  const BLOCK = 10_000, FAR = 10_000_000;
  const refOf = (el, is, called, acting) => {
    let ref = ids.get(el);
    if (!ref) {
      // The refs of a document end where those of the next frame begin. More come far behind all of them.
      if (last < FAR && last % BLOCK === BLOCK - 1) last = (Math.floor(last / BLOCK) + 1) * FAR;
      ids.set(el, ref = `e${++last}`);
    }
    refs.set(ref, new WeakRef(el));
    if (is) listed.set(ref, { is, called, acting: !!acting });
    return ref;
  };
  const every = function* (root) {
    for (const el of root.querySelectorAll('*')) { yield el; if (el.shadowRoot) yield* every(el.shadowRoot); }
  };
  // A page that draws itself again puts a copy in the place of an element. The one that has its role and its name is it.
  const again = ref => {
    const was = listed.get(ref);
    const shown = was && was.is + (was.called && ' ' + quoted(was.called));
    const twins = was?.called ? [...every(document)].filter(el => kind(el) === was.is && visible(el) && name(el, was.is, was.acting) === was.called) : [];
    if (twins.length === 1) {
      refs.set(ref, new WeakRef(twins[0]));
      if (!ids.has(twins[0])) ids.set(twins[0], ref);
      boite.note = `the page replaced @${ref}; the command went to the ${shown} that took its place`;
      return twins[0];
    }
    const why = !was ? '' : twins.length ? `: its ${shown} left the page, and ${twins.length} elements now have that role and name` : `: its ${shown} is no longer on it`;
    throw new Error(`ref @${ref} is stale because the page changed${why}; take a new snapshot`);
  };
  const find = target => {
    const ref = /^@?(e\d+)$/.exec(target.trim())?.[1];
    if (ref) {
      const el = refs.get(ref)?.deref();
      if (el?.isConnected && el.ownerDocument.defaultView) return el;
      if (refs.has(ref)) return again(ref);
      throw new Error(`ref @${ref} is not one of this page; take a new snapshot`);
    }
    if (target.startsWith('text=')) {
      const wanted = target.slice(5).replace(/^"(.*)"$/, '$1').toLowerCase();
      const found = [...every(document)].filter(el => !SILENT.has(el.tagName) && visible(el) && line(el.innerText || (el.matches('input') ? el.value : ''), 400).toLowerCase().includes(wanted));
      const inner = found.find(el => !found.some(other => other !== el && el.contains(other)));
      if (!inner) throw new Error(`no visible element contains the text ${quoted(wanted)}`);
      return inner;
    }
    let found;
    try { found = document.querySelectorAll(target); } catch { throw new Error(`invalid selector ${quoted(target)}; use @eN from snapshot, a CSS selector or text=...`); }
    if (found.length !== 1) throw new Error(`selector ${quoted(target)} must match exactly one element; matched ${found.length}. Use @eN from snapshot or a more specific selector`);
    return found[0];
  };

  // --- Reading a page ---

  // `frames` are those whose document only their own process can read: Rust puts their lines under theirs.
  const snapshot = ({ interactive, compact, depth: deepest, selector, urls, most = 40000, frame = 0, base = 0 }) => {
    last ||= frame * BLOCK;
    for (const [ref, el] of refs) if (!el.deref()) { refs.delete(ref); listed.delete(ref); }
    const out = [], frames = [], controls = [];
    let size = 0, cut = false, words = [], wordsAt = 0;
    const put = (depth, text) => {
      const full = '  '.repeat(interactive ? 0 : depth) + '- ' + text;
      cut ||= size + full.length > most;
      if (cut) return false;
      size += full.length + 1;
      return out.push(full);
    };
    const say = () => { if (words.length) put(wordsAt, 'text: ' + line(words.join(' '), 400)); words = []; };
    // What a line with nothing under it leaves when it says nothing by itself.
    const unlessEmpty = at => { if (out.length === at + 1 && !cut) size -= out.pop().length + 1; };
    const children = (el, depth) => { for (const child of (el.shadowRoot ?? el).childNodes) walk(child, depth); };
    const control = (el, is, depth) => {
      say();
      const acts = ACTS.has(is), called = name(el, is, interactive), at = out.length;
      const ref = is === 'img' ? '' : refOf(el, is, called, interactive);
      put(depth, describe(el, is, called, ref, urls));
      if (acts && out.length > at) controls.push({ at, el, is, called, ref, depth });
      if (is === 'iframe' && sized(el) && (!deepest || depth + 1 < deepest)) {
        if (!el.contentDocument) return void frames.push({ ref, at: out.length, depth: depth + 1 });
        if (el.contentDocument.body) walk(el.contentDocument.body, depth + 1);
        if (interactive) unlessEmpty(at);
      } else if (is === 'clickable') {
        if (!interactive && isLong(el)) children(el, depth + 1);
      } else if (WRAPS.has(is)) {
        for (const inner of el.querySelectorAll('input,select,textarea,h1,h2,h3,h4,h5,h6,[role=checkbox],[role=textbox]')) walk(inner, depth + 1);
      }
    };
    const walk = (node, depth) => {
      if (cut) return;
      if (node.nodeType === 3) {
        const text = line(node.textContent, 1000);
        if (interactive || !text || !visible(node.parentElement ?? node.getRootNode().host)) return;
        if (!words.length) wordsAt = depth;
        return void words.push(text);
      }
      if (node.nodeType !== 1 || SILENT.has(node.tagName) || node.getAttribute('aria-hidden') === 'true') return;
      const seen = visible(node), is = kind(node);
      // A box styled away is still there for whoever sees its label.
      if (seen || (TICKS.has(is) && [...node.labels ?? []].some(visible))) {
        if (ACTS.has(is) || is === 'heading' || is === 'iframe' || (is === 'img' && !interactive)) return control(node, is, depth);
        if (HOLDS.has(is) && !interactive && !compact && !(depth >= deepest)) {
          say();
          const at = out.length;
          put(depth, describe(node, is, name(node, is), '', urls));
          children(node, depth + 1);
          say();
          return unlessEmpty(at);
        }
      } else if (styleOf(node).display === 'none') return;
      children(node, depth);
    };
    const roots = selector ? [...document.querySelectorAll(selector)] : [document.body ?? document.documentElement];
    if (!roots.length) throw new Error('no element matches ' + selector);
    for (const root of roots) walk(root, base);
    say();
    const named = new Map();
    for (const { is, called } of controls) named.set(is + called, (named.get(is + called) ?? 0) + 1);
    for (const { at, el, is, called, ref, depth } of controls) {
      if (called && named.get(is + called) === 1) continue;
      const full = '  '.repeat(interactive ? 0 : depth) + '- ' + describe(el, is, called, ref, urls, hintOf(el));
      if (size + full.length - out[at].length <= most) { size += full.length - out[at].length; out[at] = full; }
    }
    if (cut) out.push(`- note: snapshot truncated at ${most} characters; use snapshot -i, -s <selector> or -d <depth>`);
    if (!out.length && !frame) out.push(document.readyState === 'loading' ? '- note: the page is still loading' : '- note: no visible content');
    return { lines: out, frames, refs: controls.length };
  };

  // --- Where to act ---

  const short = el => line(`${el.tagName.toLowerCase()}${el.id && '#' + el.id} ${el.innerText ?? ''}`, 60);
  const on = (at, el) => at === el ? 'it' : short(at);
  const disabled = (el, force) => {
    if (el.matches(':disabled')) return el.disabled && el.hasAttribute('disabled') ? 'it has the disabled attribute' : `it is in ${short(el.closest('fieldset[disabled]') ?? el)}, which is disabled`;
    const off = el.closest('[aria-disabled=true]'), inert = el.closest('[inert]'), modal = el.ownerDocument.querySelector('dialog:modal');
    if (off && !force) return `aria-disabled="true" on ${on(off, el)}`;
    if (inert) return `it is in ${on(inert, el)}, which is inert`;
    if (modal && !modal.contains(el)) return `the modal dialog ${short(modal)} is open, and nothing outside it takes input; close it first`;
  };
  const hidden = el => {
    const details = el.closest('details:not([open])');
    if (details && !el.closest('summary')) return `it is in ${short(details)}, which is closed; click its summary to open it`;
    for (let at = el; at; at = at.parentElement ?? at.getRootNode().host) if (styleOf(at).display === 'none') return `${at.hidden ? 'the hidden attribute' : 'display: none'} on ${on(at, el)}`;
    return visible(el) ? 'it has no size' : `visibility: ${styleOf(el).visibility}`;
  };
  // A box styled away to nothing is worked through the label a person sees.
  const operable = el => drawn(el) ? el : [...el.labels ?? []].find(drawn) ?? el;
  const reaches = (el, hit) => !!hit && (el.contains(hit) || (hit.closest('label')?.control ?? hit) === el || el.control === hit || el.contains(hit.getRootNode().host ?? null));
  const hitAt = (doc, x, y) => { let hit = doc.elementFromPoint(x, y); while (hit?.shadowRoot?.elementFromPoint(x, y) && hit.shadowRoot.elementFromPoint(x, y) !== hit) hit = hit.shadowRoot.elementFromPoint(x, y); return hit; };
  // What is drawn over an element, with the controls of the banner or dialog it belongs to, to close it by.
  const cover = (hit, el) => {
    if (!hit) return 'nothing at its place';
    if (hit.contains(el)) return `${short(hit)}, which holds it and takes the click there`;
    let layer = hit;
    for (let at = hit; at && !at.contains(el); at = at.parentElement) if (/fixed|sticky/.test(styleOf(at).position) || at.matches('dialog,[role=dialog],[role=alertdialog],[aria-modal=true]')) layer = at;
    const inside = [hit, ...layer.querySelectorAll(CONTROLS)].filter((one, at, all) => one.matches(CONTROLS) && drawn(one) && all.indexOf(one) === at).slice(0, 5);
    const controls = inside.map(one => { const is = kind(one) ?? 'button', called = name(one, is, true); return describe(one, is, called, refOf(one, is, called, true)); });
    return `${short(hit)} [ref=${refOf(hit)}]${controls.length ? '; controls there: ' + controls.join(', ') : ''}`;
  };
  // From a frame of this page out to the page: where a point of it is, and what is over it there.
  const outward = (view, x, y) => {
    let over;
    for (; view !== window && view.frameElement; view = view.parent) {
      const frame = view.frameElement, box = frame.getBoundingClientRect(), style = styleOf(frame), scale = frame.offsetWidth ? box.width / frame.offsetWidth : 1;
      x = box.left + (frame.clientLeft + parseFloat(style.paddingLeft) + x) * scale;
      y = box.top + (frame.clientTop + parseFloat(style.paddingTop) + y) * scale;
      const hit = hitAt(frame.ownerDocument, x, y);
      if (hit !== frame) over ??= hit ? short(hit) : 'the edge of its frame';
    }
    return { x, y, over };
  };
  const painted = () => new Promise(done => { const late = setTimeout(done, 120); requestAnimationFrame(() => requestAnimationFrame(() => { clearTimeout(late); done(); })); });
  // Where the pointer has to go for `target`. `doing` is what the caller says it did not do when it cannot.
  const point = async (target, { doing = 'clicked', force = false } = {}) => {
    const wanted = find(target), off = doing !== 'hovered' && disabled(wanted, force);
    if (off) throw new Error(`element is disabled: ${off}; nothing was ${doing}`);
    const el = operable(wanted);
    if (!drawn(el)) throw new Error(`element is not visible: ${hidden(el)}; nothing was ${doing}`);
    el.scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' });
    await painted();
    const box = el.getBoundingClientRect(), doc = el.ownerDocument, view = doc.defaultView;
    if (box.right <= 0 || box.bottom <= 0 || box.left >= view.innerWidth || box.top >= view.innerHeight) throw new Error(`element is outside the viewport, at ${Math.round(box.left)}, ${Math.round(box.top)}, and scrolling does not bring it in; nothing was ${doing}`);
    const within = (low, length, most, part) => Math.max(0, Math.min(most - 1, low + length * part));
    // The middle, or near it where the middle of a text over two lines is between them.
    let x, y, hit;
    for (const [across, down] of [[0.5, 0.5], [0.3, 0.3], [0.7, 0.3], [0.3, 0.7], [0.7, 0.7]]) {
      const at = [within(box.left, box.width, view.innerWidth, across), within(box.top, box.height, view.innerHeight, down)], there = hitAt(doc, ...at);
      if (hit === undefined || reaches(el, there)) [[x, y], hit] = [at, there];
      if (reaches(el, there)) break;
    }
    const out = outward(view, x, y);
    return { x: out.x, y: out.y, over: reaches(el, hit) ? out.over : cover(hit, el) };
  };
  // A point of the document that frame `target` shows, as a point of this one.
  const through = (target, x, y) => {
    const frame = find(target), view = { frameElement: frame, parent: frame.ownerDocument.defaultView };
    return outward(view, x, y);
  };

  // --- Fields ---

  const tell = (el, type, init) => el.dispatchEvent(new (type === 'change' ? Event : InputEvent)(type, { bubbles: true, composed: true, ...init }));
  // Puts the caret in a field: over all of its text, or after it.
  const enter = (target, all) => {
    const el = find(target), off = disabled(el, true);
    if (off) throw new Error(`element is disabled: ${off}; nothing was typed`);
    if (!el.matches('input,textarea') && !el.isContentEditable) throw new Error('element does not accept text');
    if (el.readOnly) throw new Error('element is read-only');
    if (!drawn(el)) throw new Error(`element is not visible: ${hidden(el)}; nothing was typed`);
    el.scrollIntoView({ block: 'nearest', inline: 'nearest', behavior: 'instant' });
    el.focus();
    // A date or a color takes no caret, and no keys that would write it.
    if (['date', 'time', 'datetime-local', 'month', 'week', 'color', 'range'].includes(el.type)) return 'set';
    if (el.isContentEditable) { const chosen = el.ownerDocument.getSelection(); chosen.selectAllChildren(el); if (!all) chosen.collapseToEnd(); }
    else if (all) el.select();
    else try { el.setSelectionRange(el.value.length, el.value.length); } catch { /* an email or a number: the caret is where it is */ }
    return el.value === '' || (el.isContentEditable && !el.innerText.trim()) ? 'empty' : 'text';
  };
  const set = (target, value) => {
    const el = find(target);
    el.value = value;
    if (el.value !== value) throw new Error(`a ${el.type} field takes no ${quoted(value)}; it holds ${quoted(el.value)}`);
    tell(el, 'input'); tell(el, 'change');
  };
  const same = (a, b) => line(a, 1000).toLowerCase() === line(b, 1000).toLowerCase();
  const select = (target, values) => {
    const el = find(target), options = [...el.options];
    const picked = values.map(value => options.find(one => one.value === value) ?? options.find(one => same(one.text, value)));
    const missing = picked.indexOf(undefined);
    if (missing >= 0) throw new Error(`no option ${quoted(values[missing])}; options are ${quoted(options.slice(0, 25).map(one => one.text.trim()))}`);
    if (!el.multiple && picked.length > 1) throw new Error('this select takes one value');
    el.focus();
    for (const one of options) one.selected = picked.includes(one);
    tell(el, 'input'); tell(el, 'change');
    return [...el.selectedOptions].map(one => one.text.trim());
  };
  // A list that the page builds itself. Its options are clicked, once it shows them.
  const choices = (target, values) => {
    const el = find(target), is = role(el);
    if (el.tagName === 'SELECT') return { native: true };
    if (is !== 'listbox' && is !== 'combobox' && el.getAttribute('aria-haspopup') !== 'listbox') throw new Error(`select needs a <select>, a combobox or a listbox, and this is a ${is ?? el.tagName.toLowerCase()}; click it, then click the option`);
    const tied = [el, ...el.querySelectorAll('[role=combobox],input')].flatMap(one => [one.getAttribute('aria-controls'), one.getAttribute('aria-owns')]).join(' ').split(/\s+/).map(id => id && el.ownerDocument.getElementById(id));
    const options = [el, ...tied].filter(Boolean).flatMap(list => [...list.querySelectorAll('[role=option]')]).filter(drawn);
    const called = one => name(one, 'option', true);
    const picks = values.map(value => options.find(one => (one.dataset.value ?? one.getAttribute('value')) === value) ?? options.find(one => same(called(one), value)));
    const pick = one => one && { ref: '@' + refOf(one, 'option', called(one), true), name: called(one), chosen: one.getAttribute('aria-selected') === 'true' };
    return { native: false, names: options.slice(0, 25).map(called), picks: picks.map(pick) };
  };

  // --- What a person does through a picture of the page ---

  const at = (x, y) => { let hit = hitAt(document, x, y); while (hit?.contentDocument) { const box = hit.getBoundingClientRect(); x -= box.left + hit.clientLeft; y -= box.top + hit.clientTop; hit = hitAt(hit.contentDocument, x, y); } return hit; };
  // Chrome draws the options of a list in a window that no picture shows.
  const picker = (x, y) => {
    const el = at(x, y);
    if (el?.tagName !== 'SELECT' || el.multiple || el.size > 1 || el.disabled) return null;
    el.focus();
    const box = el.getBoundingClientRect(), corner = outward(el.ownerDocument.defaultView, box.left, box.top);
    const option = one => ({ label: one.label.slice(0, 200), disabled: one.disabled || !!one.closest('optgroup')?.disabled, hidden: one.hidden, group: one.closest('optgroup')?.label });
    return { selected: el.selectedIndex, options: [...el.options].slice(0, 1000).map(option), rect: { x: corner.x / innerWidth, y: corner.y / innerHeight, width: box.width / innerWidth, height: box.height / innerHeight } };
  };
  const choose = (x, y, index, label) => {
    const el = at(x, y), one = el?.tagName === 'SELECT' ? el.options[index] : null;
    if (!one || one.disabled || one.label.slice(0, 200) !== label) throw new Error('that option cannot be chosen: the list changed or the option is disabled');
    el.selectedIndex = index;
    tell(el, 'input'); tell(el, 'change');
  };
  const focused = () => {
    let el = document.activeElement;
    while (el?.shadowRoot?.activeElement || el?.contentDocument?.activeElement) el = el.shadowRoot?.activeElement ?? el.contentDocument.activeElement;
    return el;
  };
  // A frame of another site keeps what has the focus in it to itself: it may be a field.
  const editable = () => { const el = focused(); return !!el && (el.isContentEditable || /^(TEXTAREA|IFRAME)$/.test(el.tagName) || (el.tagName === 'INPUT' && !/^(button|checkbox|radio|submit|reset|file|image|range|color|hidden)$/.test(el.type))); };
  const selection = () => {
    const el = focused();
    const field = el?.matches('input,textarea') && el.type !== 'password' && el.selectionStart !== null ? el.value.slice(el.selectionStart, el.selectionEnd) : '';
    const text = field || (el?.type === 'password' ? '' : String((el?.ownerDocument ?? document).getSelection() ?? ''));
    return { text: text.slice(0, 100000), truncated: text.length > 100000 };
  };

  globalThis.boite = {
    note: null,
    snapshot, point, through, enter, set, select, choices, picker, choose, selection, editable,
    element: target => find(target),
    check: target => { boite.note = null; find(target); return boite.note; },
    ticked: target => ticked(find(target)),
    focus: target => find(target).focus(),
    view: () => ({ x: scrollX, y: scrollY, width: innerWidth, height: innerHeight, scale: 1 / devicePixelRatio }),
    reveal: target => find(target).scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' }),
    scroll: (x, y, target) => { (target ? find(target) : window).scrollBy({ left: x, top: y, behavior: 'instant' }); return { x: Math.round(scrollX), y: Math.round(scrollY) }; },
    // A click no pointer makes, for what is under something else.
    press: (target, count) => { const el = operable(find(target)); el.focus(); for (let n = 1; n <= count; n++) el.click(); if (count === 2) el.dispatchEvent(new MouseEvent('dblclick', { bubbles: true, cancelable: true, composed: true, view: window, detail: 2 })); },
    get: (what, target, attribute) => {
      if (what === 'title') return document.title;
      if (what === 'url') return location.href;
      if (what === 'count') return document.querySelectorAll(target).length;
      const el = target ? find(target) : document.body, box = what === 'box' && el.getBoundingClientRect();
      switch (what) {
        case 'text': return (el.innerText ?? el.textContent ?? '').slice(0, 100000);
        case 'html': return el.innerHTML.slice(0, 200000);
        case 'value': return el.isContentEditable ? el.innerText : el.value ?? null;
        case 'attr': return el.getAttribute(attribute);
        case 'box': return { x: box.x, y: box.y, width: box.width, height: box.height };
        case 'visible': return visible(el);
        case 'enabled': return !el.disabled && el.getAttribute('aria-disabled') !== 'true';
        case 'checked': return ticked(el);
      }
    },
    // The title, once it is another than `known`.
    titled: known => new Promise(done => {
      const look = () => { if (document.title !== known) { seen.disconnect(); done(document.title); } };
      const seen = new MutationObserver(look);
      if (document.head) seen.observe(document.head, { childList: true, characterData: true, subtree: true });
      look();
    }),
    // Once nothing changed for `quiet` milliseconds, or after `most`.
    settled: (quiet, most) => new Promise(done => {
      const from = performance.now();
      const look = () => { const left = Math.min(Math.max(changed, from) + quiet, from + most) - performance.now(); if (left > 0) setTimeout(look, left); else done(true); };
      look();
    }),
    // Once an element shows, or a text: looked at again at each frame of a page that changes.
    until: ({ selector, text }, most) => new Promise((done, fail) => {
      const met = () => {
        if (text !== undefined) return (document.body?.innerText ?? '').includes(text);
        try { return visible(find(selector)); } catch (error) { if (/ref @|invalid selector/.test(error.message)) throw error; return false; }
      };
      const end = performance.now() + most;
      const look = () => { try { if (met()) done(true); else if (performance.now() > end) done(false); else requestAnimationFrame(look); } catch (error) { fail(error); } };
      look();
    }),
  };
})();
