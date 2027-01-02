import { BROWSER_PASSKEY_WAIT_MS, browserActionError, browserPasskeyRequestIdValid, browserCookiesError, browserPresetSize, browserProfileIdError, browserProfilesOf, BROWSER_PROFILES_MAX, DEFAULT_BROWSER_PROFILE, findBrowserProfile, PRIVATE_BROWSER_PROFILE, remoteBrowserInputError, remoteFrameOptionsError, remoteStreamOptionsError, BROWSER_STREAM_ROUTE, BrowserStreamClose, type RemoteStreamMessage, type AgentBrowserTab, type BrowserAction, type BrowserMadePasskey, type BrowserPasskeyRequest, type BrowserReply, type RemoteBrowserFrame, type RemoteBrowserSizing, type RpcParams, type ThreadId } from '@boite/contracts';
import { refusal } from './shared';
import { FAKE_SELECT, fakeBrowserScreen, type FakePage } from './browser-screen';
import type { FakeContext, FakeMethods } from './context';
import type { FrameSocket } from '../client';

type Methods = 'browser.command' | 'browser.importCookies' | 'browser.remoteFrame' | 'browser.remoteStream' | 'browser.remoteInput' | 'browser.remoteSelection' | 'browser.remoteStatus' | 'browser.remotePasskeyCancel' | 'browser.remoteWatch' | 'browser.hostAttach' | 'browser.hostDetach' | 'browser.hostReply';

/**
 * `selected`: the typed text is selected, by a double click or select-all, until the next click or key.
 * `sizing` and `fitted`: where the page's size comes from, and the size a viewer last fitted it to, as the core keeps them.
 * `passkey`: the passkey request the page waits on, refused by `expires` unless answered first.
 */
interface Tab extends FakePage { tabId: string; profile: string; history: string[]; historyIndex: number; at: number; selected?: boolean; sizing: RemoteBrowserSizing; fitted: { width: number; height: number } | null; passkey?: BrowserPasskeyRequest; expires?: ReturnType<typeof setTimeout> }
interface Browser { tabs: Tab[]; active: string | null; frames: (RemoteBrowserFrame & { taken: number; drawn: string })[]; requestedAt: number }

const VIEWPORT = { width: 1280, height: 800 };
/** A 1×1 PNG: what `screenshot` hands the agent here. */
const PIXEL_PNG = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z/C/HgAGgwJ/lK3Q6wAAAABJRU5ErkJggg==';
const TAB_ID = /^browser:[a-zA-Z0-9:-]{1,100}$/;

/** A script the agent runs that calls WebAuthn, as a sign-in or registration button would: `get` or `create`. */
const WEBAUTHN = /navigator\.credentials\.(get|create)\s*\(/;
const base64url = (bytes: ArrayBuffer | Uint8Array) => btoa(String.fromCharCode(...new Uint8Array(bytes))).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');

/** The fake page's title: its host and path, as a page with no `<title>` reads in a tab. */
function titleOf(url: string): string {
  try {
    const parsed = new URL(url);
    return `${parsed.host}${parsed.pathname === '/' ? '' : parsed.pathname}`;
  } catch { return url; }
}

/**
 * Mirrors the core's agent browser (packages/core/src/browser/) on a machine
 * with a Chromium-based browser: the conversation's agent opens and drives
 * headless tabs, and every client subscribed to the conversation watches them
 * through frames. Pages are drawn, not loaded: a frame shows the address, the
 * taps it took and the text typed into it.
 */
export function browserMethods(ctx: FakeContext): Pick<FakeMethods, Methods> {
  const browsers = new Map<ThreadId, Browser>();
  let seq = 0;
  const of = (threadId: ThreadId): Browser => {
    let browser = browsers.get(threadId);
    if (!browser) { browser = { tabs: [], active: null, frames: [], requestedAt: 0 }; browsers.set(threadId, browser); }
    return browser;
  };
  const profileName = (id: string) => id === DEFAULT_BROWSER_PROFILE ? 'Default' : id === PRIVATE_BROWSER_PROFILE ? 'Private'
    : browserProfilesOf(ctx.settings).profiles.find(profile => profile.id === id)?.name ?? id;
  const tabsOf = (browser: Browser | undefined): AgentBrowserTab[] => (browser?.tabs ?? []).map(tab => ({ tabId: tab.tabId, url: tab.url, title: tab.title, profile: tab.profile, profileName: profileName(tab.profile), active: tab.tabId === browser?.active, ...(tab.passkey ? { passkey: tab.passkey } : {}) }));
  const changed = (threadId: ThreadId, show = false) => {
    const browser = browsers.get(threadId);
    ctx.emitToThread(threadId, 'browser.remoteChanged', { threadId, live: (browser?.tabs.length ?? 0) > 0, tabs: tabsOf(browser), ...(show ? { show: true } : {}) });
  };
  const closeAll = (threadId: ThreadId) => {
    if (!browsers.get(threadId)?.tabs.length) { browsers.delete(threadId); return; }
    for (const tab of browsers.get(threadId)!.tabs) clearTimeout(tab.expires);
    browsers.delete(threadId);
    changed(threadId);
  };
  ctx.bus.observe('thread.updated', thread => { if (thread.archived) closeAll(thread.id); });
  ctx.bus.observe('thread.removed', ({ threadId }) => closeAll(threadId));

  const watching = (threadId: ThreadId) => {
    if (ctx.thread(threadId).archived || !ctx.bus.subscribed.has(threadId)) throw refusal('subscribe to the active conversation before watching its browser');
  };
  /** A page that moves retires the frames a viewer took of it: their taps would land elsewhere. */
  /** What the page shows, as `fakeBrowserScreen` draws it. */
  const drawnOf = (tab: Tab) => JSON.stringify([tab.url, tab.title, tab.width, tab.height, tab.taps, tab.text, tab.scrollY, tab.choice ?? null]);
  /**
   * The frames pushed to a viewer, as the core's stream sends them: the page
   * shown as JSON, then a JPEG whenever the page draws something new, one at a
   * time, the next once the viewer acknowledged the last.
   */
  const tickets = new Map<string, { threadId: ThreadId; tabId: string }>(), sockets = new Set<() => void>();
  ctx.browserFrames = {
    open(path) {
      const ticket = path.slice(BROWSER_STREAM_ROUTE.length + 1), entry = tickets.get(ticket);
      tickets.delete(ticket);
      let open = true, waiting = false, shown = '', current: Browser['frames'][number] | null = null;
      const stop = () => { open = false; clearInterval(timer); sockets.delete(stop); };
      const end = (code: number) => { if (!open) return; stop(); socket.onclose?.(code); };
      const step = () => {
        if (!open) return;
        if (!entry) { end(BrowserStreamClose.Refused); return; }
        const browser = browsers.get(entry.threadId), tab = browser?.tabs.find(one => one.tabId === entry.tabId);
        if (!browser || !tab) { end(BrowserStreamClose.TabGone); return; }
        // The page a stream shows stays good for input for as long as the stream lasts.
        if (current) current.taken = Date.now();
        const drawn = drawnOf(tab);
        const paged = !current || !browser.frames.includes(current) || current.width !== tab.width || current.height !== tab.height || current.url !== tab.url || current.title !== tab.title || current.sizing !== tab.sizing;
        if (waiting || (!paged && drawn === shown)) return;
        if (paged) {
          const page = { id: crypto.randomUUID(), tabId: tab.tabId, title: tab.title, width: tab.width, height: tab.height, at: Date.now(), url: tab.url, sizing: tab.sizing };
          current = { ...page, base64: '', taken: Date.now(), drawn };
          browser.frames = [...browser.frames.filter(one => Date.now() - one.taken < 5000).slice(-7), current];
          socket.onmessage?.(JSON.stringify({ type: 'page', page } satisfies RemoteStreamMessage));
        }
        shown = drawn; waiting = true;
        const text = atob(fakeBrowserScreen(tab)), bytes = new Uint8Array(text.length);
        for (let index = 0; index < text.length; index++) bytes[index] = text.charCodeAt(index);
        socket.onmessage?.(bytes.buffer);
      };
      const socket: FrameSocket = {
        onmessage: null, onclose: null,
        send: (text) => { try { if ((JSON.parse(text) as { type?: string }).type === 'ack') waiting = false; } catch { /* not a reply */ } },
        close: stop,
      };
      const timer = setInterval(step, 50);
      sockets.add(stop);
      queueMicrotask(step);
      return socket;
    },
    close() { for (const stop of [...sockets]) stop(); },
  };
  /** A page that leaves, or a tab that closes, drops the request it waited on, as the core's does. */
  const unasked = (tab: Tab) => { clearTimeout(tab.expires); delete tab.passkey; delete tab.expires; };
  const asked = (threadId: ThreadId, tab: Tab, kind: 'get' | 'create') => {
    if (tab.passkey) return;
    const { origin, hostname } = new URL(tab.url);
    tab.passkey = { id: `pk-${crypto.randomUUID().replace(/-/g, '').slice(0, 12)}`, tabId: tab.tabId, kind, rpId: hostname, origin, since: Date.now(), until: Date.now() + BROWSER_PASSKEY_WAIT_MS, ...(kind === 'create' ? { rpName: hostname, user: { name: 'sam@example.com', displayName: 'Sam Example' } } : { allowed: [] }) };
    tab.expires = setTimeout(() => { unasked(tab); changed(threadId); }, BROWSER_PASSKEY_WAIT_MS);
    // As the core: the request updates the panel without opening the page's view.
    changed(threadId);
  };
  /** The core's `passkey` actions, on the demo's requests: a sign-in takes any passkey of the site, a registration makes a real key pair. */
  const passkey = async (threadId: ThreadId, browser: Browser | undefined, action: BrowserAction & { kind: 'passkey' }): Promise<BrowserReply> => {
    const tabs = browser?.tabs ?? [];
    if (action.decision === 'status') return { value: { requests: tabs.flatMap(tab => tab.passkey ? [tab.passkey] : []) } };
    const { requestId } = action;
    if (!browserPasskeyRequestIdValid(requestId)) throw refusal('requestId must come from browser passkey status');
    const tab = tabs.find(one => one.passkey?.id === requestId), request = tab?.passkey;
    if (!tab || !request) throw refusal(`no passkey request ${requestId} waits in this conversation; browser passkey status lists those that do`);
    if (action.decision !== 'cancel' && (action.decision === 'use') !== (request.kind === 'get')) throw refusal(`passkey request ${requestId} ${request.kind === 'get' ? 'signs in: answer it with use or cancel' : 'makes a passkey: answer it with create or cancel'}`);
    // As the core chooses: one of the site, named by the sign-in or, when it names none, with its account's userHandle.
    const allowed = new Set(request.allowed ?? []);
    const chosen = action.decision === 'use' ? action.passkeys?.find(one => one.rpId.toLowerCase() === request.rpId && (allowed.size ? allowed.has(one.credentialId) : !!one.userHandle)) : undefined;
    const need = allowed.size ? `with one of the ${allowed.size} credential ids it names` : 'with the userHandle a sign-in that names no credential needs';
    if (action.decision === 'use' && !chosen) throw refusal(`none of the ${action.passkeys?.length ?? 0} passkeys given is for ${request.rpId} ${need}; the request still waits`);
    unasked(tab); changed(threadId);
    if (action.decision === 'cancel') return { tabId: tab.tabId, value: { ok: true, cancelled: true } };
    if (chosen) return { tabId: tab.tabId, value: { ok: true, credentialId: chosen.credentialId, rpId: request.rpId } };
    const pair = await crypto.subtle.generateKey({ name: 'ECDSA', namedCurve: 'P-256' }, true, ['sign', 'verify']);
    const made: BrowserMadePasskey = { credentialId: base64url(crypto.getRandomValues(new Uint8Array(16))), rpId: request.rpId, privateKey: base64url(await crypto.subtle.exportKey('pkcs8', pair.privateKey)), userHandle: base64url(crypto.getRandomValues(new Uint8Array(16))), signCount: 0, discoverable: true, ...(request.rpName ? { rpName: request.rpName } : {}), ...(request.user ? { userName: request.user.name, userDisplayName: request.user.displayName } : {}) };
    return { tabId: tab.tabId, value: { ok: true, passkey: made } };
  };
  const moved = (browser: Browser, tab: Tab) => { browser.frames = browser.frames.filter(frame => frame.tabId !== tab.tabId); tab.at = Date.now(); };
  /** As setViewport in the core: null is the browser window's size, and a viewer's fit is where the agent's reset gives the page back. */
  const sized = (browser: Browser, tab: Tab, size: { width: number; height: number } | null, sizing: RemoteBrowserSizing) => {
    Object.assign(tab, size ?? VIEWPORT, { sizing });
    if (sizing === 'fit') tab.fitted = size;
    moved(browser, tab);
  };
  const givenBack = (browser: Browser, tab: Tab) => sized(browser, tab, tab.fitted, 'free');
  const go = (browser: Browser, tab: Tab, url: string) => {
    // The position is kept, not searched for: a page visited twice appears twice.
    tab.history = [...tab.history.slice(0, tab.historyIndex + 1), url];
    tab.historyIndex = tab.history.length - 1;
    tab.url = url; tab.title = titleOf(url); tab.taps = 0; tab.text = ''; tab.scrollY = 0;
    unasked(tab); moved(browser, tab);
  };
  /** A step through the tab's history, as the back and forward buttons take it. */
  const step = (browser: Browser, tab: Tab, threadId: ThreadId, direction: 'back' | 'forward') => {
    const at = tab.historyIndex + (direction === 'back' ? -1 : 1);
    const url = tab.history[at];
    if (url) { unasked(tab); tab.historyIndex = at; tab.url = url; tab.title = titleOf(url); tab.taps = 0; tab.text = ''; tab.scrollY = 0; moved(browser, tab); changed(threadId); }
  };

  const command = async (params: RpcParams<'browser.command'>): Promise<BrowserReply> => {
    const { threadId, action } = params;
    if (ctx.thread(threadId).archived) throw refusal('browser.command needs an active conversation');
    const problem = browserActionError(action);
    if (problem) throw refusal(problem);
    if (params.tabId !== undefined && (typeof params.tabId !== 'string' || !TAB_ID.test(params.tabId))) throw refusal('browser tabId must come from browser status or open');
    const browser = browsers.get(threadId);
    if (action.kind === 'status') return { value: { available: true, tabs: tabsOf(browser) } };
    if (action.kind === 'passkey') return passkey(threadId, browser, action);
    // The demo browser downloads nothing.
    if (action.kind === 'downloads') return { value: { downloads: [] } };
    if (action.kind.startsWith('download-')) throw refusal(`no download ${(action as { downloadId: string }).downloadId} in this conversation; browser downloads lists them`);
    // Nor does it keep a recipe: no script of the demo is worth running again.
    if (action.kind === 'recipes') return { value: { recipes: [] } };
    if (action.kind === 'recipe-save') throw refusal('the demo browser keeps no recipe');
    if (action.kind.startsWith('recipe-')) throw refusal(`no recipe ${(action as { name: string }).name} on this machine; browser recipe list shows them`);
    if (action.kind === 'profiles') {
      const { profiles, defaultId } = browserProfilesOf(ctx.settings);
      return { value: { default: defaultId, profiles: [{ id: DEFAULT_BROWSER_PROFILE, name: 'Default', kept: true }, ...profiles.map(profile => ({ id: profile.id, name: profile.name, kept: true })), { id: PRIVATE_BROWSER_PROFILE, name: 'Private', kept: false }] } };
    }
    if (action.kind === 'profile-add') {
      // As the core adds one: a listed name answers that profile.
      const { profiles } = browserProfilesOf(ctx.settings);
      const name = action.name.trim();
      const known = profiles.find(profile => profile.name.toLowerCase() === name.toLowerCase());
      if (known) return { value: { ...known, created: false } };
      if (findBrowserProfile(profiles, name) !== null) throw refusal(`a browser profile already uses ${name} as its id; pick another name`);
      if (profiles.length >= BROWSER_PROFILES_MAX) throw refusal(`this machine already has ${BROWSER_PROFILES_MAX} browser profiles; the owner removes one in Settings`);
      const profile = { id: `p-${crypto.randomUUID().replace(/-/g, '').slice(0, 12)}`, name };
      ctx.settings = { ...ctx.settings, browserProfiles: [...profiles, profile] };
      ctx.emit('settings.updated', ctx.settingsInForce());
      return { value: { ...profile, created: true } };
    }
    const current = browser?.tabs.find(one => one.tabId === (params.tabId ?? browser.active));
    if (action.kind === 'open' && params.tabId !== undefined) {
      // As the core: a named tab is the one that moves, or nothing does.
      if (!current) throw refusal(`no browser tab ${params.tabId} in this conversation; browser status lists them`);
      if (!action.reuse) throw refusal('a new browser tab has no name yet: leave out --tab');
      const wanted = action.profile === undefined ? current.profile : findBrowserProfile(browserProfilesOf(ctx.settings).profiles, action.profile);
      if (wanted === null) throw refusal(`no browser profile is named ${action.profile}; browser profiles lists them`);
      if (wanted !== current.profile) throw refusal(`browser tab ${current.tabId} is in profile ${current.profile}, not ${wanted}`);
    }
    if (action.kind === 'open' && action.reuse && (action.profile === undefined || params.tabId !== undefined) && browser && current) {
      // agent-browser's `open` drives the current tab, as the core's does.
      go(browser, current, action.url); browser.active = current.tabId; changed(threadId);
      return { tabId: current.tabId, url: current.url, title: current.title, profile: current.profile, value: { ok: true, navigated: true, url: current.url, title: current.title } };
    }
    if (action.kind === 'open') {
      // As the core resolves it: the machine's default without a name, else an id or a name in any case.
      const known = browserProfilesOf(ctx.settings);
      const profile = action.profile === undefined ? known.defaultId : findBrowserProfile(known.profiles, action.profile);
      if (profile === null) throw refusal(`no browser profile is named ${action.profile}; browser profiles lists them`);
      const target = of(threadId);
      const tab: Tab = { tabId: `browser:${++seq}-${crypto.randomUUID().slice(0, 8)}`, profile, url: action.url, title: titleOf(action.url), ...VIEWPORT, sizing: 'free', fitted: null, taps: 0, text: '', scrollY: 0, history: [action.url], historyIndex: 0, at: Date.now() };
      target.tabs.push(tab); target.active = tab.tabId;
      changed(threadId);
      return { tabId: tab.tabId, url: tab.url, title: tab.title, profile };
    }
    const tab = browser?.tabs.find(one => one.tabId === (params.tabId ?? browser.active));
    if (!browser || !tab) throw refusal('no browser tab in this conversation; use browser open, or pass a tabId from browser status');
    const reply = (value: unknown = { ok: true }): BrowserReply => ({ tabId: tab.tabId, value });
    switch (action.kind) {
      case 'show':
        browser.active = tab.tabId;
        changed(threadId, true);
        return reply();
      case 'profile-switch': {
        const profile = findBrowserProfile(browserProfilesOf(ctx.settings).profiles, action.profile);
        if (profile === null) throw refusal(`no browser profile is named ${action.profile}; browser profiles lists them`);
        if (profile !== tab.profile) {
          Object.assign(tab, { profile, taps: 0, text: '', scrollY: 0, selected: false, history: [tab.url], historyIndex: 0 });
          delete tab.choice;
          moved(browser, tab);
          changed(threadId);
        }
        return { ...reply(), profile, url: tab.url, title: tab.title };
      }
      case 'close': {
        browser.tabs = browser.tabs.filter(one => one !== tab); unasked(tab); moved(browser, tab);
        if (browser.active === tab.tabId) browser.active = browser.tabs.at(-1)?.tabId ?? null;
        if (browser.tabs.length === 0) browsers.delete(threadId);
        changed(threadId);
        return reply({ closed: true });
      }
      case 'navigate': go(browser, tab, action.url); browser.active = tab.tabId; changed(threadId); return { tabId: tab.tabId, url: tab.url, title: tab.title };
      // The core's snapshot format, agent-browser's: one line per node, refs on what can be acted on.
      case 'snapshot': return { tabId: tab.tabId, url: tab.url, title: tab.title, value: { url: tab.url, title: tab.title, refs: 3, text: [`- heading ${JSON.stringify(tab.title)} [ref=e1] [level=1]`, `- text: Taps: ${tab.taps}`, `- textbox [ref=e2]: ${JSON.stringify(tab.text)}`, `- combobox [ref=e3]: ${JSON.stringify(tab.choice ?? FAKE_SELECT.options[0]!.label)}`].join('\n') } };
      case 'activate': browser.active = tab.tabId; changed(threadId); return { tabId: tab.tabId, url: tab.url, title: tab.title, value: { ok: true } };
      case 'screenshot': return { tabId: tab.tabId, screenshot: { mime: 'image/png', base64: PIXEL_PNG } };
      // As in the core: each left click is a tap, a double click two; the right and middle buttons click nothing,
      // and back and forward move through history.
      case 'click': {
        const button = action.button ?? 'left';
        if (button === 'left') tab.taps += action.count ?? 1;
        else if (button === 'back' || button === 'forward') step(browser, tab, threadId, button);
        return reply();
      }
      case 'fill': tab.text = action.text; return reply();
      case 'type': tab.text += action.text; return reply();
      case 'press': if (action.key === 'Backspace') tab.text = tab.text.slice(0, -1); return reply();
      case 'scroll': tab.scrollY = Math.max(0, action.y); return reply();
      case 'evaluate': { const call = WEBAUTHN.exec(action.expression); if (call) asked(threadId, tab, call[1] as 'get' | 'create'); return reply(null); }
      case 'resize': sized(browser, tab, { width: action.width, height: action.height }, 'pinned'); return reply();
      case 'reset-viewport': givenBack(browser, tab); return reply();
      case 'preset': { const size = browserPresetSize(action.preset, action.orientation); sized(browser, tab, size, 'pinned'); return reply(size); }
      case 'diagnostics': return reply({ entries: [], dropped: 0, history: [] });
      // Its pages are drawn, not loaded: they make no call to capture.
      case 'network': return reply({ capturing: true, started: false, calls: [] });
      case 'network-detail': throw refusal(`no call ${action.callId} in this tab's capture; browser network lists them`);
      case 'network-stop': return reply({ capturing: false });
      case 'appearance': return reply();
      default: throw refusal(`${action.kind} is not available in the demo browser`);
    }
  };

  return {
    'browser.command': command,
    // The demo core has no desktop app on its machine to host tabs: they stay its own, shown as frames.
    'browser.hostAttach': async () => { throw refusal('only the desktop app on this machine, signed in as the owner, can host the agent browser'); },
    'browser.hostDetach': async () => ({ ok: true as const }),
    'browser.hostReply': async () => { throw refusal('this connection does not host the agent browser: call browser.hostAttach first'); },
    // The profile is made here as the core makes it; the cookies themselves are counted, not kept: fake pages have no sign-in.
    'browser.importCookies': async ({ profile, cookies }) => {
      const problem = browserCookiesError(cookies);
      if (problem) throw refusal(problem);
      if (profile.id === PRIVATE_BROWSER_PROFILE) throw refusal('a private tab keeps nothing: copy sign-ins into a named profile or the default one');
      if (profile.id !== DEFAULT_BROWSER_PROFILE) {
        const idProblem = browserProfileIdError(profile.id);
        if (idProblem) throw refusal(idProblem);
        const { profiles } = browserProfilesOf(ctx.settings);
        if (!profiles.some(known => known.id === profile.id)) {
          const wanted = profile.name?.trim() || profile.id, taken = new Set(profiles.map(known => known.name.toLowerCase()));
          let name = wanted;
          for (let n = 2; taken.has(name.toLowerCase()); n++) name = `${wanted} ${n}`;
          ctx.settings = { ...ctx.settings, browserProfiles: [...profiles, { id: profile.id, name }] };
          ctx.emit('settings.updated', ctx.settingsInForce());
        }
      }
      return { imported: cookies.length, profile: profile.id };
    },
    'browser.remoteStatus': async ({ threadId }) => {
      watching(threadId);
      const tabs = tabsOf(browsers.get(threadId));
      return { live: tabs.length > 0, tabs, available: true };
    },
    'browser.remotePasskeyCancel': async ({ threadId, requestId }) => {
      watching(threadId);
      await passkey(threadId, browsers.get(threadId), { kind: 'passkey', decision: 'cancel', requestId });
      return { ok: true };
    },
    'browser.remoteWatch': async ({ threadId, tabId }) => {
      watching(threadId);
      if (!browsers.get(threadId)?.tabs.some(one => one.tabId === tabId)) throw refusal('that browser tab is closed');
      return { ok: true };
    },
    'browser.remoteFrame': async ({ threadId, tabId, maxWidth, quality, after }) => {
      watching(threadId);
      const options = { ...(maxWidth === undefined ? {} : { maxWidth }), ...(quality === undefined ? {} : { quality }), ...(after === undefined ? {} : { after }) };
      const problem = remoteFrameOptionsError(options);
      if (problem) throw refusal(problem);
      const browser = browsers.get(threadId);
      const tab = browser?.tabs.find(one => one.tabId === (tabId ?? browser.active));
      if (!browser || !tab) throw refusal(tabId ? 'that browser tab is closed' : 'the agent has no browser tab open in this conversation');
      if (Date.now() - browser.requestedAt < 220) throw refusal('wait before requesting another browser frame');
      browser.requestedAt = Date.now();
      const drawn = drawnOf(tab);
      // The page drew nothing new since the frame the viewer shows: it keeps it, still valid for input. The core waits a second first.
      const held = after === undefined ? undefined : browser.frames.find(one => one.id === after && one.tabId === tab.tabId && Date.now() - one.taken < 5000);
      if (held && held.drawn === drawn) { held.taken = Date.now(); return { unchanged: true, id: held.id, tabId: tab.tabId, at: Date.now(), waitedMs: 0 }; }
      const frame: RemoteBrowserFrame = { id: crypto.randomUUID(), tabId: tab.tabId, title: tab.title, width: tab.width, height: tab.height, base64: fakeBrowserScreen(tab), at: Date.now(), url: tab.url, sizing: tab.sizing };
      browser.frames = [...browser.frames.filter(one => Date.now() - one.taken < 5000).slice(-7), { ...frame, base64: '', taken: Date.now(), drawn }];
      return frame;
    },
    // The demo core hosts no tab in a desktop app, so it never answers `pull`.
    'browser.remoteStream': async ({ threadId, tabId, maxWidth, quality }) => {
      watching(threadId);
      const problem = remoteStreamOptionsError({ ...(maxWidth === undefined ? {} : { maxWidth }), ...(quality === undefined ? {} : { quality }) });
      if (problem) throw refusal(problem);
      const browser = browsers.get(threadId);
      const tab = browser?.tabs.find(one => one.tabId === (tabId ?? browser.active));
      if (!browser || !tab) throw refusal(tabId ? 'that browser tab is closed' : 'the agent has no browser tab open in this conversation');
      const ticket = crypto.randomUUID().replaceAll('-', '');
      tickets.set(ticket, { threadId, tabId: tab.tabId });
      return { path: `${BROWSER_STREAM_ROUTE}/${ticket}` };
    },
    'browser.remoteInput': async ({ threadId, frameId, input }) => {
      watching(threadId);
      const problem = remoteBrowserInputError(input);
      if (problem) throw refusal(problem);
      const browser = browsers.get(threadId);
      const frame = browser?.frames.find(one => one.id === frameId && Date.now() - one.taken < 5000);
      const tab = frame && browser?.tabs.find(one => one.tabId === frame.tabId);
      if (!browser || !frame || !tab) throw refusal('the page changed; refresh the live browser before interacting');
      if ((input.kind === 'tap' || input.kind === 'drag' || input.kind === 'choose' || input.kind === 'pointer') && (input.width !== frame.width || input.height !== frame.height)) throw refusal('the browser viewport changed; refresh before tapping');
      // As the core: a plain tap on the page's list answers its options instead of clicking.
      const onSelect = (x: number, y: number) => {
        const px = x * tab.width, py = y * tab.height + tab.scrollY;
        return px >= FAKE_SELECT.x && px <= FAKE_SELECT.x + FAKE_SELECT.width && py >= FAKE_SELECT.y && py <= FAKE_SELECT.y + FAKE_SELECT.height;
      };
      if (input.kind === 'tap' && (input.count ?? 1) === 1 && !input.shift && onSelect(input.x, input.y)) {
        const rect = { x: FAKE_SELECT.x / tab.width, y: (FAKE_SELECT.y - tab.scrollY) / tab.height, width: FAKE_SELECT.width / tab.width, height: FAKE_SELECT.height / tab.height };
        return { ok: true, picker: { selected: Math.max(0, FAKE_SELECT.options.findIndex(option => option.label === tab.choice)), options: FAKE_SELECT.options, rect } };
      }
      if (input.kind === 'choose') {
        const option = FAKE_SELECT.options[input.index];
        if (!onSelect(input.x, input.y) || !option || 'disabled' in option || option.label !== input.label) throw refusal('that option cannot be chosen: the list changed or the option is disabled');
        tab.choice = option.label;
        return { ok: true };
      }
      const type = (text: string) => { tab.text = (tab.selected ? '' : tab.text) + text; tab.selected = false; };
      switch (input.kind) {
        case 'tap': tab.taps++; tab.selected = (input.count ?? 1) > 1 || input.shift === true; break;
        case 'drag': tab.selected = true; break;
        // A mouse held across the page selects what it went over, as in a browser.
        case 'pointer': if (input.action === 'up') tab.selected = true; break;
        case 'select-all': tab.selected = true; break;
        case 'text': type(input.text); break;
        case 'press':
          for (const key of input.keys) {
            if (key === 'Backspace' || key === 'Delete') { tab.text = tab.selected ? '' : tab.text.slice(0, -1); tab.selected = false; }
            else if (key === 'Space') type(' ');
            else if ([...key].length === 1) type(key);
          }
          break;
        case 'key': if (input.key === 'Backspace') tab.text = tab.text.slice(0, -1); break;
        case 'scroll': tab.scrollY = Math.max(0, tab.scrollY + input.y); break;
        case 'viewport': if (!input.follow || tab.sizing !== 'pinned') sized(browser, tab, { width: input.width, height: input.height }, input.fit ? 'fit' : 'pinned'); break;
        case 'reset-viewport': sized(browser, tab, null, 'pinned'); break;
        case 'navigate': go(browser, tab, input.url); changed(threadId); break;
        case 'history': step(browser, tab, threadId, input.direction); break;
        case 'reload': moved(browser, tab); break;
      }
      return { ok: true };
    },
    'browser.remoteSelection': async ({ threadId, frameId }) => {
      watching(threadId);
      const browser = browsers.get(threadId);
      const frame = browser?.frames.find(one => one.id === frameId && Date.now() - one.taken < 5000);
      const tab = frame && browser?.tabs.find(one => one.tabId === frame.tabId);
      if (!frame || !tab) throw refusal('refresh the live browser before copying');
      return { text: tab.selected ? tab.text : '', truncated: false };
    },
  };
}
