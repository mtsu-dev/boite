<script lang="ts">
  import { errorText } from '../lib/errors';
  import { onMount, tick, untrack, type Snippet } from 'svelte';
  import { Pause, Play, ArrowUp, ArrowDown, Copy, Keyboard, MonitorSmartphone, Send } from '@lucide/svelte';
  import { isUserGesture, REMOTE_PRESS_MAX, REMOTE_TEXT_MAX, REMOTE_VIEWPORT_SIZE, type RemoteBrowserFrame, type RemoteBrowserInput, type RemoteBrowserPicker, type RemoteBrowserSizing } from '@boite/contracts';
  import { browserKey, hasKeyboard, liveInput, writeClipboardLater } from '../lib/live-input';
  import { keyCap } from '../lib/keybindings';
  import type { Store } from '../lib/store.svelte';
  import { percent } from '../lib/format';
  import { fill, strings } from '../lib/strings';
  import BrowserNav from './BrowserNav.svelte';
  import { normalizeUrl } from '../lib/browser-bridge';
  import { policySearch } from '../lib/policy';
  import { dragScroll, FRAME_INTERVAL, frameMaxWidth, framePoint, frameQuality, nextPollDelay, shownSize, zoomScroll } from '../lib/remote-browser-view';
  import { framePainter, frameStream, jpegBlob, type FrameStream, type PictureSize } from '../lib/remote-browser-stream';
  /**
   * One tab of the browser the conversation's agent drives on the machine that
   * runs it, watched and driven from any client. Without `tabId`, the agent's
   * active tab. AgentBrowserSurface keys this viewer by tab and profile.
   */
  /** `below`: the page's state under the toolbar, which stays where it is when a line appears. */
  /** `ondrive`: each click, key, text or scroll the viewer sends to the page, as the core counts them. */
  let { store, threadId, tabId, below, ondrive }: { store: Store; threadId: string; tabId?: string; below?: Snippet; ondrive?: () => void } = $props();
  const drove = (value: RemoteBrowserInput) => { if (isUserGesture(value)) ondrive?.(); };
  const uid = $props.id();
  let paused = $state(false), busy = $state(false), error = $state(''), text = $state('');
  /** Whether the page has the keyboard (`liveInput`): its ring says so. */
  let pageKeys = $state(false);
  let frame = $state.raw<RemoteBrowserFrame | null>(null), picture = $state<HTMLCanvasElement>();
  // Input must name a frame from the current stream. Use local time for its
  // age, including when a pointer gesture still holds an earlier frame.
  let streamGeneration = $state(0);
  const received = new WeakMap<RemoteBrowserFrame, { at: number; generation: number }>();
  let alive = true, generation = 0, timer: ReturnType<typeof setTimeout> | undefined;
  /**
   * A core that announces `browserStream` pushes the tab's frames on a socket of
   * their own (`remote-browser-stream.ts`); an older one, and a tab the desktop
   * app hosts (`pullOnly`), is asked for each frame with `browser.remoteFrame`.
   * Either way a frame is painted on the canvas.
   */
  let stream: FrameStream | null = null, pullOnly = false;
  // The size of the picture on the canvas: the box takes its proportions, so it is never stretched.
  let painted = $state.raw<PictureSize | null>(null);
  const painter = framePainter(size => { if (size?.width !== painted?.width || size?.height !== painted?.height) painted = size; });
  $effect(() => painter.attach(picture));
  let pending = false, requestedAt = 0;
  // What the next request asks for and when: see remote-browser-view.ts.
  let roundTrip = 0, unchanged = 0, failures = 0;
  let pointer: { x: number; y: number; lastX: number; lastY: number; moved: boolean; mouse: boolean; shift: boolean; from: { x: number; y: number } | null; frame: RemoteBrowserFrame; client: Store['client']; pressed?: { x: number; y: number } | null } | undefined;
  // A computer drives the page itself: keys, wheel, mouse selection and the clipboard, with no keys or text field below.
  const desk = hasKeyboard();
  let keyboardOpen = $state(true);
  let area = $state<HTMLElement>(), screen = $state<HTMLButtonElement>(), note = $state(''), noteTimer: ReturnType<typeof setTimeout> | undefined;
  /**
   * The `<select>` a tap opened. Chrome draws its list in a window of its own on
   * the agent's machine, which no frame shows: the list is drawn here, and a
   * choice goes back as `choose` at the tap's point.
   */
  type Tapped = Extract<RemoteBrowserInput, { kind: 'tap' }>;
  let choice = $state.raw<{ picker: RemoteBrowserPicker; tap: Tapped; place: { left: number; width: number; top?: number; bottom?: number; maxHeight: number } } | null>(null);
  let active = $state(-1), viewer = $state<HTMLElement>(), pickerList = $state<HTMLElement>();
  let lastTap = { at: 0, x: 0, y: 0, count: 0 };
  // Mouse and keyboard input, sent one at a time in the order it was made, without freezing the view between two.
  type Direct = Extract<RemoteBrowserInput, { kind: 'tap' | 'pointer' | 'press' | 'text' | 'select-all' }>;
  // `client`: a release, which goes to the machine of its press whatever became of the view.
  let queue: { value: Direct; target?: RemoteBrowserFrame; client?: Store['client'] }[] = [], draining: Promise<void> | null = null;
  // Pixels dragged but not yet sent, and where the finger started on the page.
  let scrollX = 0, scrollY = 0, scrolling = false, scrollAt: { x: number; y: number } | null = null;
  let frameClient = $state.raw<Store['client']>(null);
  let displaySettings = $state(false), viewportWidth = $state<number | undefined>(393), viewportHeight = $state<number | undefined>(700);
  let areaWidth = $state(0), areaHeight = $state(0), zoom = $state(0);
  let address = $state(''), editingAddress = false, fresh = $state(true);
  let displayButton = $state<HTMLButtonElement>(), displayPanel = $state<HTMLElement>();
  const addressId = `remote-address-${crypto.randomUUID()}`, hintId = `${addressId}-hint`, pickerId = `${addressId}-picker`;
  const secure = $derived(/^https:\/\//i.test(frame?.url ?? ''));
  const shown = $derived(frame ? shownSize(frame, painted) : null);
  const previewScale = $derived(shown ? (zoom || Math.min(areaWidth / shown.width, areaHeight / shown.height)) : 1);
  const requestWidth = $derived(frame ? frame.width * (zoom || Math.min(areaWidth / frame.width, areaHeight / frame.height)) : areaWidth);
  // The screen's density, which changes when the window moves to another screen or the page is zoomed.
  let pixelRatio = $state(window.devicePixelRatio || 1);
  const sizeOk = (n: number | null | undefined) => typeof n === 'number' && Number.isInteger(n) && n >= REMOTE_VIEWPORT_SIZE.min && n <= REMOTE_VIEWPORT_SIZE.max;
  const validSize = $derived(sizeOk(viewportWidth) && sizeOk(viewportHeight));
  const fromCurrentStream = (target: RemoteBrowserFrame) => received.get(target)?.generation === streamGeneration;
  /**
   * The frame shown when an input that moves the page (a size, an address, history, a reload) went:
   * the agent's machine retires it with every frame of the tab, then sends the page again. Until it
   * comes nothing is aimed at that frame, and the screen takes no tap, so none is refused for naming it.
   */
  let retired = $state.raw<RemoteBrowserFrame | null>(null);
  const usable = $derived(!!frame && frame !== retired && fromCurrentStream(frame) && frameClient === store.client && !paused && !busy && !error && store.connection === 'ready');
  function stop() {
    generation++; clearTimeout(timer);
    if (stream) { stream.stop(); stream = null; streamGeneration++; fresh = false; }
    painter.cancel();
  }
  function blank() { frame = null; frameClient = null; painter.clear(); }
  /** Whether input may still name `target`: the page a live stream shows is the page; any other frame is good for five seconds. */
  const aged = (target: RemoteBrowserFrame) => target === retired || !fromCurrentStream(target) ||
    (!(stream?.live && target === frame) && performance.now() - (received.get(target)?.at ?? -Infinity) > 5000);
  const widest = () => frameMaxWidth(requestWidth, pixelRatio);
  /** A new preview zoom keeps the middle of what the view showed in the middle. */
  function zoomTo(scale: number) {
    displaySettings = false;
    if (scale === zoom) return;
    const from = shown && { width: shown.width * previewScale, height: shown.height * previewScale };
    zoom = scale;
    if (!from || !area) return;
    const view = { left: area.scrollLeft, top: area.scrollTop, width: area.clientWidth, height: area.clientHeight };
    void tick().then(() => {
      if (!area || !shown) return;
      const to = zoomScroll(view, from, { width: shown.width * previewScale, height: shown.height * previewScale });
      area.scrollLeft = to.left; area.scrollTop = to.top;
    });
  }
  function showFrame(next: RemoteBrowserFrame, client: NonNullable<Store['client']>) {
    const receipt = { at: performance.now(), generation: streamGeneration };
    if (frame && fromCurrentStream(frame)) received.set(frame, receipt);
    received.set(next, receipt);
    frameClient = client; frame = next; error = ''; fresh = true;
    if (!editingAddress) address = next.url ?? '';
  }
  function watch(run: number) {
    const client = store.client;
    if (!client || client.state !== 'ready') { error = strings.remoteBrowser.reconnecting; return; }
    const mine = () => alive && run === generation;
    const swapped = () => { if (client === store.client) return false; stop(); blank(); error = strings.remoteBrowser.reconnecting; return true; };
    let next: RemoteBrowserFrame | null = null;
    stream = frameStream({
      client, threadId, ...(tabId ? { tabId } : {}), maxWidth: widest,
      page: (page) => {
        if (!mine() || swapped()) return;
        next = { ...page, base64: '' };
      },
      frame: (jpeg) => {
        if (!mine() || swapped() || !next) return;
        const page = next, from = streamGeneration;
        painter.paint(jpeg, () => { if (mine() && from === streamGeneration && !swapped()) showFrame(page, client); });
      },
      lost: () => { next = null; if (mine()) { streamGeneration++; painter.cancel(); fresh = false; } },
      failed: (reason) => { if (mine() && !swapped()) error = reason; },
      pull: () => { if (mine()) { pullOnly = true; resume(); } },
    });
  }
  const pushed = () => !pullOnly && store.core?.features?.browserStream === true && typeof store.client?.frames === 'function';
  $effect(() => { void requestWidth; void pixelRatio; untrack(() => stream?.resized()); });
  // A list stays with the page it was tapped on.
  $effect(() => { if (choice && (!frame || frame.width !== choice.tap.width || frame.height !== choice.tap.height || paused)) choice = null; });

  async function poll(run: number): Promise<void> {
    if (!alive || run !== generation || paused || document.hidden) return;
    if (pending || busy) { timer = setTimeout(() => void poll(run), 100); return; }
    pending = true; requestedAt = Date.now();
    const client = store.client, started = performance.now();
    let retry = false;
    try {
      if (!client || client.state !== 'ready') throw new Error(strings.remoteBrowser.reconnecting);
      const maxWidth = widest(), quality = frameQuality(roundTrip);
      // The frame shown: the core answers with a newer one, or that the page drew nothing new within a second.
      const after = frame && fromCurrentStream(frame) && frameClient === client ? frame.id : undefined;
      const next = await client.call('browser.remoteFrame', { threadId, ...(tabId ? { tabId } : {}), ...(maxWidth ? { maxWidth } : {}), ...(quality !== 55 ? { quality } : {}), ...(after ? { after } : {}) });
      const changed = 'unchanged' in next ? null : next;
      if (!alive || run !== generation) return;
      if (client !== store.client) { blank(); error = strings.remoteBrowser.reconnecting; }
      else {
        // The core's wait for the page is not the link's.
        roundTrip = Math.max(0, performance.now() - started - (next.waitedMs ?? 0)); failures = 0;
        if (!changed) {
          // The frame shown is still the page, and input aimed at it is still valid.
          if (frame && next.id === frame.id) { unchanged++; received.set(frame, { at: performance.now(), generation: streamGeneration }); error = ''; fresh = true; }
        } else {
          // A core from before `after` sends every frame again: identical ones count as unchanged.
          unchanged = frame && changed.base64 === frame.base64 && changed.width === frame.width && changed.height === frame.height ? unchanged + 1 : 0;
          // Decoded off the main thread, and drawn only once it is: a drag stays smooth and the frame before stays shown until then.
          if (changed.base64 && changed.base64 !== frame?.base64) {
            painter.paint(jpegBlob(changed.base64), () => { if (alive && run === generation && client === store.client) showFrame(changed, client); });
          } else showFrame(changed, client);
        }
      }
    } catch (cause) {
      if (alive && run === generation) {
        const reason = errorText(cause);
        // The core spaces frame requests; a refusal for asking early is not a failure.
        if (/wait before requesting/.test(reason)) retry = true;
        else { failures++; error = reason; }
      }
    }
    finally { pending = false; }
    if (alive && run === generation) timer = setTimeout(() => void poll(run), retry ? FRAME_INTERVAL : nextPollDelay({ roundTrip, unchanged, failures }));
  }
  function resume() {
    stop();
    if (!paused && !document.hidden) {
      const run = generation;
      if (pushed()) { watch(run); return; }
      timer = setTimeout(() => void poll(run), Math.max(0, FRAME_INTERVAL - (Date.now() - requestedAt)));
    }
  }
  /** After an input the page moves: the next frame comes at full rate, without dropping one in flight. */
  function kick() {
    unchanged = 0;
    // A stream needs no asking: the page's next frame is on its way.
    if (stream || pending || paused || document.hidden) return;
    clearTimeout(timer);
    const run = generation;
    timer = setTimeout(() => void poll(run), Math.max(0, FRAME_INTERVAL - (Date.now() - requestedAt)));
  }
  onMount(() => {
    const visibility = () => { if (document.hidden) { stop(); fresh = false; } else resume(); };
    // A phone back from the background, a reopened PWA or a returning network resumes at once.
    const back = () => { if (!document.hidden && !pending && !stream?.live) resume(); };
    // A query for the density now changes when it does, and is asked again for the next one. A window moved to
    // another screen is resized too, which an engine that does not report the query still does.
    let density: MediaQueryList | undefined;
    const ratio = () => {
      if (density && pixelRatio === (window.devicePixelRatio || 1)) return;
      density?.removeEventListener('change', ratio);
      pixelRatio = window.devicePixelRatio || 1;
      density = window.matchMedia?.(`(resolution: ${pixelRatio}dppx)`);
      density?.addEventListener('change', ratio);
    };
    ratio();
    window.addEventListener('resize', ratio);
    document.addEventListener('visibilitychange', visibility);
    for (const name of ['pageshow', 'online', 'focus'] as const) window.addEventListener(name, back);
    return () => {
      // A view closed mid-drag lets go of the page.
      if (pointer) release(pointer);
      pointer = undefined; alive = false; stop(); painter.close(); document.removeEventListener('visibilitychange', visibility);
      density?.removeEventListener('change', ratio); window.removeEventListener('resize', ratio);
      for (const name of ['pageshow', 'online', 'focus'] as const) window.removeEventListener(name, back);
    };
  });
  $effect(() => {
    const ready = store.connection === 'ready';
    if (!paused) untrack(() => { if (ready) failures = 0; resume(); }); else untrack(stop);
  });
  /** `closing`: a resize closes the Display panel, unless the page follows the panel on its own. */
  async function input(value: RemoteBrowserInput, target = frame, closing = true): Promise<boolean> {
    const client = store.client;
    if (!client || frameClient !== client || !target || !usable || aged(target)) return false;
    drove(value);
    const resizing = value.kind === 'viewport' || value.kind === 'reset-viewport';
    const moving = resizing || value.kind === 'navigate' || value.kind === 'history' || value.kind === 'reload';
    // A stream stays open across a resize: the frame this input names lives with it, and the page's new size comes on it.
    const reopened = resizing && !stream;
    if (resizing) { if (reopened) stop(); if (closing) displaySettings = false; if (pointer) release(pointer); pointer = undefined; }
    const run = generation, shown = frame;
    busy = true;
    try {
      const reply = await client.call('browser.remoteInput', { threadId, frameId: target.id, input: value });
      if (alive && run === generation && client === store.client && value.kind === 'text') text = '';
      if (alive && run === generation && client === store.client && value.kind === 'tap' && reply?.picker) open(reply.picker, value);
      // Those retire the frame on the agent's machine: show it as stale until the next one, which a page
      // that came meanwhile already is.
      if (moving) { fresh = false; if (frame === shown) retired = shown; }
      return true;
    }
    catch (cause) { if (alive && run === generation && client === store.client) error = errorText(cause); return false; }
    finally {
      busy = false;
      if (reopened && alive && run === generation) { blank(); resume(); }
      else if (alive) kick();
    }
  }
  const old = aged;
  /** Keys typed while a request is in flight leave together in the next one. */
  function direct(value: Direct, target?: RemoteBrowserFrame) {
    drove(value);
    const last = queue.at(-1)?.value;
    if (value.kind === 'press' && last?.kind === 'press' && last.keys.length + value.keys.length <= REMOTE_PRESS_MAX) last.keys.push(...value.keys);
    // A mouse that moved again before the last move left goes straight to where it is now.
    else if (value.kind === 'pointer' && value.action === 'move' && last?.kind === 'pointer' && last.action === 'move' && last.buttons === value.buttons) queue[queue.length - 1] = { value, ...(target ? { target } : {}) };
    else queue.push({ value: value.kind === 'press' ? { kind: 'press', keys: [...value.keys] } : value, ...(target ? { target } : {}) });
    draining ??= drain().finally(() => { draining = null; });
  }
  async function drain(): Promise<void> {
    // What cannot land on the page the user saw is dropped, never replayed on another; a release still goes.
    const drop = () => { queue = queue.filter(entry => entry.client); };
    while (queue.length) {
      const { value, target = frame, client: owner } = queue.shift()!, client = owner ?? store.client;
      if (!owner && (!alive || !client || frameClient !== client || !target || paused || store.connection !== 'ready' || old(target))) { drop(); continue; }
      if (!client || !target) continue;
      try {
        const reply = await client.call('browser.remoteInput', { threadId, frameId: target.id, input: value });
        if (alive && client === store.client && value.kind === 'tap' && reply?.picker) open(reply.picker, value);
      }
      catch (cause) { drop(); if (!owner && alive && client === store.client) error = errorText(cause); }
      finally { if (alive) kick(); }
    }
  }
  /** Draws the tapped list under its field, or over it when the view has more room there. */
  function open(picker: RemoteBrowserPicker, tap: Tapped) {
    const box = picture?.getBoundingClientRect(), frameBox = viewer?.getBoundingClientRect();
    if (!box || !frameBox || !picker.options.some(option => !option.hidden)) return;
    const left = box.left - frameBox.left + picker.rect.x * box.width, top = box.top - frameBox.top + picker.rect.y * box.height;
    const width = Math.min(frameBox.width - 8, Math.max(160, picker.rect.width * box.width)), field = picker.rect.height * box.height;
    const below = frameBox.height - top - field - 4, above = top - 4;
    const room = below >= Math.min(240, above) ? { top: top + field + 2, maxHeight: Math.min(320, below - 4) } : { bottom: frameBox.height - top + 2, maxHeight: Math.min(320, above - 4) };
    choice = { picker, tap, place: { left: Math.max(4, Math.min(left, frameBox.width - width - 4)), width, ...room } };
    active = picker.selected;
    requestAnimationFrame(() => pickerList?.querySelector('[aria-selected=true]')?.scrollIntoView?.({ block: 'nearest' }));
  }
  function choose(index: number) {
    const shown = choice, target = frame;
    choice = null;
    const option = shown?.picker.options[index];
    // The list belongs to the page it was tapped on: a resized page drops it.
    if (!shown || !option || option.disabled || option.hidden || !target || target.width !== shown.tap.width || target.height !== shown.tap.height) return;
    if (index !== shown.picker.selected) void input({ kind: 'choose', x: shown.tap.x, y: shown.tap.y, width: shown.tap.width, height: shown.tap.height, index, label: option.label });
  }
  /** The keys a list takes while it is open: the arrows, Home, End, Enter, Space and Escape. */
  function pickerKey(event: KeyboardEvent): boolean {
    if (!choice) return false;
    const options = choice.picker.options, usable = (i: number) => !!options[i] && !options[i]!.disabled && !options[i]!.hidden;
    const step = (from: number, by: number) => { for (let i = from + by; i >= 0 && i < options.length; i += by) if (usable(i)) return i; return from; };
    if (event.key === 'Escape') choice = null;
    else if (event.key === 'Enter' || event.key === ' ') choose(active);
    else if (event.key === 'ArrowDown') active = step(active, 1);
    else if (event.key === 'ArrowUp') active = step(active, -1);
    else if (event.key === 'Home') active = step(-1, 1);
    else if (event.key === 'End') active = step(options.length, -1);
    else return false;
    requestAnimationFrame(() => document.getElementById(`${pickerId}-${active}`)?.scrollIntoView?.({ block: 'nearest' }));
    return true;
  }
  /** The page's selected text, once what was typed before the copy has reached it. */
  async function selection(cut = false): Promise<{ text: string; truncated: boolean }> {
    await draining;
    const client = store.client, target = frame;
    if (!client || frameClient !== client || !target) return { text: '', truncated: false };
    const { text, truncated } = await client.call('browser.remoteSelection', { threadId, frameId: target.id });
    if (truncated) say(cut ? strings.remoteBrowser.cutTooLong : strings.remoteBrowser.copyCut);
    return { text, truncated };
  }
  function say(text: string) { note = text; clearTimeout(noteTimer); noteTimer = setTimeout(() => { note = ''; }, 3000); }
  /** The Copy button, for a screen with no Control+C. */
  async function copySelection() {
    const picked = selection();
    try {
      const written = await writeClipboardLater(picked.then(({ text }) => text));
      if (!written || !(await picked).truncated) say(written ? strings.remoteBrowser.copied : strings.remoteBrowser.nothingSelected);
    }
    catch (cause) { say(errorText(cause)); }
  }
  onMount(() => {
    const live = liveInput(() => area, {
      key(event) {
        if (choice) return pickerKey(event);
        if (!frame || paused) return false;
        const sent = browserKey(event);
        if (!sent) return false;
        direct(sent === 'select-all' ? { kind: 'select-all' } : 'press' in sent ? { kind: 'press', keys: [sent.press] } : { kind: 'text', text: sent.text });
        return true;
      },
      paste(pasted) { for (let at = 0; at < pasted.length; at += REMOTE_TEXT_MAX) direct({ kind: 'text', text: pasted.slice(at, at + REMOTE_TEXT_MAX) }); },
      copy: selection,
      cut() { direct({ kind: 'press', keys: ['Backspace'] }); },
      failed(reason) { say(reason); },
      armed(on) { pageKeys = on; },
    });
    return () => { live.destroy(); clearTimeout(noteTimer); };
  });
  // The wheel scrolls the page, not the panel: the listener must be able to cancel it.
  $effect(() => {
    const node = screen;
    if (!node) return;
    node.addEventListener('wheel', wheel, { passive: false });
    return () => node.removeEventListener('wheel', wheel);
  });
  function wheel(event: WheelEvent) {
    choice = null;
    if (zoom || event.ctrlKey || !usable || !frame) return;
    event.preventDefault();
    const unit = event.deltaMode === 1 ? 40 : event.deltaMode === 2 ? frame.height : 1;
    scrollAt = point(event, frame);
    scrollX -= event.deltaX * unit; scrollY -= event.deltaY * unit;
    flushScroll();
  }
  const fitted = $derived(!!frame && Math.abs(frame.width - areaWidth) <= 2 && Math.abs(frame.height - areaHeight) <= 2);
  /** A panel's side as a page's: whole CSS pixels within the bounds of a viewport. */
  const pageSide = (n: number) => Math.max(REMOTE_VIEWPORT_SIZE.min, Math.min(REMOTE_VIEWPORT_SIZE.max, Math.round(n)));
  /**
   * The page takes the size of the panel that shows it unless someone chose
   * one (`sizing` `pinned`; a core from before it says nothing, and the page is
   * left as it is). This view fits it when it opens, once its own panel has
   * held a new size for `FOLLOW_MS` (never at each pixel of a drag), and when
   * the agent gives the page back (`free`), marked `follow`: the core drops it
   * if someone chose a size before it arrived. It never answers a change of the
   * page: when another view fits it, this view counts its own panel as
   * followed, so two views never resize it back and forth and the last one that
   * acts keeps it. On a touch screen the keyboard and a folding address bar
   * change the screen's height: a panel that only changes height with it is
   * not followed, while one whose width changes (the phone turns) or whose
   * height changes on a screen that did not (the app's own layout) is. Preview
   * zoom leaves the size alone, and the panel is followed again once it fits.
   */
  const FOLLOW_MS = 250;
  const sizing = $derived(frame?.sizing);
  const following = $derived(sizing === 'free' || sizing === 'fit');
  // This view's panel, and the screen's height, as it last fitted the page to it or saw another view fit it; who held the page then.
  let followed: { width: number; height: number; screen: number } | null = null, held: RemoteBrowserSizing | undefined, followTimer: ReturnType<typeof setTimeout> | undefined;
  const panelSize = () => ({ width: pageSide(areaWidth), height: pageSide(areaHeight) });
  const screenHeight = () => Math.round(window.visualViewport?.height ?? window.innerHeight);
  const seen = (size: { width: number; height: number }) => ({ ...size, screen: screenHeight() });
  const followSoon = () => { clearTimeout(followTimer); followTimer = setTimeout(follow, FOLLOW_MS); };
  $effect(() => {
    void areaWidth; void areaHeight; void zoom; void usable;
    untrack(followSoon);
    return () => clearTimeout(followTimer);
  });
  $effect(() => {
    const now = sizing;
    untrack(() => {
      const before = held;
      held = now;
      if (now === before) return;
      // Given back: this view fits it. Opened on a page a view fits: this one too. Fitted by a view since: by this one's panel too.
      if (now === 'free') { followed = null; followSoon(); }
      else if (now === 'pinned') followed = null;
      else if (now === 'fit' && before === undefined) followSoon();
      // Our fit may arrive after the panel changed again. Keep the size we actually sent
      // so the pending follow still sees that change. Without a local fit, accept another view's.
      else if (now === 'fit' && !followed) followed = seen(panelSize());
    });
  });
  function follow() {
    if (!alive || !following || zoom || !usable || !frame || areaWidth <= 0 || areaHeight <= 0) return;
    const size = panelSize();
    if (followed && followed.width === size.width && (followed.height === size.height || (!desk && followed.screen !== screenHeight()))) return;
    if (frame.width !== size.width || frame.height !== size.height) resize(size.width, size.height, 'follow');
    else followed = seen(size);
  }
  /** `pin`: a size chosen here, which stays. `fit`: Fit this screen. `follow`: this panel's new size, as `follow` finds it. */
  async function resize(width: number, height: number, how: 'pin' | 'fit' | 'follow' = 'pin') {
    const size = { width: pageSide(width), height: pageSide(height) };
    if (how !== 'follow') {
      viewportWidth = size.width; viewportHeight = size.height;
      zoom = 0;
    }
    if (how === 'pin') return void input({ kind: 'viewport', ...size });
    const previous = followed, sent = seen(size);
    followed = sent;
    const accepted = await input({ kind: 'viewport', ...size, fit: true, ...(how === 'follow' ? { follow: true as const } : {}) }, frame, how === 'fit');
    if (!accepted && followed === sent) followed = previous;
  }
  /** What a point on the canvas is measured against: the picture it shows, which covers the page whole. */
  const drawnOf = (current: RemoteBrowserFrame) => picture && picture.width > 0 && picture.height > 0 ? { width: picture.width, height: picture.height } : current;
  function point(event: MouseEvent, current: RemoteBrowserFrame) {
    return picture ? framePoint(picture.getBoundingClientRect(), drawnOf(current), event.clientX, event.clientY) : null;
  }
  /** As `point`, for a drag released outside the picture: it ends on the nearest edge. */
  function edgePoint(event: MouseEvent, current: RemoteBrowserFrame) {
    if (!picture) return null;
    const box = picture.getBoundingClientRect(), within = (n: number, low: number, size: number) => Math.max(low, Math.min(low + size, n));
    return framePoint(box, drawnOf(current), within(event.clientX, box.left, box.width), within(event.clientY, box.top, box.height));
  }
  function down(event: PointerEvent) {
    choice = null;
    if (!usable || !frame || event.button !== 0) return;
    pointer = { x: event.clientX, y: event.clientY, lastX: event.clientX, lastY: event.clientY, moved: false, mouse: event.pointerType === 'mouse', shift: event.shiftKey, from: point(event, frame), frame, client: frameClient };
    scrollX = 0; scrollY = 0; scrollAt = point(event, frame);
    if (event.currentTarget instanceof Element) event.currentTarget.setPointerCapture?.(event.pointerId);
  }
  /** The page follows the finger while it moves: one wheel in flight, the rest added to the next. */
  function flushScroll() {
    const target = frame, client = store.client, at = scrollAt;
    if (scrolling || (!scrollX && !scrollY) || !target || !client || frameClient !== client || aged(target)) return;
    const delta = dragScroll(scrollX, scrollY, picture?.getBoundingClientRect().width ?? 0, target.width);
    scrollX = 0; scrollY = 0;
    if (!delta.x && !delta.y) return;
    ondrive?.();
    scrolling = true;
    void client.call('browser.remoteInput', { threadId, frameId: target.id, input: { kind: 'scroll', ...delta, ...(at ? { at } : {}) } })
      .catch(() => {})
      .finally(() => { scrolling = false; kick(); flushScroll(); });
  }
  /**
   * The mouse goes to the page as it moves, hovering or held: a slider, a
   * puzzle piece or a selection follows it, and the page sees a person's path.
   * A press waits for the first move past the click threshold, so a click stays
   * a tap with its double click and its `<select>` list.
   */
  function mouse(action: 'move' | 'down', at: { x: number; y: number } | null, buttons: 0 | 1 = 0): boolean {
    const current = frame;
    if (!at || !current || !usable || zoom || choice) return false;
    direct({ kind: 'pointer', action, ...at, width: current.width, height: current.height, ...(action === 'move' ? { buttons } : {}) }, current);
    return true;
  }
  /** The press goes where the button went down, on the page that frame showed. */
  function press(start: NonNullable<typeof pointer>) {
    if (start.pressed !== undefined) return;
    const at = frame && start.from && frame.width === start.frame.width && frame.height === start.frame.height ? start.from : null;
    start.pressed = at && mouse('down', at) ? at : null;
  }
  /**
   * Lets go of a pressed button whatever became of the view since (an error,
   * a pause, a lost link, a closed panel): on the machine of the press, after
   * the moves before it. A page left with its button down drags everything.
   */
  function release(start: NonNullable<typeof pointer>, event?: MouseEvent) {
    const client = start.client;
    if (!start.pressed || !client) return;
    const target = frame && frameClient === client ? frame : start.frame;
    const at = (event && edgePoint(event, target)) ?? start.pressed;
    start.pressed = null;
    queue.push({ value: { kind: 'pointer', action: 'up', ...at, width: target.width, height: target.height }, target, client });
    draining ??= drain().finally(() => { draining = null; });
  }
  function move(event: PointerEvent) {
    const start = pointer;
    if (!start) { if (event.pointerType === 'mouse' && frame) mouse('move', point(event, frame)); return; }
    if (zoom) {
      // An enlarged preview pans under the mouse as under a finger: nothing reaches the page.
      if (start.mouse && area) {
        area.scrollLeft -= event.clientX - start.lastX; area.scrollTop -= event.clientY - start.lastY;
        // Past a click's wobble the release is the end of a pan, not a click on the page.
        start.moved ||= Math.hypot(event.clientX - start.x, event.clientY - start.y) > 8;
      }
      start.lastX = event.clientX; start.lastY = event.clientY;
      return;
    }
    if (!start.moved && Math.hypot(event.clientX - start.x, event.clientY - start.y) <= 8) return;
    start.moved = true;
    if (start.mouse) {
      // The press goes where the button went down, then the path from there.
      press(start);
      if (start.pressed && frame) { start.pressed = edgePoint(event, frame) ?? start.pressed; mouse('move', start.pressed, 1); }
      return;
    }
    scrollX += event.clientX - start.lastX; scrollY += event.clientY - start.lastY;
    start.lastX = event.clientX; start.lastY = event.clientY;
    flushScroll();
  }
  function up(event: PointerEvent) {
    const start = pointer; pointer = undefined;
    if (!start) return;
    if (start.mouse && (start.moved || Math.hypot(event.clientX - start.x, event.clientY - start.y) > 8)) {
      if (start.client === store.client) press(start);
      release(start, event);
      return;
    }
    if (start.client !== store.client) return;
    const size = { width: start.frame.width, height: start.frame.height };
    if (start.moved || Math.hypot(event.clientX - start.x, event.clientY - start.y) > 8) {
      if (zoom) return; // Enlarged previews pan locally; arrow buttons scroll the shared page.
      scrollX += event.clientX - start.lastX; scrollY += event.clientY - start.lastY;
      flushScroll();
    } else {
      const p = point(event, start.frame);
      if (!p) return;
      // A second and a third click at the same place select the word, then the paragraph.
      const again = performance.now() - lastTap.at < 450 && Math.hypot(event.clientX - lastTap.x, event.clientY - lastTap.y) <= 6;
      const count = (again ? Math.min(3, lastTap.count + 1) : 1) as 1 | 2 | 3;
      lastTap = { at: performance.now(), x: event.clientX, y: event.clientY, count };
      const tap = { kind: 'tap' as const, ...p, ...size, ...(count > 1 ? { count } : {}), ...(start.shift ? { shift: true } : {}) };
      if (start.mouse) direct(tap, start.frame); else void input(tap, start.frame);
    }
  }
  /** A browser sends no pointer event to a disabled button: a drag held while the view failed ends here. */
  function windowUp(event: PointerEvent) { if (pointer) up(event); }
  function windowCancel() { if (pointer) cancel(); }
  /** A held mouse the system took away lets go of the page where it was last seen. */
  function cancel() {
    const start = pointer; pointer = undefined;
    if (start) release(start);
  }
  /** A transient panel: Escape or a press outside it closes it, and Escape puts the keyboard back on its button. */
  function displayKey(event: KeyboardEvent) {
    if (!displaySettings || event.key !== 'Escape' || event.defaultPrevented) return;
    event.preventDefault(); event.stopPropagation();
    displaySettings = false; displayButton?.focus();
  }
  function displayOutside(event: PointerEvent) {
    const target = event.target as Node | null;
    if (displaySettings && target && !displayPanel?.contains(target) && !displayButton?.contains(target)) displaySettings = false;
  }
  /**
   * A click that focuses the bar keeps the whole address selected, so what is typed next replaces it:
   * WebKit puts the caret where the button comes up, inside the address the focus had selected.
   */
  let selectOnUp = false;
  function addressUp(event: MouseEvent & { currentTarget: HTMLInputElement }) {
    if (!selectOnUp) return;
    selectOnUp = false;
    event.preventDefault();
    event.currentTarget.select();
  }
  /** Escape gives up an edit: the bar shows the page's address again. */
  function addressKey(event: KeyboardEvent) {
    if (event.key !== 'Escape' || event.isComposing) return;
    event.preventDefault(); event.stopPropagation();
    address = frame?.url ?? '';
    if (event.currentTarget instanceof HTMLInputElement) event.currentTarget.blur();
  }
  function go(event: SubmitEvent) {
    event.preventDefault();
    const url = normalizeUrl(address, policySearch(store.policy));
    if (!url) { error = strings.remoteBrowser.badAddress; return; }
    (document.activeElement as HTMLElement | null)?.blur?.();
    editingAddress = false; address = url;
    void input({ kind: 'navigate', url });
  }
  async function sendText(enter: boolean) {
    const value = text;
    if (value && !await input({ kind: 'text', text: value })) return;
    if (enter) await input({ kind: 'key', key: 'Enter' });
  }
  /** iOS sends Return and an erase on an empty field as key events: they act on the page. */
  function textKey(event: KeyboardEvent) {
    if (event.isComposing) return;
    if (event.key === 'Enter') { event.preventDefault(); void sendText(true); }
    else if (event.key === 'Backspace' && text === '') { event.preventDefault(); void input({ kind: 'key', key: 'Backspace' }); }
  }
</script>

<svelte:window onpointerup={windowUp} onpointercancel={windowCancel} onpointerdown={displayOutside} onkeydown={displayKey} />

<section class="remote" data-testid="remote-browser" aria-label={strings.remoteBrowser.title}>
  <BrowserNav {addressId} {secure} loading={!!frame && !fresh && !paused} spinning={!!frame && !fresh} disabled={!usable} onsubmit={go}
    onback={() => void input({ kind: 'history', direction: 'back' })} onforward={() => void input({ kind: 'history', direction: 'forward' })} onreload={() => void input({ kind: 'reload' })}>
    {#snippet field()}
      <input id={addressId} bind:value={address} data-testid="remote-browser-address" type="text" inputmode="url" enterkeyhint="go" autocomplete="off" autocapitalize="off" autocorrect="off" spellcheck="false" maxlength="4096" aria-label={strings.remoteBrowser.address} placeholder={strings.remoteBrowser.addressPlaceholder} onpointerdown={e => { selectOnUp = document.activeElement !== e.currentTarget; }} onmouseup={addressUp} onfocus={e => { editingAddress = true; e.currentTarget.select(); }} onblur={() => { editingAddress = false; }} onkeydown={addressKey} />
    {/snippet}
    {#snippet status()}
      {#if !paused && (error || !frame)}<span class="state ui-label" data-testid="remote-browser-state">{error ? strings.remoteBrowser.reconnecting : strings.remoteBrowser.waiting}</span>{/if}
    {/snippet}
    {#snippet actions()}
      {#if !desk}<button type="button" class="ghost small icon toggle" data-testid="remote-browser-keyboard" aria-expanded={keyboardOpen} title={strings.remoteBrowser.keyboard} aria-label={strings.remoteBrowser.keyboard} onclick={() => { keyboardOpen = !keyboardOpen; }}><Keyboard size={16} /></button>{/if}
      <button bind:this={displayButton} type="button" class="ghost small icon" data-testid="remote-browser-display" aria-expanded={displaySettings} title={strings.remoteBrowser.display} aria-label={strings.remoteBrowser.display} onclick={() => { displaySettings = !displaySettings; if (frame) { viewportWidth = frame.width; viewportHeight = frame.height; } }}><MonitorSmartphone size={15} strokeWidth={1.75} /></button>
      <button type="button" class="ghost small icon toggle" data-testid="remote-browser-pause" aria-pressed={paused} title={paused ? strings.remoteBrowser.resume : strings.remoteBrowser.pause} aria-label={paused ? strings.remoteBrowser.resume : strings.remoteBrowser.pause} onclick={() => { paused = !paused; }}>{#if paused}<Play size={14} strokeWidth={1.75} />{:else}<Pause size={14} strokeWidth={1.75} />{/if}</button>
    {/snippet}
  </BrowserNav>
  {@render below?.()}
  {#if error}<div class="error" role="status" data-testid="remote-browser-error"><p>{error}</p></div>{/if}
  <div class="viewer" bind:this={viewer}>
  {#if displaySettings}
    <section bind:this={displayPanel} class="display-settings" aria-label={strings.remoteBrowser.display} data-testid="remote-browser-display-settings">
      <strong>{strings.remoteBrowser.resolution} {frame ? `${frame.width} × ${frame.height}` : ''}</strong>
      <div class="options">
        <button class="small" disabled={!usable} aria-pressed={sizing ? following : fitted} onclick={() => resize(areaWidth, areaHeight, 'fit')}><span class="ui-label">{strings.remoteBrowser.fitPhone}</span></button>
        <button class="small" disabled={!usable} onclick={() => resize(393, 700)}><span class="ui-label">{strings.remoteBrowser.phone}</span></button>
        <button class="small" disabled={!usable} onclick={() => resize(768, 1024)}><span class="ui-label">{strings.remoteBrowser.tablet}</span></button>
        <button class="small" disabled={!usable} onclick={() => resize(1366, 768)}><span class="ui-label">PC</span></button>
        <button class="small" disabled={!usable || !frame} onclick={() => frame && resize(frame.height, frame.width)}><span class="ui-label">{strings.remoteBrowser.rotate}</span></button>
      </div>
      <form onsubmit={e => { e.preventDefault(); if (validSize) resize(viewportWidth!, viewportHeight!); }}>
        <label>{strings.remoteBrowser.width}<input type="number" min={REMOTE_VIEWPORT_SIZE.min} max={REMOTE_VIEWPORT_SIZE.max} step="1" required aria-invalid={!sizeOk(viewportWidth)} aria-describedby="{uid}-size" data-testid="remote-browser-width" bind:value={viewportWidth} /></label>
        <label>{strings.remoteBrowser.height}<input type="number" min={REMOTE_VIEWPORT_SIZE.min} max={REMOTE_VIEWPORT_SIZE.max} step="1" required aria-invalid={!sizeOk(viewportHeight)} aria-describedby="{uid}-size" data-testid="remote-browser-height" bind:value={viewportHeight} /></label>
        <button class="small" type="submit" disabled={!usable || !validSize}><span class="ui-label">{strings.remoteBrowser.apply}</span></button>
      </form>
      <!-- The range, always: an out-of-range size says why Apply waits. -->
      <small id="{uid}-size" class:invalid={!validSize} data-testid="remote-browser-size-range">{fill(strings.remoteBrowser.sizeRange, { min: String(REMOTE_VIEWPORT_SIZE.min), max: String(REMOTE_VIEWPORT_SIZE.max) })}</small>
      <small>{strings.remoteBrowser.sharedSize}</small>
      {#if paused}<small data-testid="remote-browser-size-paused">{strings.remoteBrowser.sizePaused}</small>{/if}
      <button class="small ghost restore" disabled={!usable} onclick={() => void input({ kind: 'reset-viewport' })}><span class="ui-label">{strings.remoteBrowser.restoreSize}</span></button>
      <strong>{strings.remoteBrowser.previewZoom}</strong>
      <div class="options">
        <button class="small" aria-pressed={zoom === 0} onclick={() => zoomTo(0)}><span class="ui-label">{strings.remoteBrowser.fit}</span></button>
        {#each [1, 1.5, 2] as scale}<button class="small" aria-pressed={zoom === scale} onclick={() => zoomTo(scale)}><span class="ui-label">{percent(scale * 100)}</span></button>{/each}
      </div>
    </section>
  {/if}
  <div class="screen-area" class:zoomed={zoom > 0} class:page-keys={pageKeys && !!frame} title={desk && frame ? strings.remoteBrowser.deskHint : undefined} bind:this={area} bind:clientWidth={areaWidth} bind:clientHeight={areaHeight}>
    {#if frame}
      <button bind:this={screen} type="button" class="screen" style:width={`${(shown?.width ?? frame.width) * previewScale}px`} style:height={`${(shown?.height ?? frame.height) * previewScale}px`} class:stale={paused || error} class:desk aria-label={desk ? strings.remoteBrowser.interactDesk : strings.remoteBrowser.interact} aria-describedby={desk ? hintId : undefined} disabled={!usable} onpointerdown={down} onpointermove={move} onpointerup={up} onpointercancel={cancel} oncontextmenu={e => e.preventDefault()}>
        <canvas bind:this={picture} width="0" height="0" aria-label={strings.remoteBrowser.image} data-testid="remote-browser-frame"></canvas>
      </button>
    {:else}<p class="empty">{strings.remoteBrowser.waiting}</p>{/if}
    {#if choice}
      {@const place = choice.place}
      {@const options = choice.picker.options}
      <div class="picker" role="listbox" tabindex="-1" bind:this={pickerList} data-testid="remote-browser-picker" aria-label={strings.remoteBrowser.options} aria-activedescendant={active >= 0 ? `${pickerId}-${active}` : undefined}
        style:left={`${place.left}px`} style:width={`${place.width}px`} style:top={place.top === undefined ? undefined : `${place.top}px`} style:bottom={place.bottom === undefined ? undefined : `${place.bottom}px`} style:max-height={`${Math.max(80, place.maxHeight)}px`}>
        {#each options as option, index}
          {#if !option.hidden}
            {#if option.group && option.group !== options.slice(0, index).findLast(other => !other.hidden)?.group}<span class="group ui-label">{option.group}</span>{/if}
            <button type="button" role="option" tabindex="-1" id={`${pickerId}-${index}`} class:active={index === active} class:grouped={!!option.group} aria-selected={index === choice.picker.selected} disabled={option.disabled} onpointerenter={() => { if (!option.disabled) active = index; }} onclick={() => choose(index)}>{option.label || '\u00a0'}</button>
          {/if}
        {/each}
      </div>
    {/if}
    {#if desk}<span id={hintId} class="visually-hidden">{strings.remoteBrowser.deskHint}</span>{/if}
  </div>
  {#if desk && note}<small class="toast" role="status" data-testid="remote-browser-note">{note}</small>{/if}
  <!-- Paused says so over the page, leaving the address in the bar. -->
  {#if paused}<small class="toast paused" role="status" data-testid="remote-browser-state">{strings.remoteBrowser.paused}</small>{/if}
  </div>
  {#if !desk && keyboardOpen}
  <footer>
    <div class="keys"><button type="button" class="ghost small icon" disabled={!usable} onclick={() => void input({ kind: 'scroll', x: 0, y: -500 })} aria-label={strings.remoteBrowser.scrollUp}><ArrowUp size={16} /></button><button type="button" class="ghost small icon" disabled={!usable} onclick={() => void input({ kind: 'scroll', x: 0, y: 500 })} aria-label={strings.remoteBrowser.scrollDown}><ArrowDown size={16} /></button>
      {#each (['Tab', 'Enter', 'Escape', 'Backspace'] as const) as key}<button type="button" class="ghost small" disabled={!usable} onclick={() => void input({ kind: 'key', key })}><span class="ui-label">{key === 'Backspace' ? '⌫' : keyCap(key)}</span></button>{/each}
      <button type="button" class="ghost small icon" data-testid="remote-browser-copy" disabled={!usable} aria-label={strings.remoteBrowser.copy} title={strings.remoteBrowser.copy} onclick={() => void copySelection()}><Copy size={15} /></button>
    </div>
    <form onsubmit={e => { e.preventDefault(); void sendText(false); }}><input bind:value={text} data-testid="remote-browser-text" maxlength="2000" enterkeyhint="send" autocomplete="off" autocapitalize="off" autocorrect="off" spellcheck="false" aria-label={strings.remoteBrowser.text} placeholder={strings.remoteBrowser.text} onkeydown={textKey} /><button type="submit" class="ghost small icon" disabled={!usable || !text} aria-label={strings.remoteBrowser.send}><Send size={16} /></button></form>
    {#if note}<small class="note" role="status" data-testid="remote-browser-note">{note}</small>{/if}
    <small class="hint">{zoom ? strings.remoteBrowser.panHint : strings.remoteBrowser.gesture}</small>
  </footer>
  {/if}
</section>

<style>
  .remote { flex: 1; min-height: 0; height: 100%; display: flex; flex-direction: column; position: relative; overflow-x: clip; container: browser-view / inline-size; }
  small, .empty { color: var(--color-muted-foreground); font-size: var(--text-sm); }
  .visually-hidden { position: absolute; width: 1px; height: 1px; overflow: hidden; clip-path: inset(50%); white-space: nowrap; }
  .state { flex: none; margin-left: 6px; font-size: var(--text-xs); color: var(--color-muted-foreground); }
  .toggle[aria-pressed=true] { color: var(--color-foreground); background: var(--color-active); }
  .viewer { position: relative; flex: 1; min-height: 80px; overflow: hidden; }
  .screen-area { width: 100%; height: 100%; display: flex; background: var(--color-background); overflow: hidden; }
  /* Only an enlarged preview scrolls: at Fit a scrollbar would change the panel's size the page follows. */
  .screen-area.zoomed { overflow: auto; }
  .zoomed .screen { touch-action: pan-x pan-y; }
  .display-settings { position: absolute; z-index: 3; top: 6px; right: 8px; width: min(320px, calc(100% - 16px)); max-height: calc(100% - 12px); overflow-x: hidden; overflow-y: auto; padding: 12px; display: grid; gap: 8px; background: var(--overlay-surface); border: 1px solid var(--overlay-edge); border-radius: var(--radius-overlay); box-shadow: var(--shadow-overlay); }
  .display-settings strong { font-size: var(--text-xs); font-weight: 600; color: var(--color-muted-foreground); }
  .options { display: flex; flex-wrap: wrap; gap: 4px; }
  .display-settings label { flex: 1; min-width: 0; display: grid; gap: 2px; font-size: var(--text-xs); color: var(--color-muted-foreground); }
  .display-settings input { width: 100%; height: var(--control-sm); font-size: var(--text-sm); }
  .display-settings form { display: flex; gap: 6px; align-items: flex-end; }
  .display-settings .restore { justify-self: start; }
  .display-settings small.invalid { color: var(--color-danger); }
  .options [aria-pressed=true] { color: var(--color-foreground); border-color: var(--color-muted-foreground); background: var(--color-active); }
  .screen { flex: none; margin: 0 auto auto; padding: 0; border: 0; border-radius: 0; background: transparent; box-shadow: none; touch-action: none; cursor: default; -webkit-touch-callout: none; -webkit-user-select: none; user-select: none; -webkit-tap-highlight-color: transparent; }
  .screen:hover:not(:disabled) { background: transparent; }
  .screen:active:not(:disabled) { transform: none; }
  .screen:disabled { opacity: 1; } .screen.stale { opacity: .55; }
  /* The viewer clips what overflows it: the ring is drawn inside the page. */
  .screen:focus-visible { outline-offset: -2px; }
  /* The page has the keyboard: a ring the whole time, until a click elsewhere or Escape twice. */
  .screen-area.page-keys { outline: var(--focus-ring); outline-offset: -2px; }
  canvas { display: block; width: 100%; height: 100%; pointer-events: none; -webkit-user-select: none; user-select: none; }
  .picker { position: absolute; z-index: 4; overflow-x: hidden; overflow-y: auto; padding: 4px; display: flex; flex-direction: column; background: var(--overlay-surface); border: 1px solid var(--overlay-edge); border-radius: var(--radius-overlay); box-shadow: var(--shadow-overlay); overscroll-behavior: contain;
    /* Placed under the page's select: reduced motion's blanket transition would slide it there. */
    transition-property: none; }
  .picker button { flex: none; justify-content: flex-start; min-height: var(--control-sm); padding: 4px 10px; border: 0; border-radius: var(--radius-sm); background: transparent; box-shadow: none; color: var(--color-foreground); font-size: var(--text-sm); text-align: left; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .picker button.grouped { padding-left: 20px; }
  .picker button.active:not(:disabled) { background: var(--color-surface-3); }
  .picker button[aria-selected=true] { color: var(--color-foreground); background: var(--color-active); }
  .picker button:disabled { color: var(--color-muted-foreground); opacity: .6; }
  .picker .group { padding: 6px 10px 2px; font-size: var(--text-xs); font-weight: 600; color: var(--color-muted-foreground); }
  .toast.paused { top: 12px; bottom: auto; }
  .toast { position: absolute; left: 50%; bottom: 12px; transform: translateX(-50%); width: max-content; max-width: calc(100% - 24px); padding: 6px 12px; border-radius: var(--radius-xl); background: var(--overlay-surface); color: var(--color-foreground); box-shadow: var(--shadow-overlay); font-size: var(--text-xs); pointer-events: none; }
  footer { padding: 6px 8px max(8px, env(safe-area-inset-bottom)); display: grid; gap: 6px; border-top: 1px solid var(--color-border); background: var(--color-surface); }
  .keys { display: flex; gap: 2px; overflow-x: auto; scrollbar-width: none; }
  .keys::-webkit-scrollbar { display: none; }
  .keys button { flex: none; }
  /* A thumb gets the app's touch size on the typing keys and in Display. */
  @media (pointer: coarse) { .keys button, .display-settings button { min-height: var(--touch-target); } .keys button.icon { min-width: var(--touch-target); } }
  footer form { display: flex; gap: 4px; align-items: center; margin: 0; }
  footer input { min-width: 0; flex: 1; height: var(--control); border-radius: var(--radius-full); padding: 0 12px; font-size: var(--text-md); }
  .error { padding: 6px 12px; border-bottom: 1px solid var(--color-border); } .error p { margin: 0; font-size: var(--text-sm); color: var(--color-danger); max-height: 90px; overflow-x: hidden; overflow-y: auto; overflow-wrap: anywhere; }
  .empty { margin: auto; padding: 24px; }
  @media (max-width: 720px), (pointer: coarse) { .display-settings input { font-size: var(--text-md); } .picker button { min-height: var(--control); font-size: var(--text-md); } }
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) { footer .hint { display: none; } }
</style>
