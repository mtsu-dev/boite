// Where a target of an action is, what keeps input from it, and what is done to it without any: the second half of
// what Boite does inside a page, after `page.js`.
(() => {
  if (boite.point) return;
  const { CONTROLS, describe, drawn, find, kind, line, name, quoted, refOf, role, styleOf, ticked, visible } = boite.parts;

  // --- What keeps it ---

  const short = el => line(`${el.tagName.toLowerCase()}${el.id && '#' + el.id} ${el.innerText ?? ''}`, 60);
  const on = (at, el) => at === el ? 'it' : short(at);
  const disabled = (el, force) => {
    const fieldset = el.closest('fieldset[disabled]');
    if (el.matches(':disabled')) return el.hasAttribute('disabled') || !fieldset ? 'it has the disabled attribute' : `it is in ${on(fieldset, el)}, a disabled fieldset`;
    // The page's word alone, which a click still reaches.
    const off = !force && el.closest('[aria-disabled=true]');
    if (off) return off === el ? 'it has aria-disabled="true"' : `it is in ${short(off)}, which has aria-disabled="true"`;
    const inert = el.closest('[inert]'), modal = el.ownerDocument.querySelector('dialog:modal');
    if (inert) return `it is in ${on(inert, el)}, which is inert`;
    if (modal && !modal.contains(el)) return `the modal dialog ${short(modal)} is open, and nothing outside it takes input; close it first`;
  };
  const hidden = el => {
    const off = el.closest('[hidden]'), details = el.closest('details:not([open])');
    if (off && styleOf(off).display === 'none') return `the hidden attribute on ${on(off, el)}`;
    if (details && !el.closest('summary')) return `it is in ${on(details, el)}, a closed <details>; click its summary to open it`;
    for (let at = el; at; at = at.parentElement ?? at.getRootNode().host) {
      if (styleOf(at).display === 'none') return `display: none on ${on(at, el)}`;
      if (at !== el && styleOf(at).contentVisibility === 'hidden') return `content-visibility: hidden on ${on(at, el)}`;
    }
    const seen = styleOf(el).visibility, box = el.getBoundingClientRect();
    if (seen !== 'visible') {
      let at = el;
      while (at.parentElement && styleOf(at.parentElement).visibility === seen) at = at.parentElement;
      return `visibility: ${seen} on ${on(at, el)}`;
    }
    return box.width && box.height ? 'the page does not draw it' : `it has no size (${Math.round(box.width)} x ${Math.round(box.height)} pixels)`;
  };
  // A box styled away to nothing is worked through the label a person sees.
  const operable = el => drawn(el) ? el : [...el.labels ?? []].find(drawn) ?? el;
  const reaches = (el, hit) => !!hit && (el.contains(hit) || (hit.closest('label')?.control ?? hit) === el || el.control === hit || el.contains(hit.getRootNode().host ?? null));
  const hitAt = (doc, x, y) => { let hit = doc.elementFromPoint(x, y); while (hit?.shadowRoot?.elementFromPoint(x, y) && hit.shadowRoot.elementFromPoint(x, y) !== hit) hit = hit.shadowRoot.elementFromPoint(x, y); return hit; };
  // What is drawn over an element, with the controls of the banner or dialog it belongs to, to close it by.
  const cover = (hit, el, x, y) => {
    if (!hit) return 'nothing at its center';
    if (hit.contains(el)) {
      if (styleOf(el).pointerEvents === 'none') return `${short(hit)} around it, since the element itself takes no pointer (pointer-events: none)`;
      for (let at = el.parentElement; at; at = at.parentElement) {
        const { overflowX, overflowY, clipPath } = styleOf(at), box = at.getBoundingClientRect();
        const outside = (overflowX !== 'visible' || overflowY !== 'visible') && (x < box.left || x >= box.right || y < box.top || y >= box.bottom);
        if (outside || clipPath !== 'none') return `its container ${short(at)}, which clips it out of view there`;
      }
      return `${short(hit)}, which holds it and takes the click there`;
    }
    let layer = hit;
    for (let at = hit; at && at !== at.ownerDocument.body && !at.contains(el); at = at.parentElement) if (/fixed|sticky/.test(styleOf(at).position) || at.matches('dialog,[role=dialog],[role=alertdialog],[aria-modal=true]')) layer = at;
    const inside = [hit, ...layer.querySelectorAll(CONTROLS)].filter((one, at, all) => one.matches(CONTROLS) && drawn(one) && all.indexOf(one) === at).slice(0, 5);
    const controls = inside.map(one => { const is = kind(one) ?? 'button', called = name(one, is, true); return describe(one, is, called, refOf(one, is, called, true)); });
    return `${short(hit)} [ref=${refOf(hit)}]${controls.length ? '; controls there: ' + controls.join(', ') : ''}`;
  };

  // --- Where it is ---

  // A point of the document that `frame` shows as one of the document it is in, or the other way with `inside`, and
  // what a pointer there meets in its place.
  const across = (frame, x, y, inside) => {
    const box = frame.getBoundingClientRect(), style = styleOf(frame), view = frame.ownerDocument.defaultView;
    const wide = frame.offsetWidth ? box.width / frame.offsetWidth : 1, high = frame.offsetHeight ? box.height / frame.offsetHeight : 1;
    const left = frame.clientLeft + parseFloat(style.paddingLeft), top = frame.clientTop + parseFloat(style.paddingTop);
    const to = inside ? { x: (x - box.left) / wide - left, y: (y - box.top) / high - top } : { x: box.left + (left + x) * wide, y: box.top + (top + y) * high };
    const at = inside ? { x, y } : to;
    if (at.x < 0 || at.y < 0 || at.x >= view.innerWidth || at.y >= view.innerHeight) return { ...to, over: 'the edge of the frame it is in' };
    const hit = hitAt(frame.ownerDocument, at.x, at.y);
    return hit === frame ? to : { ...to, over: hit ? short(hit) : 'nothing over its frame' };
  };
  // The frames of this site from a document of the page out to the page.
  const around = view => { const frames = []; for (; view !== window && view.frameElement; view = view.parent) frames.push(view.frameElement); return frames; };
  const outward = (view, x, y, over) => {
    for (const frame of around(view)) { const out = across(frame, x, y); [x, y] = [out.x, out.y]; over ??= out.over; }
    return { x, y, over };
  };
  // Null when a pointer there does not come to that document.
  const inward = (view, x, y) => {
    for (const frame of around(view).reverse()) { const at = across(frame, x, y, true); if (at.over) return null; [x, y] = [at.x, at.y]; }
    return { x, y };
  };
  // For a frame that has a process of its own: `target` is the element that shows it.
  const through = (target, x, y) => { const frame = find(target), out = across(frame, x, y); return outward(frame.ownerDocument.defaultView, out.x, out.y, out.over); };
  const into = (target, x, y) => {
    const frame = find(target), at = inward(frame.ownerDocument.defaultView, x, y), inner = at && across(frame, at.x, at.y, true);
    return inner && !inner.over ? inner : null;
  };
  const painted = () => new Promise(done => { const late = setTimeout(done, 120); requestAnimationFrame(() => requestAnimationFrame(() => { clearTimeout(late); done(); })); });
  // A page takes a new size a few frames after it was told.
  const sized = async () => {
    for (let i = 0, seen; i < 30; i++) {
      await painted();
      const now = `${innerWidth} x ${innerHeight}`;
      if (now === seen) return;
      seen = now;
    }
  };
  // Where the pointer has to go for `target`, near its middle as a hand goes, where the element is what it meets.
  const point = async (target, { doing = 'clicked', force = false } = {}) => {
    const wanted = find(target), off = doing !== 'hovered' && disabled(wanted, force);
    if (off) throw new Error(`element is disabled: ${off}; nothing was ${doing}`);
    const el = operable(wanted);
    if (!drawn(el)) throw new Error(`element is not visible: ${hidden(el)}; nothing was ${doing}`);
    el.scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' });
    await painted();
    const box = el.getBoundingClientRect(), doc = el.ownerDocument, view = doc.defaultView;
    if (!drawn(el)) throw new Error(`element is not visible: ${hidden(el)}; nothing was ${doing}`);
    if (box.right <= 0 || box.bottom <= 0 || box.left >= view.innerWidth || box.top >= view.innerHeight) throw new Error(`element is outside the viewport: its box is at ${Math.round(box.left)}, ${Math.round(box.top)} in a view of ${view.innerWidth} x ${view.innerHeight} and scrolling does not bring it in; nothing was ${doing}`);
    const within = (low, length, most, part) => Math.max(0, Math.min(most - 1, low + length * part)), near = () => 0.3 + 0.4 * Math.random();
    let x, y, hit;
    for (const [left, top] of [...Array.from({ length: 4 }, () => [near(), near()]), [0.5, 0.5]]) {
      [x, y] = [within(box.left, box.width, view.innerWidth, left), within(box.top, box.height, view.innerHeight, top)];
      if (reaches(el, hit = hitAt(doc, x, y))) break;
    }
    return outward(view, x, y, reaches(el, hit) ? undefined : cover(hit, el, x, y));
  };
  // Whether a pointer that moved came to an element: a frame that was only just drawn does not get it yet.
  let watch;
  const awaited = target => {
    const el = operable(find(target)), doc = el.ownerDocument;
    watch?.stop();
    const mine = watch = { came: false, stop: () => doc.removeEventListener('pointermove', moved, true) };
    const moved = event => { if (event.isTrusted) mine.came = event.composedPath().some(hit => hit.nodeType === 1 && reaches(el, hit)); };
    doc.addEventListener('pointermove', moved, true);
    mine.met = (x, y) => { const at = mine.came && el.isConnected && inward(doc.defaultView, x, y); return !!at && reaches(el, hitAt(doc, at.x, at.y)); };
  };

  // --- What is done without a pointer ---

  const tell = (el, type, init) => {
    const Kind = /^pointer|^(click|auxclick|contextmenu)$/.test(type) ? PointerEvent : type === 'input' ? InputEvent : type === 'change' ? Event : MouseEvent;
    return el.dispatchEvent(new Kind(type, { bubbles: true, cancelable: true, composed: true, ...init }));
  };
  // What the browser tells of a click of a mouse, for what is under something else.
  const press = (target, { count = 1, button = 0, held = 0 }) => {
    const el = operable(find(target)), mouse = { pointerId: 1, pointerType: 'mouse' }, buttons = [1, 4, 2][button];
    const keys = { altKey: !!(held & 1), ctrlKey: !!(held & 2), metaKey: !!(held & 4), shiftKey: !!(held & 8) };
    el.scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' });
    for (let detail = 1; detail <= count; detail++) {
      tell(el, 'pointerover', { ...mouse, isPrimary: true, ...keys }); tell(el, 'mouseover', keys);
      tell(el, 'pointerdown', { ...mouse, isPrimary: true, button, buttons, ...keys }); tell(el, 'mousedown', { detail, button, buttons, ...keys });
      el.focus?.();
      if (button === 2) tell(el, 'contextmenu', { ...mouse, button, buttons, ...keys });
      tell(el, 'pointerup', { ...mouse, isPrimary: true, button, ...keys }); tell(el, 'mouseup', { detail, button, ...keys });
      tell(el, button ? 'auxclick' : 'click', { ...mouse, detail, button, ...keys });
    }
    if (count === 2 && !button) tell(el, 'dblclick', { detail: 2, ...keys });
  };
  const hover = target => { const el = find(target); for (const type of ['pointerover', 'mouseover', 'mouseenter', 'mousemove']) tell(el, type, { bubbles: type !== 'mouseenter' }); };

  // --- Fields ---

  const held = el => (el.isContentEditable ? el.innerText : el.value) ?? '';
  const put = (el, value) => {
    // By the setter of the browser: a page that watches its field has one of its own on it.
    const Kind = el.ownerDocument.defaultView[el.tagName === 'TEXTAREA' ? 'HTMLTextAreaElement' : 'HTMLInputElement'];
    if (el.isContentEditable) el.textContent = value; else Object.getOwnPropertyDescriptor(Kind.prototype, 'value').set.call(el, value);
    tell(el, 'input', { inputType: 'insertText', data: value }); tell(el, 'change');
  };
  let wanted;
  // Puts the caret in a field, over all of its text or after it, and says whether keys write in it.
  const enter = (target, text, all) => {
    const el = find(target), off = disabled(el, true);
    if (off) throw new Error(`element is disabled: ${off}; nothing was typed`);
    if (!el.matches('input,textarea') && !el.isContentEditable) throw new Error('element does not accept text');
    if (el.readOnly) throw new Error('element is read-only');
    if (!drawn(operable(el))) throw new Error(`element is not visible: ${hidden(el)}; nothing was typed`);
    el.scrollIntoView({ block: 'nearest', inline: 'nearest', behavior: 'instant' });
    el.focus();
    wanted = (all ? '' : held(el)) + text;
    // A date or a color takes no caret, and no keys that would write it.
    if (['date', 'time', 'datetime-local', 'month', 'week', 'color', 'range'].includes(el.type)) return false;
    if (el.isContentEditable) { const chosen = el.ownerDocument.getSelection(); chosen.selectAllChildren(el); if (!all) chosen.collapseToEnd(); }
    else if (all) el.select();
    else try { el.setSelectionRange(el.value.length, el.value.length); } catch { /* an email or a number: the caret is where it is */ }
    return true;
  };
  // Whether the field holds what was written. One that wrote it another way is given it.
  const wrote = target => {
    const el = find(target);
    if (held(el) === wanted) return true;
    put(el, wanted);
    if (['date', 'time', 'datetime-local', 'month', 'week', 'color', 'range'].includes(el.type) && el.value !== wanted) throw new Error(`a ${el.type} field takes no ${quoted(wanted)}; it holds ${quoted(el.value)}`);
    return false;
  };
  const plain = text => String(text).replace(/\s+/g, ' ').trim();
  // Its value, its name, then its name in any case.
  const match = (options, value) => options.find(one => one.value === value) ?? options.find(one => one.name === plain(value)) ?? options.find(one => one.name.toLowerCase() === plain(value).toLowerCase());
  const select = (target, values) => {
    const el = find(target), options = [...el.options].map(one => ({ one, name: plain(one.text), value: one.value }));
    const picked = values.map(value => match(options, value)), missing = picked.indexOf(undefined);
    if (missing >= 0) throw new Error(`no option ${quoted(values[missing])}; options are ${quoted(options.slice(0, 25).map(one => one.name))}`);
    if (!el.multiple && picked.length > 1) throw new Error('this select takes one value');
    el.focus();
    for (const option of options) option.one.selected = picked.includes(option);
    tell(el, 'input'); tell(el, 'change');
    return [...el.selectedOptions].map(one => plain(one.text));
  };
  // A list that the page builds itself, of which only what it says is its own counts. Its options are clicked.
  const choices = (target, values) => {
    const el = find(target), is = role(el);
    if (el.tagName === 'SELECT') return { is: 'native' };
    const box = is === 'listbox' ? is : is === 'combobox' || el.getAttribute('aria-haspopup') === 'listbox' ? 'combobox' : null;
    if (!box) throw new Error(`select needs a <select>, a combobox or a listbox, and this is ${is ? 'a ' + is : `a <${el.tagName.toLowerCase()}>`}; click it, then click the option`);
    const tied = [el, ...el.querySelectorAll('[role=combobox],input')].flatMap(one => ['aria-controls', 'aria-owns'].flatMap(by => (one.getAttribute(by) ?? '').split(/\s+/))).filter(Boolean);
    const lists = box === 'listbox' ? [el] : tied.length ? tied.map(id => el.ownerDocument.getElementById(id)).filter(Boolean) : [...el.querySelectorAll('[role=listbox]')];
    const options = [...new Set(lists.flatMap(list => [...list.querySelectorAll('[role=option]')]))].filter(drawn)
      .map(one => ({ one, name: plain(name(one, 'option')), value: one.getAttribute('data-value') ?? one.getAttribute('value') }));
    const says = (one, ...what) => what.some(what => one.getAttribute(what) === 'true');
    const pick = found => found && { ref: '@' + refOf(found.one), name: found.name, chosen: says(found.one, 'aria-selected', 'aria-checked'), disabled: says(found.one, 'aria-disabled') || found.one.hasAttribute('data-disabled') };
    return {
      is: box, many: lists.some(list => says(list, 'aria-multiselectable')), tied: lists.length > 0, count: options.length, names: options.slice(0, 25).map(one => one.name),
      open: box === 'listbox' || says(el, 'aria-expanded') || options.length > 0, picks: values.map(value => pick(match(options, value)) ?? null),
    };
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

  Object.assign(boite, {
    sized, point, through, into, awaited, press, hover, enter, wrote, select, choices, picker, choose, selection, editable,
    met: (x, y) => !!watch?.met(x, y),
    unwatch: () => watch?.stop(),
  });
})();
