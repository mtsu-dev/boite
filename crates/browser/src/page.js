// What Boite does inside a page, in a world of its own: it reads the page's elements, and no script of the page can
// see it. Rust calls one function at a time and receives plain data. An error thrown here is a sentence for the agent.
(() => {
  if (globalThis.boite) return;
  // An element keeps its ref for as long as it stays in the page. `listed` is what each was shown as, to find it again.
  const refs = new Map(), ids = new WeakMap(), listed = new Map();
  // Those with an `onclick` that a script of the page gave them, which reads as nothing from here.
  const clicked = new WeakSet();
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
    if (!el.hasAttribute('onclick') && !clicked.has(el) && !(stop !== null && Number(stop) >= 0)) {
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
    const held = ' [' + (is === 'heading' ? 'level=' + (el.getAttribute('aria-level') || (/^H\d$/.test(el.tagName) ? el.tagName[1] : 2)) : ticked(el) ? 'checked' : 'unchecked') + ']';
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
    const PICTURE = 'img[src]:not([src^="data:"])', tail = (text, mark) => (text ?? '').split(mark).pop();
    const use = el.querySelector('svg use'), svg = el.querySelector('svg[id],svg[data-icon]'), mark = el.querySelector('svg[class],i[class]');
    const icon = use ? tail(use.getAttribute('href') ?? use.getAttribute('xlink:href'), '#') : svg ? svg.id || svg.dataset.icon
      : [...mark?.classList ?? []].filter(one => /^(lucide|fa|bi|mdi|ri|ti|icon)-/.test(one)).join(' ');
    const picture = el.matches(PICTURE) ? el : el.querySelector(PICTURE), file = tail(picture?.getAttribute('src').split(/[?#]/)[0], '/').replace(/\.\w+$/, '');
    const key = ['data-testid', 'name', 'id'].find(key => /^(?!.*\d{3})[a-z][\w-]*$/i.test(el.getAttribute(key) ?? ''));
    const row = el.closest('tr,li,article,[role=row],[role=listitem]');
    const near = row && row !== el && line((row.innerText ?? '').replace(el.innerText ?? '', ''), 200);
    return [icon && 'icon:' + icon, file && 'img:' + file, key && `${key}:${el.getAttribute(key)}`, near && 'in:' + near].filter(Boolean).map(part => part.slice(0, 48)).join('; ');
  };

  // --- Refs ---

  const BLOCK = 10_000, FAR = 10_000_000, LISTED = 5000, SEARCHED = 20_000;
  const refOf = (el, is, called, acting) => {
    let ref = ids.get(el);
    if (!ref) {
      // The refs of a document end where those of the next frame begin. More come far behind all of them.
      if (last < FAR && last % BLOCK === BLOCK - 1) last = (Math.floor(last / BLOCK) + 1) * FAR;
      ids.set(el, ref = `e${++last}`);
    }
    refs.set(ref, new WeakRef(el));
    if (is) {
      listed.delete(ref);
      listed.set(ref, { is, called, acting: !!acting, within: new WeakRef(el.ownerDocument) });
      if (listed.size > LISTED) listed.delete(listed.keys().next().value);
    }
    return ref;
  };
  const every = function* (root) {
    for (const el of root.querySelectorAll('*')) { yield el; if (el.shadowRoot) yield* every(el.shadowRoot); }
  };
  // A page that draws itself again puts a copy in the place of an element. The one that has its role and its name is it.
  const again = ref => {
    const was = listed.get(ref), within = was?.called && was.within.deref(), twins = [];
    let walked = 0;
    for (const el of within?.defaultView ? every(within) : []) {
      if (++walked > SEARCHED || twins.length > 5) break;
      if (kind(el) === was.is && visible(el) && name(el, was.is, was.acting) === was.called) twins.push(el);
    }
    const shown = was && was.is + (was.called && ' ' + quoted(was.called));
    if (twins.length === 1 && walked <= SEARCHED) {
      // The one it was, put back later, gets a ref of its own.
      const before = refs.get(ref)?.deref();
      if (before) ids.delete(before);
      refs.set(ref, new WeakRef(twins[0]));
      if (!ids.has(twins[0])) ids.set(twins[0], ref);
      boite.note = `the page replaced @${ref}; the command went to the ${shown} that took its place`;
      return twins[0];
    }
    const left = `: its ${shown} left the page, and `;
    const why = !was ? '' : !was.called ? left + 'it had no name to find it again by'
      : walked > SEARCHED && twins.length <= 5 ? left + 'the page is too large to tell whether one element took its place'
      : twins.length ? `${left}${twins.length > 5 ? 'more than 5' : twins.length} elements now have that role and name` : `: its ${shown} is no longer on it`;
    throw new Error(`ref @${ref} is stale because the page changed${why}; take a new snapshot`);
  };
  // The documents that this script can reach: the page, then the frames of its site in it. Another site keeps its own.
  const isFrame = el => /^I?FRAME$/.test(el.tagName);
  const documents = function* (from = document) {
    yield from;
    for (const el of every(from)) if (isFrame(el) && el.contentDocument) yield* documents(el.contentDocument);
  };
  const says = wanted => el => !SILENT.has(el.tagName) && visible(el) && line(el.innerText || (el.matches('input') ? el.value : ''), 400).toLowerCase().includes(wanted);
  const worded = target => target.slice(5).replace(/^"(.*)"$/, '$1').toLowerCase();
  const chosen = (within, target) => {
    try { return [...within.querySelectorAll(target)]; } catch { throw new Error(`invalid selector ${quoted(target)}; use @eN from snapshot, a CSS selector or text=...`); }
  };
  // What a selector names in the page, else in its frames.
  const all = target => {
    const here = chosen(document, target);
    return here.length ? here : [...documents()].flatMap(within => chosen(within, target));
  };
  const find = target => {
    const ref = /^@?(e\d+)$/.exec(target.trim())?.[1];
    if (ref) {
      const el = refs.get(ref)?.deref();
      if (el?.isConnected && el.ownerDocument.defaultView) return el;
      if (refs.has(ref) || listed.has(ref)) return again(ref);
      throw new Error(last ? `unknown ref @${ref}; take a new snapshot` : `ref @${ref} belongs to an earlier page: this one has no snapshot yet; take one`);
    }
    if (target.startsWith('text=')) {
      const wanted = worded(target);
      for (const within of documents()) {
        const found = [...every(within)].filter(says(wanted));
        const inner = found.find(el => !found.some(other => other !== el && el.contains(other)));
        if (inner) return inner;
      }
      throw new Error(`no visible element contains the text ${quoted(wanted)}`);
    }
    const found = all(target);
    if (found.length !== 1) throw new Error(`selector must match exactly one element; matched ${found.length}. Use @eN from snapshot or a more specific selector`);
    return found[0];
  };

  // --- Reading a page ---

  // `frames` are those whose document only their own process can read: Rust puts their lines under theirs, then the
  // hints, in the room that is left.
  const snapshot = ({ interactive, compact, depth: deepest, selector, urls, most, limit, frame = 0, base = 0, clicks = [] }) => {
    if (clicks.length > 1) {
      // The page may have changed since: these are the places of other elements then.
      const all = document.querySelectorAll('*'), [count, ...places] = clicks;
      if (all.length === count) for (const at of places) clicked.add(all[at]);
    }
    last ||= frame * BLOCK;
    for (const [ref, el] of refs) if (!el.deref()) refs.delete(ref);
    const out = [], frames = [], controls = [];
    let size = 0, cut = false, count = 0, words = [], wordsAt = 0;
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
    const children = (el, depth) => {
      // What a slot shows is a child of the element around it.
      const shown = el.tagName === 'SLOT' ? el.assignedNodes() : [];
      for (const child of shown.length ? shown : (el.shadowRoot ?? el).childNodes) walk(child, depth);
    };
    const control = (el, is, depth) => {
      say();
      const acts = ACTS.has(is), called = name(el, is, interactive), at = out.length;
      const ref = is === 'img' ? '' : refOf(el, is, called, interactive);
      if (ref) count++;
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
    const counts = new Map(), alike = ({ el, is, called }) => {
      if (!counts.has(el.ownerDocument)) counts.set(el.ownerDocument, new Map());
      return [counts.get(el.ownerDocument), is + ' ' + called];
    };
    for (const one of controls) { const [within, key] = alike(one); within.set(key, (within.get(key) ?? 0) + 1); }
    const hints = [];
    for (const one of controls) {
      const { at, el, is, called, ref, depth } = one, [within, key] = alike(one);
      const hint = called && within.get(key) === 1 ? '' : hintOf(el);
      if (hint) hints.push([at, '  '.repeat(interactive ? 0 : depth) + '- ' + describe(el, is, called, ref, urls, hint)]);
    }
    if (cut) out.push(`${'  '.repeat(interactive ? 0 : base)}- note: snapshot truncated at ${limit} characters; use snapshot -i, -s <selector> or -d <depth>`);
    if (!out.length && !frame) out.push(document.readyState === 'loading' ? '- note: the page is still loading' : '- note: no visible content');
    return { lines: out, hints, frames, refs: count, size, cut, url: location.href, title: document.title };
  };

  globalThis.boite = {
    note: null,
    snapshot,
    parts: { CONTROLS, describe, drawn, find, kind, line, name, quoted, refOf, role, styleOf, ticked, visible },
    element: target => find(target),
    // How many elements a target names here, or 1 for a text that shows, in the frame of this number.
    holds: (target, frame) => {
      last ||= frame * BLOCK;
      if (!target.startsWith('text=')) return all(target).length;
      const shows = says(worded(target));
      for (const within of documents()) for (const el of every(within)) if (shows(el)) return 1;
      return 0;
    },
    // The frames that a person sees and that only their own process can read.
    closed: frame => {
      last ||= frame * BLOCK;
      return [...documents()].flatMap(within => [...every(within)].filter(el => isFrame(el) && !el.contentDocument && sized(el))).map(el => refOf(el));
    },
    check: target => { boite.note = null; find(target); return boite.note; },
    ticked: target => ticked(find(target)),
    focus: target => find(target).focus(),
    view: () => ({ x: scrollX, y: scrollY, width: innerWidth, height: innerHeight, scale: 1 / devicePixelRatio }),
    // A picture of the page as large as the page, on a screen that draws several pixels for one of its own.
    shrink: async png => {
      const drawn = await createImageBitmap(new Blob([Uint8Array.from(atob(png), byte => byte.charCodeAt(0))], { type: 'image/png' }));
      const side = length => Math.max(1, Math.round(length / devicePixelRatio));
      // In a document of XML, an element is of HTML only by its namespace.
      const canvas = document.createElementNS('http://www.w3.org/1999/xhtml', 'canvas');
      Object.assign(canvas, { width: side(drawn.width), height: side(drawn.height) });
      const context = canvas.getContext('2d');
      context.imageSmoothingQuality = 'high';
      context.drawImage(drawn, 0, 0, canvas.width, canvas.height);
      return canvas.toDataURL().split(',')[1];
    },
    reveal: (target, block = 'center') => void find(target).scrollIntoView({ block, inline: block, behavior: 'instant' }),
    scroll: (x, y, target) => { (target ? find(target) : window).scrollBy({ left: x, top: y, behavior: 'instant' }); return { x: Math.round(scrollX), y: Math.round(scrollY) }; },
    get: (what, target, attribute) => {
      if (what === 'title') return document.title;
      if (what === 'url') return location.href;
      if (what === 'count') return all(target).length;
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
        if (text) return [...documents()].some(within => (within.body?.innerText ?? '').includes(text));
        try { return visible(find(selector)); } catch (error) { if (/ref @|invalid selector/.test(error.message)) throw error; return false; }
      };
      const end = performance.now() + most;
      const look = () => { try { if (met()) done(true); else if (performance.now() > end) done(false); else requestAnimationFrame(look); } catch (error) { fail(error); } };
      look();
    }),
  };
})();
