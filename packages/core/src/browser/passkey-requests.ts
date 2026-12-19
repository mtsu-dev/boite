/**
 * Passkey requests of a tab, which the agent or a viewer answers. Headless
 * Chrome draws no passkey dialog: without this, every request is refused at
 * once by the tab's authenticators (`passkeys.ts`).
 *
 * A script that runs before the page's own on each of its documents wraps
 * `navigator.credentials.get` and `create`, as a password manager's extension
 * does. A request of the top frame waits there and is sent to the core, which
 * shows it in `browser status` and the panel. `cancel` refuses it with the
 * `NotAllowedError` of a person who closed the dialog. `use` and `create` lend
 * the page authenticators that verify their user, holding the given passkey
 * for a sign-in, then let the page's own call go to Chrome, which signs or
 * makes the key itself; the refusing ones come back after. A request nobody
 * answered within `BROWSER_PASSKEY_WAIT_MS` is refused, and its page aborting
 * or leaving drops it.
 *
 * The page never sees the core: the script reaches it through a call of the
 * wrapped `get` with a key only the core knows, which returns a channel the
 * core then polls with `Runtime.callFunctionOn`, so DevTools' runtime domain
 * stays off on public pages (`page-runtime.ts`). Frames, autofill requests
 * (`mediation: 'conditional'`) and a second request while one waits go to
 * Chrome as before and are refused at once, as Chrome refuses a second.
 * Each private key goes from the CLI to Chrome and back without being
 * written down or logged here.
 */
import {
  BROWSER_PASSKEY_WAIT_MS,
  browserPasskeyRequestIdValid,
  type BrowserAction,
  type BrowserMadePasskey,
  type BrowserPasskey,
  type BrowserPasskeyRequest,
  type BrowserReply,
} from '@boite/contracts';
import { refused } from '../errors.ts';
import type { DiagnosticLogs } from '../logs.ts';
import { CdpSessionDetachedError } from './cdp.ts';
import { PASSKEY_SET_MS, lendPasskeys, madePasskey, refusePasskeysOn, restorePasskeyRefusal } from './passkeys.ts';
import type { Tab } from './types.ts';

/** How long a request waits for its answer; tests shorten it before opening their tab. */
export const passkeyTimes = { waitMs: BROWSER_PASSKEY_WAIT_MS };
/** How long the page's own call may take once answered: Chrome's virtual authenticators answer in milliseconds. */
const GO_MS = 15_000;
/** How long a request waits for the core to hear it before the page's script leaves it to Chrome. */
const UNHEARD_MS = 5_000;
/** One poll of the channel waits while the page is frozen: it never stacks up calls. */
const POLL_MS = 3_600_000;
/** What DevTools answers a call into a document that is gone. */
const GONE = /navigated or closed|Cannot find context|Could not find object|context was destroyed|Inspected target/i;
const ANSWER = 'function (n, verdict) { return this.answer(n, verdict); }';
const NEXT = 'function () { return this.next(); }';
/** Credential ids a sign-in names, kept at most: a site names one per key of the account. */
const ALLOWED_MAX = 64;
const BASE64URL = /^[A-Za-z0-9_-]{1,1366}$/;

/**
 * The page's side. `key` names the channel; `backstopMs` refuses a request the
 * core never answered, a page whose channel the core could not reach included.
 */
export function passkeyScript(key: string, backstopMs: number): string {
  return `(() => {
  const C = globalThis.navigator && navigator.credentials;
  if (!C || window !== window.top || typeof CredentialsContainer !== 'function') return;
  const P = CredentialsContainer.prototype, R = Reflect, D = DOMException, J = JSON.stringify, JP = JSON.parse, U = Uint8Array, wait = setTimeout, stop = clearTimeout;
  const pending = new Map(), queue = [];
  let seq = 0, waiter = null;
  // A message handed to the core's poll, or queued until its next one.
  const send = message => { const text = J(message); if (waiter) { const w = waiter; waiter = null; w(text); if (message.kind) heard(message.n); } else if (queue.length < 32) queue.push(text); };
  const heard = n => { const p = pending.get(n); if (p) { p.heard = true; stop(p.unheard); } };
  const refusal = () => new D('The operation either timed out or was not allowed. See: https://www.w3.org/TR/webauthn-2/#sctn-privacy-considerations-client.', 'NotAllowedError');
  const b64 = source => {
    const bytes = ArrayBuffer.isView(source) ? new U(source.buffer, source.byteOffset, source.byteLength) : new U(source);
    let text = ''; for (let i = 0; i < bytes.length && i < 1024; i++) text += String.fromCharCode(bytes[i]);
    return btoa(text).replace(/[+]/g, '-').replace(/[/]/g, '_').replace(/=+$/, '');
  };
  const settle = (n, ok, value) => {
    const p = pending.get(n); if (!p) return false;
    pending.delete(n); stop(p.timer); stop(p.unheard); if (p.signal) p.signal.removeEventListener('abort', p.onAbort);
    ok ? p.resolve(value) : p.reject(value); return true;
  };
  const channel = {
    next: () => {
      if (queue.length) { const text = queue.shift(), message = JP(text); if (message.kind) heard(message.n); return Promise.resolve(text); }
      if (waiter) waiter(null);
      return new Promise(resolve => { waiter = resolve; wait(() => { if (waiter === resolve) { waiter = null; resolve(null); } }, 20000); });
    },
    answer: (n, verdict) => {
      const p = pending.get(n);
      if (!p || p.going) return { ok: false, error: 'gone' };
      if (verdict !== 'go') { settle(n, false, refusal()); return { ok: true }; }
      p.going = true; stop(p.timer);
      const inner = new AbortController(); p.inner = inner;
      let late = false; const limit = wait(() => { late = true; inner.abort(); }, ${GO_MS});
      return R.apply(p.target, p.self, [{ ...p.options, ...(p.publicKey ? { publicKey: p.publicKey } : {}), signal: inner.signal }]).then(
        credential => { stop(limit); settle(n, true, credential); return { ok: true, id: credential && credential.id }; },
        error => { stop(limit); settle(n, false, late ? refusal() : error); return { ok: false, error: late ? 'TimeoutError' : String(error && error.name) }; });
    },
  };
  for (const kind of ['get', 'create']) {
    P[kind] = new Proxy(P[kind], { apply(target, self, args) {
      if (kind === 'get' && args[0] === undefined && args[1] === ${JSON.stringify(key)}) return channel;
      const options = args[0], publicKey = options && options.publicKey;
      if (self !== C || !publicKey || typeof publicKey !== 'object' || options.mediation === 'conditional' || (options.signal && options.signal.aborted)) return R.apply(target, self, args);
      if (pending.size) return Promise.reject(new D('A request is already pending.', 'NotAllowedError'));
      const n = ++seq; let summary, narrowed;
      try {
        const text = value => String(value === undefined || value === null ? '' : value).slice(0, 256);
        const asked = Number(publicKey.timeout);
        summary = { n, kind, origin: location.origin, timeoutMs: asked > 0 ? Math.max(asked, 10000) : 0 };
        if (kind === 'get') {
          summary.rpId = text(publicKey.rpId || location.hostname);
          summary.allowed = Array.from(publicKey.allowCredentials || [], credential => b64(credential.id)).slice(0, ${ALLOWED_MAX});
        } else {
          const rp = publicKey.rp || {}, user = publicKey.user || {};
          summary.rpId = text(rp.id || location.hostname); summary.rpName = text(rp.name);
          summary.user = { name: text(user.name), displayName: text(user.displayName) };
          // A password manager keeps ES256 keys: one the site also accepts is the one made.
          const es256 = Array.from(publicKey.pubKeyCredParams || [], param => param).filter(param => param && param.alg === -7);
          if (es256.length) narrowed = { ...publicKey, pubKeyCredParams: es256 };
        }
      } catch { return R.apply(target, self, args); }
      return new Promise((resolve, reject) => {
        const p = { target, self, options, publicKey: narrowed, resolve, reject, signal: options.signal, going: false };
        p.onAbort = () => { if (p.going) p.inner.abort(options.signal.reason); else if (settle(n, false, options.signal.reason)) send({ n, gone: 'aborted' }); };
        if (p.signal) p.signal.addEventListener('abort', p.onAbort);
        p.timer = wait(() => { if (!p.going && settle(n, false, refusal())) send({ n, gone: 'timeout' }); }, summary.timeoutMs ? Math.min(summary.timeoutMs, ${backstopMs}) : ${backstopMs});
        // A core that never took this page's channel leaves the request to Chrome, which refuses it at once as before.
        p.unheard = wait(() => {
          if (p.heard || pending.get(n) !== p) return;
          const at = queue.findIndex(text => JP(text).n === n); if (at >= 0) queue.splice(at, 1);
          pending.delete(n); stop(p.timer); if (p.signal) p.signal.removeEventListener('abort', p.onAbort);
          R.apply(target, self, args).then(resolve, reject);
        }, ${UNHEARD_MS});
        pending.set(n, p);
        send(summary);
      });
    } });
  }
})();`;
}

type PasskeyTab = Pick<Tab, 'id' | 'engine' | 'targetId' | 'sessionId' | 'threadId' | 'off'>;
interface Waiting { request: BrowserPasskeyRequest; n: number; channel: string; timer: ReturnType<typeof setTimeout> }
type Answer = { decision: 'cancel' | 'use' | 'create'; requestId: string; passkeys?: BrowserPasskey[] };

const canonical = (id: string) => Buffer.from(id, 'base64url').toString('base64url');
const label = (value: unknown) => typeof value === 'string' ? value.slice(0, 256) : '';

/**
 * The passkey requests of one tab of the core's own browser, and the refusal
 * of every other. From before the tab's first address to the end of its
 * session, as `refusePasskeys` did: Chrome ends a page's authenticators when
 * any session of that page detaches, and they are set again each time.
 */
export class PagePasskeys {
  #waiting: Waiting | null = null;
  #document = 0;
  /** The top document's origin as Chrome reports it: a page's word on its own origin is not taken. */
  #origin = '';
  #ended = false;
  #queue = Promise.resolve();
  #setting = 0;
  readonly #key = crypto.randomUUID();

  constructor(private tab: PasskeyTab, private logs: Pick<DiagnosticLogs, 'record'>, private changed: () => void) {}

  /** The request waiting for an answer, if one does. */
  get pending(): BrowserPasskeyRequest | undefined { return this.#waiting?.request; }

  /** Settles once the refusal holds and the script is in place; a setting Chrome refused is logged. */
  async start(): Promise<void> {
    const { engine: { cdp }, targetId, sessionId } = this.tab;
    const offs = [
      cdp.on('Target.detachedFromTarget', params => {
        if (params.sessionId === sessionId) this.#end();
        else if (params.targetId === targetId) this.#refuse();
      }),
      cdp.on('Page.frameNavigated', (params, session) => {
        const frame = params.frame as { parentId?: string; securityOrigin?: string };
        if (session === sessionId && !frame.parentId) this.#navigated(frame.securityOrigin ?? '');
      }),
    ];
    this.tab.off.push(() => { for (const off of offs) off(); this.#end(); });
    this.#refuse();
    const installed = cdp.send('Page.addScriptToEvaluateOnNewDocument', { source: passkeyScript(this.#key, passkeyTimes.waitMs + 10_000), runImmediately: true }, sessionId, PASSKEY_SET_MS)
      .then(() => this.#adopt(), (error: unknown) => {
        if (!this.#ended && !(error instanceof CdpSessionDetachedError)) this.#warn('browser.passkeys-unasked', `A browser tab cannot ask for passkeys, which its pages see refused at once: ${message(error)}`);
      });
    await Promise.all([this.#settled(), installed]);
  }

  /** Answers the waiting request: see `BrowserAction` `passkey`. */
  async answer({ decision, requestId, passkeys = [] }: Answer): Promise<Record<string, unknown>> {
    const waiting = this.#waiting;
    if (!waiting || waiting.request.id !== requestId) throw refused(`passkey request ${requestId} no longer waits; browser passkey status lists those that do`);
    const { request } = waiting;
    if (decision !== 'cancel' && (decision === 'use') !== (request.kind === 'get')) throw refused(`passkey request ${requestId} ${request.kind === 'get' ? 'signs in: answer it with use or cancel' : 'makes a passkey: answer it with create or cancel'}`);
    const lent = decision === 'use' ? chosen(request, passkeys) : null;
    this.#take(waiting);
    if (decision === 'cancel') {
      await this.#call(waiting.channel, ANSWER, [waiting.n, 'refuse'], PASSKEY_SET_MS).catch(() => {});
      return { ok: true, cancelled: true };
    }
    return this.#turn(async () => {
      const { engine: { cdp }, sessionId } = this.tab;
      try {
        let authenticators: string[];
        // Chrome keys a passkey by its site's name as written: the request's, never a file's capitals.
        try { authenticators = await lendPasskeys(cdp, sessionId, lent ? [{ ...lent, rpId: request.rpId }] : []); }
        catch (error) {
          // Taken from the list, the request would otherwise hang until the page gives up.
          await this.#call(waiting.channel, ANSWER, [waiting.n, 'refuse'], PASSKEY_SET_MS).catch(() => {});
          throw refused(`Chrome refused the ${lent ? 'passkey given' : 'authenticators'} (${message(error)}), so passkey request ${requestId} was refused; the page may offer another way in`);
        }
        const settled = await this.#call(waiting.channel, ANSWER, [waiting.n, 'go'], GO_MS + PASSKEY_SET_MS) as { ok?: boolean; error?: string; id?: string } | undefined;
        if (!settled?.ok) throw refused(`the page's passkey ${request.kind === 'get' ? 'sign-in' : 'registration'} failed with ${settled?.error === 'gone' ? 'the page leaving' : settled?.error ?? 'no answer'}`);
        if (lent) return { ok: true, credentialId: lent.credentialId, rpId: request.rpId };
        const made: BrowserMadePasskey = {
          ...await madePasskey(cdp, sessionId, authenticators, settled.id ?? '', request.rpId),
          ...(request.rpName ? { rpName: request.rpName } : {}), ...(request.user ? { userName: request.user.name, userDisplayName: request.user.displayName } : {}),
        };
        return { ok: true, passkey: made };
      } finally {
        await restorePasskeyRefusal(cdp, sessionId).catch((error: unknown) => {
          if (!this.#ended && !(error instanceof CdpSessionDetachedError)) this.#warn('browser.passkeys-unrefused', `A browser tab could not refuse passkey requests again after answering one: ${message(error)}`);
        });
      }
    });
  }

  #warn(event: string, text: string): void {
    this.logs.record('warn', text, { source: 'browser', event, threadId: this.tab.threadId });
  }

  /** Steps that change the page's authenticators take turns, so a refusal never lands in the middle of an answer. */
  #turn<T>(run: () => Promise<T>): Promise<T> {
    const result = this.#queue.then(run);
    this.#queue = result.then(() => {}, () => {});
    return result;
  }

  #refuse(): void {
    const { engine: { cdp }, sessionId } = this.tab;
    this.#setting++;
    void this.#turn(() => {
      this.#setting--;
      return this.#ended ? Promise.resolve() : refusePasskeysOn(cdp, sessionId).then(() => {});
    }).catch((error: unknown) => {
      // A session that detached between two commands ended what the first set: the next setting does it again.
      if (this.#ended || this.#setting || error instanceof CdpSessionDetachedError) return;
      this.#warn('browser.passkeys-unrefused', `A browser tab could not refuse passkey requests, which then wait until the page gives up: ${message(error)}`);
    });
  }

  /** A session that detached during the first setting queued another: the tab goes on once the last one holds. */
  async #settled(): Promise<void> {
    const last = this.#queue;
    await last;
    if (last !== this.#queue) return this.#settled();
  }

  #end(): void {
    this.#ended = true;
    if (this.#waiting) clearTimeout(this.#waiting.timer);
    this.#waiting = null;
  }

  #take(waiting: Waiting): void {
    clearTimeout(waiting.timer);
    if (this.#waiting === waiting) { this.#waiting = null; this.changed(); }
  }

  /** A new document: the old one's request went with it, and the new one's channel is claimed. */
  #navigated(origin: string): void {
    this.#document++;
    this.#origin = origin;
    if (this.#waiting) this.#take(this.#waiting);
    void this.#claim(this.#document);
  }

  /** The document the tab already shows, such as a window's page that opened before the core held it. */
  async #adopt(): Promise<void> {
    const document = this.#document;
    const { engine: { cdp }, sessionId } = this.tab;
    const tree = await cdp.send<{ frameTree?: { frame?: { securityOrigin?: string } } }>('Page.getFrameTree', {}, sessionId, PASSKEY_SET_MS).catch(() => null);
    if (document !== this.#document) return;
    this.#origin = tree?.frameTree?.frame?.securityOrigin ?? '';
    await this.#claim(document);
  }

  /**
   * Takes the document's channel, again after a call that failed, such as one
   * a busy page held past its time. A page that replaced `get` answers with
   * something else: its requests go to Chrome once nobody heard them.
   */
  async #claim(document: number): Promise<void> {
    const { engine: { cdp }, sessionId } = this.tab;
    const expression = `globalThis.CredentialsContainer && CredentialsContainer.prototype.get.call(navigator.credentials, undefined, ${JSON.stringify(this.#key)})`;
    let failure: unknown;
    for (let attempt = 0; attempt < 3 && document === this.#document && !this.#ended; attempt++) {
      if (attempt) await Bun.sleep(1000);
      const reply = await cdp.send<{ result?: { objectId?: string; className?: string } }>('Runtime.evaluate', { expression }, sessionId, PASSKEY_SET_MS)
        .catch((error: unknown) => { failure = error; return null; });
      if (!reply) {
        if (failure instanceof CdpSessionDetachedError || GONE.test(message(failure))) return;
        continue;
      }
      const channel = reply.result?.className === 'Object' ? reply.result.objectId : undefined;
      if (channel && document === this.#document && !this.#ended) void this.#poll(document, channel);
      return;
    }
    if (document === this.#document && !this.#ended) this.#warn('browser.passkeys-unclaimed', `A browser page's passkey requests go to Chrome, which refuses them at once: the core could not reach them (${message(failure)})`);
  }

  async #poll(document: number, channel: string): Promise<void> {
    while (document === this.#document && !this.#ended) {
      let text: unknown;
      try { text = await this.#call(channel, NEXT, [], POLL_MS); }
      catch (error) {
        if (error instanceof CdpSessionDetachedError || GONE.test(message(error))) return;
        await Bun.sleep(1000);
        continue;
      }
      if (typeof text === 'string' && document === this.#document && !this.#ended) this.#heard(channel, text);
    }
  }

  #heard(channel: string, text: string): void {
    let heard: Record<string, unknown>;
    try { heard = JSON.parse(text) as Record<string, unknown>; } catch { return; }
    const n = heard.n;
    if (typeof n !== 'number' || !Number.isSafeInteger(n)) return;
    if (heard.gone !== undefined) {
      if (this.#waiting?.n === n && this.#waiting.channel === channel) this.#take(this.#waiting);
      return;
    }
    const request = passkeyRequestOf(heard, this.#origin, this.tab.id);
    if (!request || this.#waiting) { void this.#call(channel, ANSWER, [n, 'refuse'], PASSKEY_SET_MS).catch(() => {}); return; }
    const waiting: Waiting = { request, n, channel, timer: setTimeout(() => {
      if (this.#waiting !== waiting) return;
      this.#take(waiting);
      void this.#call(channel, ANSWER, [n, 'refuse'], PASSKEY_SET_MS).catch(() => {});
    }, request.until - request.since) };
    this.#waiting = waiting;
    this.changed();
  }

  async #call(channel: string, declaration: string, args: unknown[], timeoutMs: number): Promise<unknown> {
    const { engine: { cdp }, sessionId } = this.tab;
    const reply = await cdp.send<{ result?: { value?: unknown }; exceptionDetails?: { text?: string; exception?: { description?: string } } }>('Runtime.callFunctionOn',
      { objectId: channel, functionDeclaration: declaration, arguments: args.map(value => ({ value })), awaitPromise: true, returnByValue: true }, sessionId, timeoutMs);
    if (reply.exceptionDetails) throw new Error(reply.exceptionDetails.exception?.description ?? reply.exceptionDetails.text ?? 'the passkey channel failed');
    return reply.result?.value;
  }
}

/**
 * A request as the page described it, checked against `origin`, the one Chrome
 * reports for the page: null refuses it. A page that took the channel's key
 * could describe any site; the origin it gives must still be its own.
 */
export function passkeyRequestOf(heard: Record<string, unknown>, origin: string, tabId: string, now = Date.now()): BrowserPasskeyRequest | null {
  const { kind, rpId, timeoutMs } = heard;
  if ((kind !== 'get' && kind !== 'create') || heard.origin !== origin || typeof rpId !== 'string' || !rpId) return null;
  let host: string;
  try { const url = new URL(origin); if (url.origin !== origin) return null; host = url.hostname; } catch { return null; }
  const site = rpId.toLowerCase();
  if (host !== site && !host.endsWith(`.${site}`)) return null;
  const allowed = Array.isArray(heard.allowed) ? heard.allowed : [];
  if (allowed.length > ALLOWED_MAX || !allowed.every(id => typeof id === 'string' && BASE64URL.test(id))) return null;
  // The page refuses it itself at its own timeout, when that comes first.
  const pageMs = typeof timeoutMs === 'number' && Number.isFinite(timeoutMs) && timeoutMs > 0 ? timeoutMs : Infinity;
  const user = heard.user as { name?: unknown; displayName?: unknown } | undefined;
  const id = `pk-${Buffer.from(crypto.getRandomValues(new Uint8Array(6))).toString('hex')}`;
  return {
    id, tabId, kind, rpId: site, origin, since: now, until: now + Math.min(passkeyTimes.waitMs, pageMs),
    ...(kind === 'get' ? { allowed: allowed as string[] } : { user: { name: label(user?.name), displayName: label(user?.displayName) }, rpName: label(heard.rpName) }),
  };
}

/** The first passkey the request accepts: one of its site, named by the sign-in or, when it names none, with the account it belongs to. */
function chosen(request: BrowserPasskeyRequest, passkeys: BrowserPasskey[]): BrowserPasskey {
  const allowed = new Set((request.allowed ?? []).map(canonical));
  const fits = passkeys.find(passkey => passkey.rpId.toLowerCase() === request.rpId
    && (allowed.size ? allowed.has(canonical(passkey.credentialId)) : !!passkey.userHandle));
  if (fits) return fits;
  const need = allowed.size ? `with one of the ${allowed.size} credential ids it names` : 'with the userHandle a sign-in that names no credential needs';
  throw refused(`none of the ${passkeys.length} passkeys given is for ${request.rpId} ${need}; the request still waits`);
}

function message(error: unknown): string { return error instanceof Error ? error.message : String(error); }

/** The `passkey` command of a conversation whose tabs are `tabs`; `use` runs an answer on its awake tab. */
export async function passkeyCommand(tabs: Tab[], action: Extract<BrowserAction, { kind: 'passkey' }>, use: <T>(tab: Tab, run: () => Promise<T>) => Promise<T>): Promise<BrowserReply> {
  if (action.decision === 'status') return { value: { requests: tabs.flatMap(tab => tab.passkeys?.pending ?? []) } };
  const { requestId, decision } = action;
  if (!browserPasskeyRequestIdValid(requestId)) throw refused('requestId must come from browser passkey status');
  const tab = tabs.find(each => each.passkeys?.pending?.id === requestId);
  if (!tab) throw refused(`no passkey request ${requestId} waits in this conversation; browser passkey status lists those that do`);
  return { tabId: tab.id, value: await use(tab, () => tab.passkeys!.answer({ decision, requestId, ...(action.passkeys ? { passkeys: action.passkeys } : {}) })) };
}
