/*
 * The PWA's service worker. Plain JavaScript, copied to `dist/sw.js` with one
 * change: the build appends its own id to CACHE (`src/lib/worker-stamp.ts`).
 * Nothing else here is bundled or transpiled.
 *
 * What it buys a phone that opened the pairing link once: the app shell paints
 * on the next open before the core has answered, and Vite's hashed files are
 * read from disk instead of the wire. What it must never touch: the RPC socket,
 * which is the only thing that carries live state.
 *
 * Every build is then a new worker, and `activate` deletes the older Boite
 * caches when it takes over, but for the last one: after an update a phone opens
 * on the shell it had, and that page still asks for its own hashed files, which
 * the core no longer has. Other apps are left alone. Bump the version whenever the strategy below
 * changes, so a dev server's unstamped worker moves on too.
 */
const CACHE = 'boite-ui-v9';
const SHELL = '/';
/** The Rust window, a page of its own: its answer never takes the place of the app shell. */
const WINDOW = '/window.html';
const MANIFEST = '/manifest.webmanifest';
const WORKER = '/sw.js';
const RPC_PATH = '/rpc';
const ASSETS_PREFIX = '/assets/';
/** How long a navigation waits on the core before the cached shell is served instead. */
const SHELL_PATIENCE_MS = 100;
/** Notification words in the user's language, written by the page; outside the `boite-ui-` caches `activate` deletes. */
const WORDS_CACHE = 'boite-notify';
const WORDS_PATH = '/notification-words';
/** Which page asked to be woken, when that is the Rust window: a press opens that one. */
const HOME_PATH = '/home';
/** The language the page last spoke, in the same cache: the next install stores that catalogue. */
const LOCALE_PATH = '/locale';

self.addEventListener('install', (event) => {
  event.waitUntil(
    (async () => {
      const cache = await caches.open(CACHE);
      // The manifest is precached so a host that does not serve it fails the
      // install loudly; it is still read from the network on every load, below.
      const shell = await fetch(SHELL, { cache: 'reload' });
      if (!shell.ok) throw new Error('the app shell could not be cached');
      const html = await shell.clone().text();
      // What the document itself loads (a `src` or `href`) and the one
      // catalogue this device speaks, so the app can mount offline.
      const assets = new Set([...html.matchAll(/(?:src|href)="\.?(\/assets\/[^"]+)"/g)].map((found) => found[1]));
      const catalogue = await catalogueFor(html);
      if (catalogue) assets.add(catalogue);
      await cache.addAll([...assets, MANIFEST, '/icons/icon-192.png', '/fonts/Inter-latin.woff2', '/fonts/GeistMono-latin.woff2']);
      await cache.put(SHELL, shell);
      await self.skipWaiting();
    })(),
  );
});

function conversationAssets(html) {
  const paths = /<meta name="boite-offline-conversations" content="([^"]*)"/.exec(html)?.[1] ?? '';
  return paths.split(' ').filter(path => path.startsWith('./assets/')).map(path => path.slice(1));
}

let warmingConversations;
self.addEventListener('message', (event) => {
  if (event.data?.type !== 'boite.cache-conversations') return;
  // Only the build's own assets are eligible. The page sends this after the
  // core accepts its connection, even if the worker was still installing then.
  warmingConversations ??= (async () => {
    const cache = await caches.open(CACHE);
    const shell = await cache.match(SHELL);
    if (!shell) return;
    const assets = conversationAssets(await shell.text());
    const existing = await Promise.all(assets.map(path => cache.match(path)));
    const missing = assets.filter((_, index) => !existing[index]);
    if (missing.length) await cache.addAll(missing);
  })().catch(() => undefined).finally(() => { warmingConversations = undefined; });
  event.waitUntil(warmingConversations);
});

/**
 * The catalogue of the language the page last spoke (`storeWorkerLocale` in
 * `src/lib/notify.ts`), else the first device language the build has, else
 * English, read from the locale map index.html inlines (`var c={...}`). The
 * other catalogues stay on the wire until someone switches to one.
 */
async function catalogueFor(html) {
  const found = /var c=(\{[^}]*\})/.exec(html);
  if (!found) return undefined;
  let map;
  try {
    map = JSON.parse(found[1]);
  } catch {
    return undefined;
  }
  const chunk = (code) => (typeof map[code] === 'string' && map[code].startsWith('./assets/') ? map[code].slice(1) : undefined);
  const stored = await (await caches.open(WORDS_CACHE)).match(LOCALE_PATH);
  if (stored) {
    const path = chunk((await stored.text()).trim());
    if (path) return path;
  }
  const languages = self.navigator.languages ?? [self.navigator.language];
  for (const language of languages) {
    const path = typeof language === 'string' ? chunk(language.toLowerCase().split('-')[0]) : undefined;
    if (path) return path;
  }
  return chunk('en');
}

self.addEventListener('activate', (event) => {
  event.waitUntil(
    (async () => {
      // In the order they were made: the last is the build that the open pages are from.
      const older = (await caches.keys()).filter((name) => name.startsWith('boite-ui-') && name !== CACHE);
      await Promise.all(older.slice(0, -1).map((name) => caches.delete(name)));
      await self.clients.claim();
    })(),
  );
});

self.addEventListener('fetch', (event) => {
  const request = event.request;
  if (request.method !== 'GET') return;

  const url = new URL(request.url);
  if (url.origin !== self.location.origin) return;

  // The RPC is a WebSocket upgrade: answering it from a cache would hand the UI
  // a dead socket. The header check covers any other upgrade the core grows.
  if (url.pathname === RPC_PATH) return;
  if (request.headers.get('upgrade') === 'websocket') return;

  // These two decide what the next load caches, so a stale copy would pin the
  // worker and the manifest forever.
  if (url.pathname === WORKER || url.pathname === MANIFEST) return;

  if (request.mode === 'navigate') {
    event.respondWith(shellFromNetworkFirst(event));
    return;
  }

  if (url.pathname.startsWith(ASSETS_PREFIX) || url.pathname.startsWith('/fonts/') || url.pathname.startsWith('/icons/')) {
    event.respondWith(assetFromCacheFirst(event));
  }
});

/**
 * A navigation goes to the core first, because the shell it serves is the one
 * that matches the core's version. The cached shell is what a phone gets when
 * the core is asleep or off the network, and also when the network is there
 * but slow: past SHELL_PATIENCE_MS the cached shell is served and the answer,
 * when it lands, is kept for the next open.
 */
async function shellFromNetworkFirst(event) {
  const shell = new URL(event.request.url).pathname === WINDOW ? WINDOW : SHELL;
  const cache = await caches.open(CACHE);
  // The request carries the pairing query, the precached entry does not, so
  // the shell is matched by its own path rather than by this request.
  const cached = await cache.match(shell);
  const response = fetch(event.request).then((answer) => {
    // A full disk must not cost the navigation its answer: the write is on its own.
    // The Rust window puts its own page there, once all that it names is there too.
    if (answer.ok && shell !== WINDOW) event.waitUntil(cache.put(shell, answer.clone()).catch(() => undefined));
    return answer;
  });
  // Nothing to fall back on: the core's own answer, a 5xx included, beats a
  // network error page.
  if (!cached) return response;
  const fromNetwork = response.then((answer) => {
    if (answer.status >= 500) throw new Error('core unavailable');
    return answer;
  });
  // Keeps the worker alive until the late answer is stored.
  event.waitUntil(fromNetwork.catch(() => undefined));
  let timer;
  const patience = new Promise((resolve) => { timer = setTimeout(() => resolve(cached), SHELL_PATIENCE_MS); });
  try {
    return await Promise.race([fromNetwork, patience]);
  } catch {
    return cached;
  } finally {
    clearTimeout(timer);
  }
}

self.addEventListener('push', (event) => {
  event.waitUntil((async () => {
    let payload = {};
    try { payload = event.data?.json() ?? {}; } catch { /* Show a generic notification for an empty push. */ }
    const threadId = typeof payload.threadId === 'string' ? payload.threadId : null;
    // Sent by another machine of the group through this one: the thread is on that machine.
    const core = typeof payload.core === 'string' && /^[0-9a-f]{64}$/.test(payload.core) ? payload.core : null;
    const request = typeof payload.tag === 'string' && payload.kind && /^(?:[a-f0-9]{16}:)?request-(.+)$/.exec(payload.tag);
    const word = typeof payload.label === 'string' ? fillWord(await notificationWord(payload.label), payload.values) : null;
    const body = word || (typeof payload.body === 'string' ? payload.body : '');
    await self.registration.showNotification(typeof payload.title === 'string' ? payload.title : 'Boite', {
      body,
      icon: '/icons/icon-192.png', badge: '/icons/icon-192.png',
      tag: request ? JSON.stringify(['request', core ?? '', request[1]]) : threadId ? (core ? `thread-${core}-${threadId}` : `thread-${threadId}`) : typeof payload.tag === 'string' ? payload.tag : 'boite-update',
      // A limit alert belongs to no thread: its tap opens Limits on the machine that sent it.
      data: payload.kind === 'limits' ? (core ? { limits: true, core } : { limits: true }) : core ? { threadId, core } : { threadId }
    });
    // The icon's count of threads waiting for the user, as the core counted it when it sent this.
    await setBadge(payload.badge);
    if (core !== null) {
      const clients = await self.clients.matchAll({ type: 'window' });
      for (const client of clients) client.postMessage({ type: 'boite.member-seen', core });
    }
  })());
});

/**
 * The core's generic bodies are English; `label` names one, and the page left
 * the words for it in the language the app speaks (`storeNotificationWords`).
 * Null sends the push back to the core's own body.
 */
async function notificationWord(label) {
  try {
    const stored = await (await caches.open(WORDS_CACHE)).match(WORDS_PATH);
    const words = stored ? await stored.json() : null;
    return typeof words?.[label] === 'string' && words[label] ? words[label] : null;
  } catch {
    return null;
  }
}

/** The page's words with the push's `values` in their `{name}` places; null when one is missing, so the core's body shows. */
function fillWord(word, values) {
  if (!word) return null;
  let missing = false;
  const filled = word.replace(/\{(\w+)\}/g, (_, name) => {
    const value = values && typeof values === 'object' ? values[name] : undefined;
    if (typeof value === 'string') return value;
    missing = true;
    return '';
  });
  return missing ? null : filled;
}

/** Set the app badge where the platform has one (iOS 16.4+ home-screen apps, desktop Chromium); a failure costs nothing. */
async function setBadge(count) {
  const nav = self.navigator;
  if (!nav || typeof count !== 'number' || !Number.isFinite(count) || count < 0) return;
  try {
    if (count === 0) await nav.clearAppBadge?.();
    else await nav.setAppBadge?.(Math.floor(count));
  } catch { /* No badge permission: the notification itself still shows. */ }
}

self.addEventListener('notificationclick', (event) => {
  event.notification.close();
  const threadId = event.notification.data?.threadId;
  // Read as the push handler wrote it: a machine id, or nothing.
  const core = /^[0-9a-f]{64}$/.test(String(event.notification.data?.core ?? '')) ? event.notification.data.core : null;
  // A page's notice about a machine with no group id: the open window finds the thread by its own key for it.
  const key = typeof event.notification.data?.key === 'string' && event.notification.data.key.length <= 600 ? event.notification.data.key : null;
  const url = new URL(SHELL, self.location.origin);
  if (event.notification.data?.limits === true) {
    url.searchParams.set('limits', '1');
    if (typeof core === 'string') url.searchParams.set('member', core);
    event.waitUntil(openOrTell(url, { type: 'boite.open-limits', ...(typeof core === 'string' ? { core } : {}) }));
    return;
  }
  if (typeof threadId === 'string') url.searchParams.set('thread', threadId);
  if (typeof threadId === 'string' && typeof core === 'string') url.searchParams.set('member', core);
  // Opened with no window, or one refusing focus: the boot reads the machine from the key (`takeNotificationTarget`).
  else if (typeof threadId === 'string' && key !== null) url.searchParams.set('key', key);
  event.waitUntil((async () => {
    const windows = await self.clients.matchAll({ type: 'window', includeUncontrolled: true });
    const existing = windows.find(client => new URL(client.url).origin === url.origin);
    if (existing) {
      existing.postMessage({ type: 'boite.open-thread', threadId: typeof threadId === 'string' ? threadId : null, ...(typeof core === 'string' ? { core } : key !== null ? { key } : {}) });
      // iOS can refuse to focus a suspended home-screen app; opening the URL then reaches the thread.
      try { await existing.focus(); } catch { await self.clients.openWindow(url.href); }
    } else await self.clients.openWindow(await atHome(url));
  })());
});

/** The address on the page that asked to be woken, which is the app unless the Rust window did. */
async function atHome(url) {
  try {
    const home = await (await caches.open(WORDS_CACHE)).match(HOME_PATH);
    if (home && (await home.text()) === WINDOW) url.pathname = WINDOW;
  } catch { /* Storage unavailable: the app opens. */ }
  return url.href;
}

/** Hands an open window of this origin the message, else opens the address, which says the same at boot. */
async function openOrTell(url, message) {
  const windows = await self.clients.matchAll({ type: 'window', includeUncontrolled: true });
  const existing = windows.find(client => new URL(client.url).origin === url.origin);
  if (!existing) { await self.clients.openWindow(await atHome(url)); return; }
  existing.postMessage(message);
  try { await existing.focus(); } catch { await self.clients.openWindow(await atHome(url)); }
}

/**
 * A file under `/assets/` carries its content hash in its name, so the copy in
 * the cache is the file. A new build asks for new names and stores those, and a
 * page of the build before finds its own in the cache that build left.
 */
async function assetFromCacheFirst(event) {
  const { request } = event;
  let cache = null;
  try {
    cache = await caches.open(CACHE);
    const cached = (await cache.match(request)) ?? (new URL(request.url).pathname.startsWith(ASSETS_PREFIX) ? await caches.match(request) : undefined);
    if (cached) return cached;
  } catch { /* Storage unavailable: fall through to network. */ }

  const response = await fetch(request);
  // Only a whole 200 is worth keeping: a 206 or an opaque answer would be
  // replayed later as if it were the entire file. A full disk must never fail a 200 load.
  if (cache && response.status === 200 && response.type === 'basic') {
    event.waitUntil(cache.put(request, response.clone()).catch(() => undefined));
  }
  return response;
}
