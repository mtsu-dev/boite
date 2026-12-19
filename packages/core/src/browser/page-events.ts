import type { BrowserDiagnostic, BrowserPageHealth } from '@boite/contracts';
import { evaluate, type AgentPage } from './automation.ts';

const DIALOGS_MAX = 20;
const DIAGNOSTICS_MAX = 200;

type DocumentHealth = BrowserPageHealth & { frameId: string };

/** What of a tab its page's events write to. */
export interface WatchedPage {
  /** An agent command is running: the dialogs it raises follow `page.dialogPolicy`. */
  acting: boolean;
  page: AgentPage;
  title: string;
  /** How many times `title` was published: a title read overtaken by a later one is dropped. */
  titled: number;
  diagnostics: BrowserDiagnostic[];
  dropped: number;
  requests: Map<string, string>;
  /** The page's own calls still loading, by request id: when each began. */
  loading: Map<string, number>;
  /** When the last of them ended: a page acts on an answer a moment after it arrives. */
  callEnded: number;
}

/** The calls an action waits for: what a page fetches or navigates to, not images, scripts or a stream it keeps open. */
const AWAITED = new Set(['Document', 'Fetch', 'XHR']);
/** A call still loading after this long is a long poll or a stuck server: an action no longer waits for it. */
const FRESH_MS = 1500;
const LOADING_MAX = 200;

/** How long after a call ends an action still waits, for what the page does with the answer. */
const CALL_TAIL_MS = 100;

/** The calls an action waits for: those of `loading` that began within `FRESH_MS`, and one that just ended. */
export function busyCalls(tab: Pick<WatchedPage, 'loading' | 'callEnded'>, now = Date.now()): number {
  return freshCalls(tab.loading, now) + (now - tab.callEnded < CALL_TAIL_MS ? 1 : 0);
}

/** How many of `loading` began within `FRESH_MS` of `now`; older ones are forgotten. */
export function freshCalls(loading: Map<string, number>, now = Date.now()): number {
  let count = 0;
  for (const [id, began] of loading) {
    if (now - began < FRESH_MS) count++;
    else loading.delete(id);
  }
  return count;
}

/** Publishes a tab's title; every writer goes through here, so a title read can tell it was overtaken. */
export function retitle(tab: Pick<WatchedPage, 'title' | 'titled'>, title: string): void {
  tab.title = title.slice(0, 200);
  tab.titled++;
}

/** What separates the parts of an address: written plain or escaped, it is not the same address. */
const STRUCTURE = new Set(['%', '/', '\\', '?', '#', '&', '=', ';', '+', ':', '@']);
const utf8 = new TextEncoder();

/**
 * An address in a form where each character compares equal escaped or not (`%C3%A9` and `é`, `%3A` and `:`),
 * except a separator, which stays told apart from its escape.
 */
function addressForm(text: string): string {
  let form = '';
  for (let i = 0; i < text.length;) {
    const escape = /^%[0-9a-f]{2}/i.exec(text.slice(i, i + 3))?.[0];
    if (escape) {
      const byte = parseInt(escape.slice(1), 16);
      const char = String.fromCharCode(byte);
      form += byte < 0x80 && STRUCTURE.has(char) ? `\u0100${escape.toUpperCase()}` : char;
      i += 3;
      continue;
    }
    const char = String.fromCodePoint(text.codePointAt(i)!);
    for (const byte of utf8.encode(char)) form += String.fromCharCode(byte);
    i += char.length;
  }
  return form;
}

/**
 * Whether `title` is the one Chrome gives a document it has no title for yet: its address, without `http://`
 * and a bare host's slash (`url_formatter::FormatUrl`), whichever of its characters Chrome shows decoded.
 */
export function namesAddress(title: string, url: string): boolean {
  const bare = (text: string) => text.replace(/^http:\/\//, '').replace(/^((?:[a-z][a-z0-9+.-]*:\/\/)?[^/?#]*)\/$/i, '$1');
  const shown = addressForm(title);
  return shown === addressForm(bare(url)) || shown === addressForm(url);
}

/**
 * Chrome commits a navigation that failed as its own error document, under an
 * internal address. The tab keeps naming the address that failed, as Chrome's
 * own address bar does, so the user can correct it and try again.
 */
export function errorDocument(url: string): boolean {
  return url.startsWith('chrome-error:');
}

/** Credentials, query and fragment never enter diagnostics: they can carry tokens. */
export function bareUrl(raw: string): string {
  try { const url = new URL(raw); return `${url.protocol}//${url.host}${url.pathname}`.slice(0, 2000); } catch { return raw.slice(0, 200); }
}

/**
 * Listens to one tab's page: its top frame's navigations, its dialogs, its
 * console, exceptions and failed requests, the diagnostics an agent reads.
 * Returns a snapshot reader for the current document's loading and failures,
 * and `readTitle`, which reads the document's own title into `tab.title`.
 * `on` subscribes to an event of this tab's session only.
 */
export function watchPage(
  tab: WatchedPage,
  on: (method: string, listener: (params: Record<string, unknown>) => void) => void,
  answerDialog: (accept: boolean, promptText?: string) => void,
  navigated: (url: string) => void,
  changed: () => void,
): { health: () => BrowserPageHealth | undefined; readTitle: () => void } {
  const note = (entry: Omit<BrowserDiagnostic, 'at'>) => {
    tab.diagnostics.push({ at: Date.now(), ...entry, text: entry.text.slice(0, 2000) });
    if (tab.diagnostics.length > DIAGNOSTICS_MAX) { tab.diagnostics.shift(); tab.dropped++; }
  };
  // Keep health by loader so a late failure cannot be attributed to the next page.
  const documents = new Map<string, DocumentHealth>();
  const scripts = new Map<unknown, DocumentHealth>();
  let health: DocumentHealth | undefined;
  function healthForDocument(loaderId: unknown, frameId: unknown): DocumentHealth | undefined {
    if (typeof loaderId !== 'string' || !loaderId || typeof frameId !== 'string') return;
    let state = documents.get(loaderId);
    if (!state) {
      if (documents.size >= 32) documents.delete(documents.keys().next().value!);
      state = { frameId, loading: true, failedScripts: 0 };
      documents.set(loaderId, state);
    }
    if (state.frameId === frameId) return state;
  }
  let mainDocument: { id: string; loaderId?: string } | undefined;
  on('Page.frameNavigated', params => {
    const frame = params.frame as { id: string; loaderId?: string; parentId?: string; url: string; unreachableUrl?: string };
    if (frame.parentId) return;
    mainDocument = frame;
    health = healthForDocument(frame.loaderId, frame.id);
    const failed = typeof frame.unreachableUrl === 'string' && frame.unreachableUrl ? frame.unreachableUrl : null;
    if (failed || !errorDocument(frame.url)) navigated(failed ?? frame.url);
  });
  /** Reads the current document's own title; a read that another document or a later published title overtook is dropped. */
  function readTitle(): void {
    const loaded = mainDocument;
    if (!loaded) return;
    const published = tab.titled;
    void evaluate(tab.page, 'document.title', 5000).then(title => {
      if (mainDocument !== loaded || tab.titled !== published || typeof title !== 'string' || title.slice(0, 200) === tab.title) return;
      retitle(tab, title);
      changed();
    }).catch(() => {});
  }
  on('Page.lifecycleEvent', ({ name, frameId, loaderId }) => {
    if (name === 'load') {
      const state = healthForDocument(loaderId, frameId);
      if (state?.loading) {
        state.loading = false;
        if (state === health) changed();
      }
      return;
    }
    // A target can still report the URL as its title when manual navigation returns.
    const loaded = mainDocument;
    if (name !== 'DOMContentLoaded' || !loaded || loaded.id !== frameId || loaded.loaderId !== loaderId) return;
    readTitle();
  });
  on('Page.javascriptDialogOpening', params => {
    // Nobody can answer a dialog in a headless page. One an agent command raised follows
    // `dialog accept|dismiss` and is reported to it; any other alert is accepted and a
    // question declined, so a person acting in the panel never confirms by accident.
    const type = String(params.type), message = String(params.message ?? '');
    note({ kind: 'console', level: 'info', text: `${type} dialog: ${message}` });
    const policy = tab.page.dialogPolicy;
    const accept = tab.acting && type !== 'beforeunload' ? policy.accept : type === 'alert' || type === 'beforeunload';
    const promptText = accept && type === 'prompt' ? policy.text ?? String(params.defaultPrompt ?? '') : undefined;
    if (tab.acting && (type === 'alert' || type === 'confirm' || type === 'prompt')) {
      tab.page.dialogs.push({ type, message: message.slice(0, 500), accepted: accept, ...(type === 'prompt' ? { value: accept ? promptText ?? '' : null } : {}) });
      if (tab.page.dialogs.length > DIALOGS_MAX) tab.page.dialogs.shift();
    }
    answerDialog(accept, promptText);
  });
  on('Runtime.consoleAPICalled', params => {
    const args = (params.args as Array<{ value?: unknown; description?: string }> | undefined) ?? [];
    note({ kind: 'console', level: String(params.type ?? 'log'), text: args.map(arg => arg.description ?? (typeof arg.value === 'string' ? arg.value : JSON.stringify(arg.value))).join(' ') });
  });
  on('Runtime.exceptionThrown', params => {
    const details = params.exceptionDetails as { text?: string; exception?: { description?: string }; url?: string };
    note({ kind: 'exception', level: 'error', text: details.exception?.description ?? details.text ?? 'exception', ...(details.url ? { url: bareUrl(details.url) } : {}) });
  });
  // The desktop app relays only these fields of the network events (`HOST_PAGE_EVENTS` in packages/ui/src/lib/browser-host.ts): read another, compact it there too.
  on('Network.requestWillBeSent', params => {
    const request = params.request as { url: string; isSameSite?: boolean };
    const url = String(request.url);
    // Only the site's own scripts count, by Chrome's own same-site rule: a third
    // party's that fails (a tracker an ad-blocking DNS refuses, a dead tag link)
    // leaves the page working. A redirect reuses the id: its new address decides.
    if (params.type === 'Script') {
      scripts.delete(params.requestId);
      const state = request.isSameSite === true ? healthForDocument(params.loaderId, params.frameId) : undefined;
      if (state) {
        if (scripts.size >= 500) scripts.delete(scripts.keys().next().value);
        scripts.set(params.requestId, state);
      }
    }
    // An inline `data:` or `blob:` address can weigh megabytes, and a failure there names no server.
    if (url.startsWith('data:') || url.startsWith('blob:')) return;
    tab.requests.set(String(params.requestId), bareUrl(url));
    if (tab.requests.size > 500) tab.requests.delete(tab.requests.keys().next().value!);
    if (AWAITED.has(String(params.type))) {
      tab.loading.set(String(params.requestId), Date.now());
      if (tab.loading.size > LOADING_MAX) tab.loading.delete(tab.loading.keys().next().value!);
    }
  });
  on('Network.loadingFinished', ({ requestId }) => {
    scripts.delete(requestId);
    if (tab.loading.delete(String(requestId))) tab.callEnded = Date.now();
  });
  on('Network.responseReceived', params => {
    const { status, statusText, url } = params.response as { status: number; statusText?: string; url: string };
    if (status >= 400) note({ kind: 'network', level: 'error', text: `HTTP ${status} ${statusText ?? ''}`.trim(), url: bareUrl(url) });
    if (typeof status !== 'number' || status < 400) return;
    let state: DocumentHealth | undefined;
    if (params.type === 'Document') {
      state = healthForDocument(params.loaderId, params.frameId);
      if (state) state.httpError = status;
    } else if (params.type === 'Script') {
      // Only the site's own scripts were kept when they were requested.
      state = scripts.get(params.requestId);
      scripts.delete(params.requestId);
      if (state) state.failedScripts++;
    }
    if (!state) return;
    if (state === health) changed();
  });
  on('Network.loadingFailed', params => {
    const state = scripts.get(params.requestId);
    scripts.delete(params.requestId);
    if (tab.loading.delete(String(params.requestId))) tab.callEnded = Date.now();
    if (params.canceled) return;
    if (state) {
      state.failedScripts++;
      if (state === health) changed();
    }
    const url = tab.requests.get(String(params.requestId));
    note({ kind: 'network', level: 'error', text: String(params.errorText ?? 'request failed'), ...(url ? { url } : {}) });
  });
  return {
    health: () => {
      if (!health) return;
      const { loading, failedScripts, httpError } = health;
      return { loading, failedScripts, ...(httpError ? { httpError } : {}) };
    },
    readTitle,
  };
}
