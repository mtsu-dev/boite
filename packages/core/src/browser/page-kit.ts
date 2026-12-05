/**
 * The script an agent command runs inside an agent browser page, through
 * `Runtime.evaluate`. It speaks agent-browser's vocabulary: a snapshot lists
 * the page as an accessibility-style tree whose elements carry `[ref=eN]`,
 * and every command takes `@eN`, a CSS selector or `text=...`.
 *
 * An element keeps its ref for as long as it stays in its document, and a
 * number is never given twice there. Numbers come in blocks of `BLOCK`: block
 * `b` holds `e(b * BLOCK + 1)` to `e(b * BLOCK + BLOCK - 1)`. The top document
 * starts in block 0, so its refs begin at `e1`; the core grants every other
 * block, to a frame of another origin or to a document that filled its last
 * one, and never grants one twice in a tab (`automation.ts`). A ref's block
 * therefore names the document that holds its element.
 *
 * The page is untrusted. The kit keeps its state on a symbol of the page's
 * window, never in the DOM, so the page's own markup and observers are left
 * alone, and returns plain data only. Native input is the caller's; the kit's
 * DOM actions reach an element something covers.
 */
// @ts-nocheck -- the kit runs in the page's own realm and is serialized by `toString`,
// so it reads only page globals and nothing from this module.
function agentKit() {
  const KEY = Symbol.for('boite.agent.v1');
  if (window[KEY]) return window[KEY];
  // `seen`: the role and name each ref was listed with, to find the element again once the page replaced it.
  const K = { refs: new Map(), ids: new WeakMap(), seen: new Map(), blocks: [], used: 0, token: Math.random().toString(36).slice(2), leaving: false, changedAt: 0 };
  Object.defineProperty(window, KEY, { value: K, configurable: true });
  addEventListener('beforeunload', () => { K.leaving = true; }, true);
  // When the document last changed: an action settles once it has been quiet a moment (`settle` in automation.ts).
  try {
    new MutationObserver(() => { K.changedAt = performance.now(); })
      .observe(document, { subtree: true, childList: true, attributes: true, characterData: true });
  } catch {}
  const BLOCK = 1000;
  const alive = el => el.isConnected && !!el.ownerDocument.defaultView;

  const IMPLICIT = { A: 'link', BUTTON: 'button', SELECT: 'combobox', TEXTAREA: 'textbox', SUMMARY: 'button', H1: 'heading', H2: 'heading', H3: 'heading', H4: 'heading', H5: 'heading', H6: 'heading', IMG: 'img', NAV: 'navigation', MAIN: 'main', FORM: 'form', UL: 'list', OL: 'list', LI: 'listitem', TABLE: 'table', TR: 'row', TD: 'cell', TH: 'columnheader', DIALOG: 'dialog', IFRAME: 'iframe', OPTION: 'option', ASIDE: 'complementary' };
  const INPUT = { checkbox: 'checkbox', radio: 'radio', button: 'button', submit: 'button', reset: 'button', image: 'button', range: 'slider', number: 'spinbutton', search: 'searchbox', file: 'button' };
  const INTERACTIVE = new Set(['link', 'button', 'textbox', 'searchbox', 'checkbox', 'radio', 'combobox', 'listbox', 'option', 'slider', 'spinbutton', 'switch', 'tab', 'menuitem', 'menuitemcheckbox', 'menuitemradio', 'treeitem', 'clickable']);
  // Tags a page makes clickable with a script instead of a link or a button: custom menus, cards, date cells.
  const PLAIN = new Set(['DIV', 'SPAN', 'LI', 'TD', 'I', 'IMG', 'P', 'SECTION', 'ARTICLE']);
  const CONTROLS = 'a[href],button,input,select,textarea,[role=button],[role=link],[role=checkbox],[role=menuitem],[role=option],[role=tab]';
  /**
   * An element without a role that a script made clickable: an onclick
   * handler, a tab stop, or the pointer cursor where its parent has another
   * one. The cursor is inherited, so only the element that set it counts, and
   * one holding real controls leaves them their own refs.
   */
  const clickable = el => {
    if (!PLAIN.has(el.tagName)) return false;
    const tab = el.getAttribute('tabindex');
    if (!(el.hasAttribute('onclick') || typeof el.onclick === 'function' || (tab !== null && Number(tab) >= 0))) {
      if (getComputedStyle(el).cursor !== 'pointer') return false;
      const parent = el.parentElement;
      if (parent && getComputedStyle(parent).cursor === 'pointer') return false;
    }
    return !el.querySelector(CONTROLS) && boxed(el);
  };
  const STRUCTURE = new Set(['navigation', 'main', 'form', 'list', 'listitem', 'table', 'row', 'cell', 'columnheader', 'dialog', 'complementary', 'region', 'banner', 'contentinfo', 'group', 'tablist', 'menu', 'menubar', 'tree', 'grid']);
  const SKIP = new Set(['SCRIPT', 'STYLE', 'NOSCRIPT', 'TEMPLATE', 'HEAD', 'META', 'LINK', 'svg', 'SVG']);
  const clip = (s, n) => { s = String(s ?? '').replace(/\s+/g, ' ').trim(); return s.length > n ? s.slice(0, n - 3) + '...' : s; };
  const role = el => {
    const explicit = el.getAttribute('role');
    if (explicit) return explicit.split(' ')[0];
    if (el.tagName === 'INPUT') return INPUT[(el.type || 'text').toLowerCase()] ?? (el.type === 'hidden' ? null : 'textbox');
    if (el.tagName === 'A') return el.hasAttribute('href') ? 'link' : null;
    if (el.tagName === 'SELECT') return el.multiple || el.size > 1 ? 'listbox' : 'combobox';
    if (el.tagName === 'IMG') return el.getAttribute('alt') ? 'img' : null;
    if (el.tagName === 'HEADER' && !el.closest('article,aside,main,nav,section')) return 'banner';
    if (el.tagName === 'FOOTER' && !el.closest('article,aside,main,nav,section')) return 'contentinfo';
    if (el.tagName === 'SECTION' && (el.getAttribute('aria-label') || el.getAttribute('aria-labelledby'))) return 'region';
    if (el.isContentEditable && el.getAttribute('contenteditable') !== null) return 'textbox';
    return IMPLICIT[el.tagName] ?? null;
  };
  const visible = el => {
    if (typeof el.checkVisibility === 'function') return el.checkVisibility({ visibilityProperty: true });
    if (!el.getClientRects().length) return false;
    return getComputedStyle(el).visibility !== 'hidden';
  };
  const boxed = el => { const r = el.getBoundingClientRect(); return r.width > 0 && r.height > 0; };
  // A control styled away to nothing is operated through a label the user sees.
  const operable = el => (visible(el) && boxed(el)) || !el.labels ? el : Array.from(el.labels).find(label => visible(label) && boxed(label)) ?? el;
  const hits = (el, hit) => hit?.nodeType === 1 && (el.contains(hit) || (hit.tagName === 'LABEL' && hit.control === el) || (el.tagName === 'LABEL' && el.control === hit));
  const labelled = el => {
    const ids = el.getAttribute('aria-labelledby');
    if (ids) { const text = ids.split(/\s+/).map(id => el.ownerDocument.getElementById(id)?.innerText ?? '').join(' ').trim(); if (text) return text; }
    return '';
  };
  const name = (el, r, opts = {}) => {
    const aria = el.getAttribute('aria-label') || labelled(el);
    if (aria) return clip(aria, 100);
    if (el.tagName === 'IMG' || (el.tagName === 'INPUT' && el.type === 'image')) return clip(el.getAttribute('alt'), 100);
    if (el.tagName === 'INPUT' || el.tagName === 'TEXTAREA' || el.tagName === 'SELECT') {
      const label = el.labels?.[0] && (el.labels[0].innerText ?? el.labels[0].textContent);
      if (label) return clip(label, 100);
      if (['button', 'submit', 'reset'].includes(el.type)) return clip(el.value || (el.type === 'submit' ? 'Submit' : ''), 100);
      return clip(el.getAttribute('title') || el.getAttribute('placeholder') || el.getAttribute('name'), 100);
    }
    if (r === 'iframe') return clip(el.getAttribute('title') || el.getAttribute('name') || el.getAttribute('src'), 100);
    // A container's text is listed under it; repeating it as a name doubles the snapshot.
    if ((STRUCTURE.has(r) && r !== 'columnheader') || (r === 'clickable' && !opts.interactive && long(el))) return clip(el.getAttribute('title'), 100);
    const text = clip(el.innerText || el.textContent, 100);
    if (text) return text;
    // An icon link or button: the image's alt or the SVG's title says what it is.
    const inner = el.querySelector('img[alt],[aria-label],svg title');
    return clip(inner?.getAttribute('alt') || inner?.getAttribute('aria-label') || inner?.textContent || el.getAttribute('title'), 100);
  };
  // A clickable card whose text is too long for a name has it listed under it instead.
  const long = el => (el.innerText ?? '').replace(/\s+/g, ' ').trim().length > 100;
  const checked = el => el.tagName === 'INPUT' ? el.checked : el.getAttribute('aria-checked') === 'true';
  const describe = (el, r, ref, opts, hint, n = name(el, r, opts)) => {
    let line = r + (n ? ' ' + JSON.stringify(n) : '');
    if (ref) line += ' [ref=' + ref + ']';
    if (r === 'heading') line += ' [level=' + (Number(el.getAttribute('aria-level')) || Number(el.tagName.slice(1)) || 2) + ']';
    if (r === 'checkbox' || r === 'radio' || r === 'switch' || r === 'menuitemcheckbox' || r === 'menuitemradio') line += checked(el) ? ' [checked]' : ' [unchecked]';
    if (el.disabled || el.getAttribute('aria-disabled') === 'true') line += ' [disabled]';
    const expanded = el.getAttribute('aria-expanded'); if (expanded) line += ' [expanded=' + expanded + ']';
    if (el.getAttribute('aria-selected') === 'true' || (r === 'tab' && el.getAttribute('aria-current'))) line += ' [selected]';
    if (opts.urls && r === 'link' && el.href) line += ' [url=' + el.href + ']';
    if (hint) line += ' hint=' + JSON.stringify(hint);
    if (el.tagName === 'SELECT') {
      const options = Array.from(el.options);
      line += ': ' + JSON.stringify(clip(Array.from(el.selectedOptions).map(o => o.text).join(', '), 80));
      line += ' [options=' + JSON.stringify(options.slice(0, 25).map(o => clip(o.text, 40))) + (options.length > 25 ? ' +' + (options.length - 25) : '') + ']';
    } else if ((r === 'textbox' || r === 'searchbox' || r === 'spinbutton' || r === 'slider') && el.tagName !== 'DIV') {
      const value = el.type === 'password' ? (el.value ? '••••' : '') : el.isContentEditable ? el.innerText : el.value;
      if (value) line += ': ' + JSON.stringify(clip(value, 120));
      else if (el.getAttribute('placeholder') && n !== clip(el.getAttribute('placeholder'), 100)) line += ' [placeholder=' + JSON.stringify(clip(el.getAttribute('placeholder'), 60)) + ']';
    }
    return line;
  };

  /**
   * What tells apart a control whose name is empty or shared, as agent-browser
   * 0.43 reads it: the icon inside (an SVG sprite, the SVG's id or
   * data-icon, an icon font's class), the file name of its image, its
   * data-testid, name or id unless generated, and the text of the row or list
   * item around it. Each part at most 48 characters.
   */
  const ICON_CLASS = /^(lucide|fa|bi|mdi|ri|ti|icon)-/;
  const hintOf = el => {
    const tail = (s, sep) => String(s || '').split(sep).pop();
    const use = el.querySelector('svg use'), svg = el.querySelector('svg[id], svg[data-icon]'), mark = el.querySelector('svg[class], i[class]');
    const IMAGE = 'img[src]:not([src^="data:"])';
    const img = el.matches(IMAGE) ? el : el.querySelector(IMAGE);
    const icon = use ? tail(use.getAttribute('href') || use.getAttribute('xlink:href'), '#')
      : svg ? svg.id || svg.getAttribute('data-icon')
      : mark ? mark.getAttribute('class').split(/\s+/).filter(c => ICON_CLASS.test(c)).join(' ')
      : '';
    const file = img ? tail(img.getAttribute('src').split(/[?#]/)[0], '/').replace(/\.\w+$/, '') : '';
    const key = ['data-testid', 'name', 'id'].find(k => /^(?!.*\d{3})[a-z][\w-]*$/i.test(el.getAttribute(k) || ''));
    const row = el.closest('tr, li, article, [role=row], [role=listitem]');
    const near = row && row !== el ? (row.innerText ?? '').replace(el.innerText ?? '', '').replace(/\s+/g, ' ').trim() : '';
    return [icon && 'icon:' + icon, file && 'img:' + file, key && key + ':' + el.getAttribute(key), near && 'in:' + near]
      .filter(Boolean).map(part => part.slice(0, 48)).join('; ');
  };

  /**
   * What a ref was listed as: its role and name, read as that snapshot read
   * them, and its document. A page that renders again (React, Vue) replaces an
   * element with a copy: `K.find` follows a stale ref to the one element of the
   * same document with the same role and name. The newest `SEEN_MAX` are kept.
   */
  const SEEN_MAX = 5000;
  const remember = (ref, el, r, n, opts) => {
    K.seen.delete(ref);
    K.seen.set(ref, { r, n, interactive: !!opts.interactive, doc: new WeakRef(el.ownerDocument) });
    for (const oldest of K.seen.keys()) { if (K.seen.size <= SEEN_MAX) break; K.seen.delete(oldest); }
  };
  const SEARCH_MAX = 20000;
  // The visible elements of `seen`'s document with its role and name, open shadow roots included.
  const twins = seen => {
    const doc = seen.doc.deref();
    if (!doc || !seen.n || !doc.defaultView) return [];
    const found = [], stack = [doc.documentElement];
    let walked = 0;
    for (; stack.length && walked < SEARCH_MAX; walked++) {
      const el = stack.pop();
      if (!el) continue;
      if (el.shadowRoot) stack.push(...el.shadowRoot.children);
      stack.push(...el.children);
      const r = role(el) ?? (seen.r === 'clickable' && visible(el) && clickable(el) ? 'clickable' : null);
      if (r !== seen.r || !visible(el) || name(el, r, { interactive: seen.interactive }) !== seen.n) continue;
      found.push(el);
      if (found.length > 5) break;
    }
    // A search cut short proves no element is the only one.
    if (stack.length && walked >= SEARCH_MAX && found.length <= 5) found.partial = true;
    return found;
  };

  // `top` is the tab's own document, whose refs start in block 0; `grant` is the first block this document may
  // take, and the ones after it. `base` is the depth of a frame's document under its iframe. A frame of another
  // origin is listed in `frames` for the core to read through its own context.
  K.snapshot = (opts = {}) => {
    // An element the page dropped for good leaves the table; its number stays spent.
    for (const [ref, weak] of K.refs) if (!weak.deref()) K.refs.delete(ref);
    if (opts.top && !K.blocks.length) K.blocks.push(0);
    let n = 0, taken = 0;
    const refOf = el => {
      n++;
      let ref = K.ids.get(el);
      if (!ref) {
        if (!K.blocks.length || K.used >= BLOCK - 1) {
          K.blocks.push(opts.grant === undefined ? (K.blocks.length ? K.blocks[K.blocks.length - 1] + 1 : 0) : opts.grant + taken++);
          K.used = 0;
        }
        ref = 'e' + (K.blocks[K.blocks.length - 1] * BLOCK + ++K.used);
        K.ids.set(el, ref);
      }
      if (!K.refs.has(ref)) K.refs.set(ref, new WeakRef(el));
      return ref;
    };
    const out = []; const frames = []; let size = 0; const MAX = opts.maxChars || 40000; let truncated = false;
    // The controls listed, with their line and name, for the hints of those an agent cannot tell apart.
    const controls = [];
    const emit = (depth, text) => {
      if (truncated) return;
      const line = '  '.repeat(opts.interactive ? 0 : depth) + '- ' + text;
      if (size + line.length > MAX) { truncated = true; return; }
      out.push(line); size += line.length + 1;
    };
    let pending = [], pendingDepth = 0;
    const flush = () => { if (pending.length) { emit(pendingDepth, 'text: ' + clip(pending.join(' '), 400)); pending = []; } };
    const walk = (node, depth) => {
      if (truncated) return;
      if (node.nodeType === 3) {
        if (opts.interactive) return;
        const t = node.textContent.replace(/\s+/g, ' ').trim();
        if (t && node.parentElement && visible(node.parentElement)) { if (!pending.length) pendingDepth = depth; pending.push(t); }
        return;
      }
      if (node.nodeType !== 1 && node.nodeType !== 11) return;
      if (node.nodeType === 11) { for (const child of node.childNodes) walk(child, depth); return; }
      const el = node;
      if (SKIP.has(el.tagName) || el.getAttribute('aria-hidden') === 'true') return;
      const isVisible = visible(el);
      const r = role(el) ?? (isVisible && clickable(el) ? 'clickable' : null);
      // A checkbox or radio styled away behind its label stays reachable through it.
      const viaLabel = !isVisible && (r === 'checkbox' || r === 'radio') && Array.from(el.labels ?? []).some(visible);
      if (!isVisible && !viaLabel && (!el.children.length || getComputedStyle(el).display === 'none')) return;
      if (isVisible || viaLabel) {
        if (r && (INTERACTIVE.has(r) || r === 'heading' || r === 'iframe' || (!opts.interactive && r === 'img'))) {
          flush();
          const ref = INTERACTIVE.has(r) || r === 'heading' || r === 'iframe' ? refOf(el) : null;
          const at = out.length, n = name(el, r, opts);
          if (ref) remember(ref, el, r, n, opts);
          emit(depth, describe(el, r, ref, opts, '', n));
          if (INTERACTIVE.has(r) && out.length > at) controls.push({ at, el, r, ref, depth, n });
          if (r === 'iframe') {
            let foreign = false;
            if (boxed(el) && !truncated && (!opts.depth || depth + 1 < opts.depth)) {
              let doc = null; try { doc = el.contentDocument; } catch {}
              if (doc?.body) walk(doc.body, depth + 1);
              else if (!doc) { foreign = true; frames.push({ ref, at: out.length, depth: depth + 1 }); }
            }
            // With -i, a frame with nothing to act on says nothing; the core reads one of another origin.
            if (opts.interactive && !foreign && out.length === at + 1) { size -= out[at].length + 1; out.splice(at, 1); }
          }
          // A clickable container keeps its text in a full snapshot.
          if (r === 'clickable') { if (!opts.interactive && long(el)) for (const child of el.childNodes) walk(child, depth + 1); return; }
          // Links and buttons can wrap headings or fields; those stay reachable.
          if (r === 'link' || r === 'button' || r === 'listitem' || r === 'option' || r === 'tab' || r === 'menuitem' || r === 'treeitem') {
            for (const child of el.querySelectorAll('input,select,textarea,h1,h2,h3,h4,h5,h6,[role=checkbox],[role=textbox]')) walk(child, depth + 1);
          }
          return;
        }
        if (r && STRUCTURE.has(r) && !opts.interactive && !opts.compact && (!opts.depth || depth < opts.depth)) {
          flush();
          const at = out.length;
          emit(depth, describe(el, r, null, opts));
          const before = out.length;
          for (const child of el.childNodes) walk(child, depth + 1);
          if (el.shadowRoot) walk(el.shadowRoot, depth + 1);
          flush();
          // An empty container says nothing.
          if (out.length === before && !truncated) { size -= out[at].length + 1; out.splice(at, 1); }
          return;
        }
      }
      for (const child of el.childNodes) walk(child, depth);
      if (el.shadowRoot) walk(el.shadowRoot, depth);
    };
    const roots = opts.selector ? Array.from(document.querySelectorAll(opts.selector)) : [document.body ?? document.documentElement];
    if (opts.selector && !roots.length) throw new Error('no element matches ' + opts.selector);
    for (const root of roots) walk(root, opts.base || 0);
    flush();
    // A hint after the ref of a control whose name is empty or another control's of the same role in its own
    // document: a frame of the same origin, walked here, counts apart, as one of another origin does.
    // A line only ever changes when the page does, so a repeated snapshot's diff stays as quiet as before.
    // The hinted lines go back beside the text, not in it: the core adds them once every frame has had its
    // share of the size, so hints never crowd out a frame's controls.
    const shared = new Map();
    for (const c of controls) {
      const counts = shared.get(c.el.ownerDocument) ?? new Map();
      shared.set(c.el.ownerDocument, counts);
      counts.set(c.r + ' ' + c.n, (counts.get(c.r + ' ' + c.n) ?? 0) + 1);
    }
    const hints = [];
    for (const c of controls) {
      if (c.n && shared.get(c.el.ownerDocument).get(c.r + ' ' + c.n) === 1) continue;
      const hint = hintOf(c.el);
      if (hint) hints.push([c.at, '  '.repeat(opts.interactive ? 0 : c.depth) + '- ' + describe(c.el, c.r, c.ref, opts, hint, c.n)]);
    }
    if (truncated) out.push('  '.repeat(opts.interactive ? 0 : opts.base || 0) + '- note: snapshot truncated at ' + (opts.limit || MAX) + ' characters; use snapshot -i, -s <selector> or -d <depth>');
    if (!out.length && !opts.base) out.push(document.readyState === 'loading' ? '- note: the page is still loading' : '- note: no visible content');
    return { text: out.join('\n'), refs: n, frames, truncated, blocks: K.blocks.slice(-50), hints };
  };

  K.find = target => {
    const t = String(target).trim();
    const ref = /^@?(e\d+)$/.exec(t);
    if (ref) {
      const el = K.refs.get(ref[1])?.deref();
      if (el && alive(el)) return el;
      // A number this document gave out names an element that left it.
      const n = Number(ref[1].slice(1)), block = Math.floor(n / BLOCK), at = n % BLOCK;
      const given = at > 0 && K.blocks.includes(block) && (block !== K.blocks[K.blocks.length - 1] || at <= K.used);
      if (el || given) {
        const seen = K.seen.get(ref[1]), found = seen ? twins(seen) : [];
        if (found.length === 1 && !found.partial) {
          // The element it named, put back later, gets a ref of its own: one ref never names two elements.
          if (el) K.ids.delete(el);
          K.refs.set(ref[1], new WeakRef(found[0]));
          if (!K.ids.has(found[0])) K.ids.set(found[0], ref[1]);
          K.followed = { ref: ref[1], line: seen.r + ' ' + JSON.stringify(seen.n) };
          return found[0];
        }
        const what = seen ? seen.r + (seen.n ? ' ' + JSON.stringify(seen.n) : '') : '';
        const why = !seen ? '' : !seen.n ? ': its ' + what + ' left the page, and it had no name to find it again by'
          : found.partial ? ': its ' + what + ' left the page, and the page is too large to tell whether one element took its place'
          : found.length ? ': its ' + what + ' left the page, and ' + (found.length > 5 ? 'more than 5' : found.length) + ' elements now have that role and name'
          : ': its ' + what + ' is no longer on it';
        throw new Error('ref @' + ref[1] + ' is stale because the page changed' + why + '; take a new snapshot');
      }
      throw new Error(K.used ? 'unknown ref @' + ref[1] + '; take a new snapshot' : 'ref @' + ref[1] + ' belongs to an earlier page: this one has no snapshot yet; take one');
    }
    if (t.startsWith('text=')) {
      const wanted = t.slice(5).replace(/^"(.*)"$/, '$1').toLowerCase();
      const all = Array.from(document.querySelectorAll('a,button,input,select,textarea,summary,label,[role],h1,h2,h3,h4,h5,h6,li,td,span,div,p')).filter(el => visible(el) && clip((el.innerText ?? el.textContent) || el.value, 400).toLowerCase().includes(wanted));
      // The innermost match: the element whose own text matched, not every ancestor.
      const inner = all.filter(el => !all.some(other => other !== el && el.contains(other)));
      if (!inner.length) throw new Error('no visible element contains the text ' + JSON.stringify(wanted));
      return inner[0];
    }
    let nodes;
    try { nodes = document.querySelectorAll(t); } catch { throw new Error('invalid selector ' + JSON.stringify(t) + '; use @eN from snapshot, a CSS selector or text=...'); }
    if (nodes.length !== 1) throw new Error('selector must match exactly one element; matched ' + nodes.length + '. Use @eN from snapshot or a more specific selector');
    return nodes[0];
  };

  /**
   * Before a command on ref `target`: refuses it when it came from another
   * document than this one (`token`, the document of the tab's last snapshot,
   * whose numbers a new page gives out again from e1), and says when `K.find`
   * followed it to the element that replaced its own.
   */
  K.check = (target, token, url) => {
    const ref = /^@?(e\d+)$/.exec(String(target).trim())?.[1];
    if (token && token !== K.token) throw new Error('ref @' + ref + ' belongs to an earlier page' + (url ? ', ' + url : '') + '; take a new snapshot of this one');
    delete K.followed;
    K.find(target);
    const followed = K.followed;
    delete K.followed;
    return followed ? { followed: 'the page replaced @' + followed.ref + '; the command went to the ' + followed.line + ' that took its place' } : {};
  };

  // `quiet`: milliseconds since the document last changed.
  K.state = () => ({ url: location.href, title: document.title, ready: document.readyState, token: K.token, leaving: K.leaving, quiet: K.changedAt ? Math.round(performance.now() - K.changedAt) : 1e9 });

  /**
   * A ref given outside a snapshot, to name what covers an element: only from
   * a block this document already holds, or block 0 for the top document, so
   * the core's routes to frames stay right. Null when the block is full.
   */
  const refFor = el => {
    let ref = K.ids.get(el);
    if (!ref) {
      if (!K.blocks.length && window === window.top) K.blocks.push(0);
      if (!K.blocks.length || K.used >= BLOCK - 1) return null;
      ref = 'e' + (K.blocks[K.blocks.length - 1] * BLOCK + ++K.used);
      K.ids.set(el, ref);
    }
    if (!K.refs.has(ref)) K.refs.set(ref, new WeakRef(el));
    return ref;
  };
  /**
   * What covers `target` at the point native input would reach: the element
   * hit, then the controls of the banner or dialog it belongs to (its highest
   * fixed or sticky ancestor that does not hold the target), with refs, so the
   * agent can close or accept it in its next command.
   */
  const cover = (hit, target, x, y) => {
    // Nothing is drawn over it: the element takes no pointer, or a container around it clips it away at that point.
    if (hit.contains(target)) {
      if (getComputedStyle(target).pointerEvents === 'none') return named(hit).trim() + ' around it, since the element itself takes no pointer (pointer-events: none)';
      for (let at = target.parentElement; at; at = at.parentElement) {
        const style = getComputedStyle(at), b = at.getBoundingClientRect();
        if ((style.overflowX !== 'visible' || style.overflowY !== 'visible' || style.clipPath !== 'none') && (style.clipPath !== 'none' || x < b.left || x >= b.right || y < b.top || y >= b.bottom)) {
          return 'its container ' + named(at).trim() + ', which clips it out of view there';
        }
      }
      return named(hit).trim() + ', which holds it and takes the click there';
    }
    let box = hit;
    for (let at = hit; at && at.nodeType === 1 && at !== at.ownerDocument.body && !at.contains(target); at = at.parentElement) {
      const position = getComputedStyle(at).position;
      if (position === 'fixed' || position === 'sticky' || at.matches('dialog,[role=dialog],[role=alertdialog],[aria-modal=true]')) box = at;
    }
    const ref = refFor(hit);
    const controls = Array.from(box.querySelectorAll(CONTROLS)).filter(el => el !== hit && visible(el) && boxed(el)).slice(0, 5);
    const listed = controls.map(el => describe(el, role(el) ?? 'button', refFor(el), {}));
    if (role(hit) && INTERACTIVE.has(role(hit))) listed.unshift(describe(hit, role(hit), ref, {}));
    return named(hit) + (ref ? ' [ref=' + ref + ']' : '') + (listed.length ? '; controls there: ' + listed.join(', ') : '');
  };

  // `it` for the element itself, else the ancestor named.
  const whose = (at, el) => at === el ? 'it' : named(at).trim();
  /**
   * Why input cannot reach `el`, or ''. `aria` counts aria-disabled, which
   * the page sets on a control it wants left alone but which a click still
   * reaches: `--force` clicks it anyway.
   */
  const disabledWhy = (el, aria) => {
    if (el.matches(':disabled')) {
      const fieldset = el.closest('fieldset[disabled]');
      return el.hasAttribute('disabled') || !fieldset ? 'it has the disabled attribute' : 'it is in ' + whose(fieldset, el) + ', a disabled fieldset';
    }
    const off = aria && el.closest('[aria-disabled=true]');
    if (off) return off === el ? 'it has aria-disabled="true"' : 'it is in ' + whose(off, el) + ', which has aria-disabled="true"';
    const inert = el.closest('[inert]');
    if (inert) return 'it is in ' + whose(inert, el) + ', which is inert';
    const modal = el.ownerDocument.querySelector('dialog:modal');
    if (modal && !modal.contains(el)) return 'the modal dialog ' + named(modal).trim() + ' is open, and nothing outside it takes input; close it first';
    return '';
  };
  // Why `el` is not drawn: the attribute or style that hides it, on it or the ancestor that sets it.
  const hiddenWhy = el => {
    const hidden = el.closest('[hidden]');
    if (hidden && getComputedStyle(hidden).display === 'none') return 'the hidden attribute on ' + whose(hidden, el);
    const details = el.closest('details:not([open])');
    if (details && !el.closest('summary')) return 'it is in ' + whose(details, el) + ', a closed <details>; click its summary to open it';
    for (let at = el; at && at.nodeType === 1; at = at.parentElement ?? at.getRootNode()?.host) {
      const style = getComputedStyle(at);
      if (style.display === 'none') return 'display: none on ' + whose(at, el);
      if (style.contentVisibility === 'hidden' && at !== el) return 'content-visibility: hidden on ' + whose(at, el);
    }
    const style = getComputedStyle(el);
    if (style.visibility === 'hidden' || style.visibility === 'collapse') {
      let at = el;
      while (at.parentElement && getComputedStyle(at.parentElement).visibility === style.visibility) at = at.parentElement;
      return 'visibility: ' + style.visibility + ' on ' + whose(at, el);
    }
    const r = el.getBoundingClientRect();
    if (!r.width || !r.height) return 'it has no size (' + Math.round(r.width) + ' x ' + Math.round(r.height) + ' pixels)';
    return 'the page does not draw it';
  };

  // Where to send native input, or null when the page must be driven through the DOM.
  // `force` reaches a control the page marked aria-disabled.
  K.point = async (target, mode, force) => {
    let el = K.find(target);
    const typing = mode === 'fill' || mode === 'type';
    const off = mode === 'hover' ? '' : disabledWhy(el, !force && !typing);
    if (off) throw new Error('element is disabled: ' + off + '; nothing was ' + (typing ? 'typed' : 'clicked'));
    if (typing && !(el.matches('input,textarea') || el.isContentEditable)) throw new Error('element does not accept text');
    if (typing && el.readOnly) throw new Error('element is read-only');
    el = operable(el);
    // Checked before a hidden tab's DOM path too, which would otherwise act on what no one can see.
    if (!visible(el) || !boxed(el)) throw new Error('element is not visible: ' + hiddenWhy(el) + '; nothing was ' + (typing ? 'typed' : mode === 'hover' ? 'hovered' : 'clicked'));
    if (document.visibilityState === 'hidden') return null;
    el.scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' });
    // Native input lands on the composited page, which can lag behind DOM scrolling.
    await new Promise(resolve => { const done = setTimeout(resolve, 120); requestAnimationFrame(() => requestAnimationFrame(() => { clearTimeout(done); resolve(); })); });
    const r = el.getBoundingClientRect();
    if (!r.width || !r.height || !visible(el)) throw new Error('element is not visible: ' + hiddenWhy(el));
    // An element in a frame of this origin is measured and hit in its own document.
    const doc = el.ownerDocument, view = doc.defaultView ?? window;
    // Placed where no scrolling reaches, such as a skip link parked at -9999px: no point of it is on screen.
    if (r.right <= 0 || r.bottom <= 0 || r.left >= view.innerWidth || r.top >= view.innerHeight) {
      throw new Error('element is outside the viewport: its box is at ' + Math.round(r.left) + ', ' + Math.round(r.top) + ' in a view of ' + view.innerWidth + ' x ' + view.innerHeight + ' and scrolling does not bring it in; nothing was ' + (typing ? 'typed' : 'clicked'));
    }
    let x = Math.max(0, Math.min(view.innerWidth - 1, r.left + r.width / 2));
    let y = Math.max(0, Math.min(view.innerHeight - 1, r.top + r.height / 2));
    // A person never hits the exact centre: a point in the middle of the box that still reaches the element.
    if (!typing) {
      for (let i = 0; i < 4; i++) {
        const px = Math.max(0, Math.min(view.innerWidth - 1, r.left + r.width * (0.3 + 0.4 * Math.random())));
        const py = Math.max(0, Math.min(view.innerHeight - 1, r.top + r.height * (0.3 + 0.4 * Math.random())));
        if (hits(el, doc.elementFromPoint(px, py))) { x = px; y = py; break; }
      }
    }
    const hit = doc.elementFromPoint(x, y);
    const reached = hits(el, hit);
    if (typing) {
      el.focus();
      if (el.isContentEditable) { const range = doc.createRange(); range.selectNodeContents(el); if (mode === 'type') range.collapse(false); const sel = view.getSelection(); sel.removeAllRanges(); sel.addRange(range); }
      else if (mode === 'type') { const end = el.value.length; try { el.setSelectionRange(end, end); } catch {} }
      else if (typeof el.select === 'function') el.select();
    }
    // Then the point moves out through each iframe around it to this window's viewport.
    const out = outward(view, x, y);
    // A covered element is named with what covers it: the core refuses the click or, when forced, sends it through the DOM.
    if (typing) return { x: out.x, y: out.y };
    const covered = !reached ? (hit ? cover(hit, el, x, y) : 'nothing at its center') : out.covered;
    return covered ? { x: out.x, y: out.y, covered } : { x: out.x, y: out.y };
  };

  const named = el => clip(el.tagName.toLowerCase() + (el.id ? '#' + el.id : '') + ' ' + (el.innerText ?? ''), 60);
  /**
   * A point in the document `frame` shows, in the viewport of the document
   * that holds the iframe, and what native input there would meet instead of
   * the frame: something drawn over it, or nothing when the point is out of
   * view. A scale or translation of the iframe moves and scales the point.
   * In reverse, maps a parent point into the frame, checking that same hit.
   */
  const through = (frame, x, y, reverse = false) => {
    const r = frame.getBoundingClientRect(), view = frame.ownerDocument.defaultView ?? window, style = view.getComputedStyle(frame);
    const sx = frame.offsetWidth ? r.width / frame.offsetWidth : 1, sy = frame.offsetHeight ? r.height / frame.offsetHeight : 1;
    const point = reverse
      ? { x: (x - r.left) / sx - frame.clientLeft - parseFloat(style.paddingLeft), y: (y - r.top) / sy - frame.clientTop - parseFloat(style.paddingTop) }
      : { x: r.left + (frame.clientLeft + parseFloat(style.paddingLeft) + x) * sx, y: r.top + (frame.clientTop + parseFloat(style.paddingTop) + y) * sy };
    const at = reverse ? { x, y } : point;
    if (at.x < 0 || at.y < 0 || at.x >= view.innerWidth || at.y >= view.innerHeight) return { ...point, covered: 'the edge of the frame it is in' };
    const root = frame.getRootNode(), hit = (typeof root.elementFromPoint === 'function' ? root : frame.ownerDocument).elementFromPoint(at.x, at.y);
    return hit === frame ? point : { ...point, covered: hit ? named(hit) : 'nothing over its frame' };
  };
  // From `view`'s viewport out to this window's, through each frame of this origin between them.
  const outward = (view, x, y) => {
    let point = { x, y }, covered;
    for (let inner = view; inner !== window && inner.frameElement; inner = inner.parent) {
      point = through(inner.frameElement, point.x, point.y);
      covered ??= point.covered;
    }
    return { x: point.x, y: point.y, ...(covered ? { covered } : {}) };
  };
  // Recheck a fixed viewport point through the current frame positions, without scrolling.
  const inward = (view, x, y) => {
    const frames = [];
    for (let inner = view; inner !== window && inner.frameElement; inner = inner.parent) frames.push(inner.frameElement);
    let point = { x, y };
    for (const frame of frames.reverse()) {
      point = through(frame, point.x, point.y, true);
      if (point.covered) return null;
    }
    return point;
  };
  // Chromium sends click, auxclick and contextmenu as pointer events, as it does pointerdown and pointerup.
  const POINTER = new Set(['click', 'auxclick', 'contextmenu']);
  const fire = (el, type, init = {}) => el.dispatchEvent(new (type.startsWith('pointer') || POINTER.has(type) ? (window.PointerEvent ?? MouseEvent) : type.startsWith('key') ? KeyboardEvent : type === 'input' ? (window.InputEvent ?? Event) : type === 'change' ? Event : MouseEvent)(type, { bubbles: true, cancelable: true, composed: true, ...init }));
  const setValue = (el, value) => {
    if (el.isContentEditable) { el.textContent = value; }
    else {
      const proto = el.tagName === 'TEXTAREA' ? HTMLTextAreaElement.prototype : el.tagName === 'SELECT' ? HTMLSelectElement.prototype : HTMLInputElement.prototype;
      Object.getOwnPropertyDescriptor(proto, 'value').set.call(el, value);
    }
    fire(el, 'input', { inputType: 'insertText', data: value }); fire(el, 'change');
  };
  // The events a person's click fires, as Chromium fires them on Linux: the left button clicks, another fires
  // auxclick, and the right one opens the context menu once pressed. Pointer events come from the mouse, pointer 1,
  // with a detail of 0; the primary one is the press and release, not the click. The back and forward buttons
  // go through history in the browser, which no event here can do: the core never sends them this way.
  // A button's `button` number and `buttons` bit, as a mouse event carries them.
  const BUTTONS = { left: [0, 1], middle: [1, 4], right: [2, 2] };
  const MOUSE = { pointerId: 1, pointerType: 'mouse' };
  const domClick = (el, press) => {
    const { count = 1, button: name = 'left', modifiers = [] } = typeof press === 'number' ? { count: press } : press ?? {};
    if (!BUTTONS[name]) throw new Error('a click through the DOM cannot press the ' + name + ' button');
    const [button, bit] = BUTTONS[name];
    const keys = { altKey: modifiers.includes('alt'), ctrlKey: modifiers.includes('control'), metaKey: modifiers.includes('meta'), shiftKey: modifiers.includes('shift') };
    el = operable(el);
    el.scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' });
    for (let i = 1; i <= count; i++) {
      fire(el, 'pointerover', { ...MOUSE, isPrimary: true, ...keys }); fire(el, 'mouseover', keys);
      fire(el, 'pointerdown', { ...MOUSE, isPrimary: true, button, buttons: bit, ...keys }); fire(el, 'mousedown', { detail: i, button, buttons: bit, ...keys });
      if (typeof el.focus === 'function') el.focus();
      if (name === 'right') fire(el, 'contextmenu', { ...MOUSE, button, buttons: bit, ...keys });
      fire(el, 'pointerup', { ...MOUSE, isPrimary: true, button, ...keys }); fire(el, 'mouseup', { detail: i, button, ...keys });
      // A click event dispatched runs the element's own behaviour (a link, a checkbox) as `click()` does, and holds the keys.
      fire(el, button ? 'auxclick' : 'click', { ...MOUSE, detail: i, button, ...keys });
    }
    if (count === 2 && !button) fire(el, 'dblclick', { detail: 2, ...keys });
  };
  const KEYCODES = { Enter: 13, Tab: 9, Escape: 27, Backspace: 8, Delete: 46, ArrowUp: 38, ArrowDown: 40, ArrowLeft: 37, ArrowRight: 39, Home: 36, End: 35, PageUp: 33, PageDown: 34, ' ': 32 };
  const focusable = () => Array.from(document.querySelectorAll('a[href],button,input:not([type=hidden]),select,textarea,[tabindex],[contenteditable=true]')).filter(el => !el.disabled && el.tabIndex >= 0 && visible(el));

  // DOM-level actions: the same effects as native input, for an element something covers.
  K.dom = (kind, target, arg) => {
    if (kind === 'press') {
      const parts = arg.split('+'); const last = parts.pop(); const key = last === 'Space' ? ' ' : last;
      const mods = { ctrlKey: parts.some(p => /^(control|ctrl)$/i.test(p)), altKey: parts.some(p => /^alt$/i.test(p)), shiftKey: parts.some(p => /^shift$/i.test(p)), metaKey: parts.some(p => /^(meta|cmd|command)$/i.test(p)) };
      const el = document.activeElement && document.activeElement !== document.documentElement ? document.activeElement : document.body;
      const keyCode = KEYCODES[key] ?? (key.length === 1 ? key.toUpperCase().charCodeAt(0) : 0);
      const init = { key, code: key.length === 1 ? (/[a-z]/i.test(key) ? 'Key' + key.toUpperCase() : /\d/.test(key) ? 'Digit' + key : key === ' ' ? 'Space' : '') : key, keyCode, which: keyCode, ...mods };
      const go = fire(el, 'keydown', init);
      if (go && key.length === 1 && !mods.ctrlKey && !mods.metaKey) fire(el, 'keypress', { ...init, charCode: key.charCodeAt(0) });
      if (go) {
        const field = el.matches?.('input,textarea') && !['checkbox', 'radio', 'button', 'submit'].includes(el.type);
        if (key === 'Enter') { if (el.tagName === 'INPUT' && el.form) el.form.requestSubmit(); else if (el.matches?.('a,button,summary,[role=button],[role=link]')) el.click(); else if (el.tagName === 'TEXTAREA') setValue(el, el.value + '\n'); }
        else if (key === 'Tab') { const list = focusable(); const at = list.indexOf(el); list[(at + (mods.shiftKey ? list.length - 1 : 1)) % list.length]?.focus(); }
        else if (key === 'Backspace' && field) setValue(el, el.value.slice(0, -1));
        else if (key === ' ' && el.matches?.('button,input[type=checkbox],input[type=radio],[role=button],[role=checkbox]')) el.click();
        else if ((key === 'ArrowDown' || key === 'ArrowUp') && el.tagName === 'SELECT') { el.selectedIndex = Math.max(0, Math.min(el.options.length - 1, el.selectedIndex + (key === 'ArrowDown' ? 1 : -1))); fire(el, 'input'); fire(el, 'change'); }
        else if (mods.ctrlKey && key.toLowerCase() === 'a' && field) el.select();
        else if (key.length === 1 && field && !mods.ctrlKey && !mods.metaKey) setValue(el, el.value + key);
      }
      fire(el, 'keyup', init);
      return true;
    }
    const el = K.find(target);
    switch (kind) {
      case 'click': domClick(el, arg || 1); return true;
      case 'hover': fire(el, 'pointerover'); fire(el, 'mouseover'); fire(el, 'mouseenter', { bubbles: false }); fire(el, 'mousemove'); return true;
      case 'fill': case 'type': {
        if (!(el.matches('input,textarea') || el.isContentEditable)) throw new Error('element does not accept text');
        if (el.readOnly || el.disabled) throw new Error('element is read-only or disabled');
        el.focus(); setValue(el, (kind === 'type' ? (el.isContentEditable ? el.innerText : el.value) : '') + arg); return true;
      }
      default: throw new Error('unknown DOM action ' + kind);
    }
  };

  K.value = target => { const el = K.find(target); return el.isContentEditable ? el.innerText : el.value; };
  K.checked = target => checked(K.find(target));
  K.select = (target, values) => {
    const el = K.find(target);
    if (el.tagName !== 'SELECT') throw new Error('select needs a <select> element');
    const wanted = values.map(v => String(v).trim());
    const options = Array.from(el.options);
    const picked = wanted.map(w => options.find(o => o.value === w) ?? options.find(o => o.text.trim() === w) ?? options.find(o => o.text.trim().toLowerCase() === w.toLowerCase()));
    const missing = wanted.filter((_, i) => !picked[i]);
    if (missing.length) throw new Error('no option ' + JSON.stringify(missing[0]) + '; options are ' + JSON.stringify(options.slice(0, 25).map(o => o.text.trim())));
    if (!el.multiple && picked.length > 1) throw new Error('this select takes one value');
    el.focus();
    for (const o of options) o.selected = picked.includes(o);
    fire(el, 'input'); fire(el, 'change');
    return Array.from(el.selectedOptions).map(o => o.text.trim());
  };
  /**
   * A list `select` works on that is not a `<select>`: a combobox that opens
   * a listbox (Radix, Headless UI, MUI), or a listbox already on the page. Its
   * options are those of the listboxes it names with aria-controls or
   * aria-owns, on it or on a combobox inside it, else of a listbox inside it.
   * For a combobox whose page names none, `opened` (the core clicked it) takes
   * the one listbox that appeared since the read before that click; with
   * several the list is a guess, so it is refused. Such a combobox found open
   * is `loose`: the core closes it, then opens it. Each value is matched here
   * against every option, and a match gets a ref for the core's native click.
   */
  K.customList = (target, values = [], opened = false) => {
    const el = K.find(target), r = role(el);
    if (el.tagName === 'SELECT') return { kind: 'native' };
    const box = r === 'listbox' ? 'listbox' : r === 'combobox' || el.getAttribute('aria-haspopup') === 'listbox' ? 'combobox' : null;
    if (!box) throw new Error('select needs a <select>, a combobox or a listbox, and this is ' + (r ? 'a ' + r : 'a <' + el.tagName.toLowerCase() + '>') + '; click it, then click the option');
    const doc = el.ownerDocument, expanded = el.getAttribute('aria-expanded') === 'true';
    const ids = [el, ...el.querySelectorAll('[role=combobox],input')].flatMap(at => (at.getAttribute('aria-controls') || '').split(/\s+/).concat((at.getAttribute('aria-owns') || '').split(/\s+/))).filter(Boolean);
    let lists = box === 'listbox' ? [el] : ids.map(id => doc.getElementById(id)).filter(Boolean);
    if (box === 'combobox' && !ids.length) {
      lists = Array.from(el.querySelectorAll('[role=listbox]')).filter(visible);
      if (!lists.length) {
        const shown = Array.from(doc.querySelectorAll('[role=listbox]')).filter(visible);
        // Open already, it tells nothing of which list is its own: `loose` asks the core to close it first.
        const fresh = opened ? shown.filter(list => !K.listsBefore?.has(list)) : [];
        if (!opened) K.listsBefore = new WeakSet(shown);
        if (fresh.length > 1) throw new Error('the page does not say which list this combobox opens (no aria-controls), and ' + fresh.length + ' lists are on screen; click it, then click the option');
        lists = fresh;
      }
    }
    const plain = text => String(text).replace(/\s+/g, ' ').trim();
    const options = Array.from(new Set(lists.flatMap(list => Array.from(list.querySelectorAll('[role=option]'))))).filter(o => visible(o) && boxed(o))
      .map(o => ({ o, name: plain(name(o, 'option')), value: o.getAttribute('data-value') ?? o.getAttribute('value') }));
    // Its value, its name, then its name in any case.
    const match = wanted => {
      const want = plain(wanted);
      return options.find(at => at.value === wanted) ?? options.find(at => at.name === want) ?? options.find(at => at.name.toLowerCase() === want.toLowerCase());
    };
    return {
      kind: box, multiple: lists.some(list => list.getAttribute('aria-multiselectable') === 'true'),
      loose: box === 'combobox' && !opened && expanded && !ids.length && !el.querySelector('[role=listbox]'),
      open: box === 'listbox' || expanded || options.length > 0, count: options.length, names: options.slice(0, 25).map(at => at.name),
      picks: values.map(wanted => {
        const at = match(wanted);
        return at ? {
          ref: refFor(at.o), name: at.name,
          disabled: at.o.getAttribute('aria-disabled') === 'true' || at.o.hasAttribute('data-disabled'),
          selected: at.o.getAttribute('aria-selected') === 'true' || at.o.getAttribute('aria-checked') === 'true',
        } : null;
      }),
    };
  };
  K.get = (what, target, attr) => {
    switch (what) {
      case 'title': return document.title;
      case 'url': return location.href;
      case 'count': return document.querySelectorAll(target).length;
    }
    const el = target ? K.find(target) : document.body;
    switch (what) {
      case 'text': return (el.innerText ?? el.textContent ?? '').slice(0, 100000);
      case 'html': return el.innerHTML.slice(0, 200000);
      case 'value': return el.isContentEditable ? el.innerText : el.value ?? null;
      case 'attr': return el.getAttribute(attr);
      case 'box': { const r = el.getBoundingClientRect(); return { x: r.x, y: r.y, width: r.width, height: r.height }; }
      case 'visible': return visible(el);
      case 'enabled': return !el.disabled && el.getAttribute('aria-disabled') !== 'true';
      case 'checked': return checked(el);
    }
    throw new Error('unknown property ' + what);
  };
  K.scroll = (x, y, target) => { const el = target ? K.find(target) : null; if (el) el.scrollBy(x, y); else scrollBy(x, y); return { x: scrollX, y: scrollY }; };
  K.scrollIntoView = target => { K.find(target).scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' }); return true; };
  K.focus = target => { K.find(target).focus(); return true; };
  // A popup can receive native input while Chromium leaves its CSS :hover unset.
  // Observe this command's trusted movement in the target's own document instead.
  K.watchPointer = target => {
    const el = operable(K.find(target)), doc = el.ownerDocument;
    let received = false;
    const moved = event => {
      if (event.isTrusted) received = event.composedPath().some(hit => hits(el, hit));
    };
    doc.addEventListener('pointermove', moved, true);
    K.pointerMoved = (x, y) => {
      if (!received || !el.isConnected) return false;
      try { if (operable(K.find(target)) !== el) return false; } catch { return false; }
      const point = inward(doc.defaultView ?? window, x, y);
      return !!point && hits(el, doc.elementFromPoint(point.x, point.y));
    };
    K.stopPointer = () => {
      doc.removeEventListener('pointermove', moved, true);
      delete K.pointerMoved;
      delete K.stopPointer;
    };
  };
  K.into = (target, x, y) => {
    const frame = K.find(target), point = inward(frame.ownerDocument.defaultView ?? window, x, y);
    if (!point) return null;
    const inner = through(frame, point.x, point.y, true);
    return inner.covered ? null : inner;
  };
  // A point of the document iframe `target` shows, in this window's viewport, and what covers the way there.
  K.through = (target, x, y) => {
    const frame = K.find(target), point = through(frame, x, y), out = outward(frame.ownerDocument.defaultView ?? window, point.x, point.y);
    const covered = point.covered ?? out.covered;
    return covered ? { x: out.x, y: out.y, covered } : { x: out.x, y: out.y };
  };
  K.reveal = target => { K.find(target).scrollIntoView({ block: 'nearest', inline: 'nearest', behavior: 'instant' }); return true; };
  const glob = pattern => new RegExp('^' + pattern.replace(/[.+^$(){}|[\]\\?]/g, '\\$&').replace(/\*\*/g, '\u0000').replace(/\*/g, '[^/]*').replace(/\u0000/g, '.*') + '$');
  K.met = spec => {
    if (spec.selector) { try { const el = K.find(spec.selector); return visible(el); } catch (error) { if (/stale|unknown ref/.test(String(error))) throw error; return false; } }
    if (spec.text) return (document.body?.innerText ?? '').includes(spec.text);
    if (spec.url) return glob(spec.url).test(location.href) || location.href.includes(spec.url);
    if (spec.load === 'domcontentloaded') return document.readyState !== 'loading';
    if (spec.load) return document.readyState === 'complete';
    return false;
  };
  K.resources = () => performance.getEntriesByType('resource').length;
  return K;
}

const KIT = `(${agentKit.toString()})()`;

/** An expression running `body` with the page's kit bound to `K`. */
export function kit(body: string): string {
  return `(async (K) => { ${body} })(${KIT})`;
}
