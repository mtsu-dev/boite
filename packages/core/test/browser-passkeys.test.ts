import { afterAll, beforeAll, expect, test } from 'bun:test';
import { createPrivateKey, createPublicKey, generateKeyPairSync, verify } from 'node:crypto';
import type { BrowserMadePasskey, BrowserPasskey, BrowserPasskeyRequest } from '@boite/contracts';
import { Cdp } from '../src/browser/cdp.ts';
import { passkeyRequestOf, passkeyTimes } from '../src/browser/passkey-requests.ts';
import { createBrowserFixture } from './browser/fixture.ts';
import { thrown } from './settle.ts';

const browserFixture = createBrowserFixture();
const { real } = browserFixture;

/**
 * A sign-in page, as Microsoft's asks for a passkey after the email, with a
 * frame of its own origin and a window it opens. `localhost` is a secure
 * context and a valid relying party.
 */
const SIGN_IN = `<!doctype html><title>Passkey</title>
<button id="pop" onclick="window.open('/popup', 'signin', 'width=400,height=300')">Sign in in a window</button>
<iframe id="frame" src="/frame"></iframe>
<button id="fetching" onclick="fetch('/options').then(response => { window.answered = performance.now(); return response.json(); }).then(() => new Promise(done => setTimeout(done, 40))).then(() => { window.decoding = performance.now() - answered; signIn(); })">Sign in after the server's options</button>
<button id="slow" onclick="fetch('/options').then(response => response.json()).then(() => { document.title = 'loaded' })">Load</button>`;
/** A sign-in window that asks for a passkey from its first script, before the core could have adopted it as a tab. */
const POPUP = `<!doctype html><title>Popup</title><script>
window.early = navigator.credentials.get({ publicKey: { challenge: new Uint8Array(32), timeout: 600000, rpId: location.hostname,
  allowCredentials: [{ type: 'public-key', id: new Uint8Array(16), transports: ['internal', 'hybrid'] }] } }).then(() => 'resolved', error => error.name);
</script>`;

let site: ReturnType<typeof Bun.serve>;
beforeAll(() => {
  site = Bun.serve({ port: 0, hostname: '127.0.0.1', fetch: async request => {
    const path = new URL(request.url).pathname;
    // A site's sign-in fetches its options first: the request comes once they arrive.
    if (path === '/options') { await Bun.sleep(300); return Response.json({}); }
    const page = path === '/' ? SIGN_IN : path === '/popup' ? POPUP : path === '/wrapped' ? '<!doctype html><title>Wrapped</title>' : path === '/frame' ? '<!doctype html><title>Frame</title>' : null;
    return page === null ? new Response('missing', { status: 404 }) : new Response(page, { headers: { 'content-type': 'text/html' } });
  } });
});
afterAll(() => site.stop(true));
const at = (host: string, path = '/') => `http://${host}:${site.port}${path}`;

/** Page helpers: binary fields in base64url, and calls whose outcome lands in `window.outcome`. */
const HELPERS = `(() => {
  const b64 = buffer => btoa(String.fromCharCode(...new Uint8Array(buffer))).replace(/[+]/g, '-').replace(/[/]/g, '_').replace(/=+$/, '');
  const bytes = text => Uint8Array.from(atob(text.replace(/-/g, '+').replace(/_/g, '/')), c => c.charCodeAt(0));
  window.started = (call) => { window.outcome = call().then(credential => ({
    id: credential.id, clientData: b64(credential.response.clientDataJSON),
    ...(credential.response.signature ? { authenticatorData: b64(credential.response.authenticatorData), signature: b64(credential.response.signature), userHandle: credential.response.userHandle && b64(credential.response.userHandle) }
      : { publicKey: b64(credential.response.getPublicKey()) }) }), error => ({ error: error.name })); return 1; };
  window.signIn = (allowed, extra = {}) => window.started(() => navigator.credentials.get({ ...extra, publicKey: { challenge: new Uint8Array(32).fill(7), timeout: 600000, rpId: location.hostname,
    ...(allowed ? { allowCredentials: [{ type: 'public-key', id: bytes(allowed), transports: ['usb'] }] } : {}), userVerification: 'preferred' } }));
  window.register = () => window.started(() => navigator.credentials.create({ publicKey: { challenge: new Uint8Array(32).fill(9), timeout: 600000,
    rp: { id: location.hostname, name: 'Shop' }, user: { id: new TextEncoder().encode('user-42'), name: 'ada@example.com', displayName: 'Ada' },
    pubKeyCredParams: [{ type: 'public-key', alg: -8 }, { type: 'public-key', alg: -7 }, { type: 'public-key', alg: -257 }], authenticatorSelection: { residentKey: 'required', userVerification: 'required' } } }));
  return 1;
})()`;

/** What a request of the page settled with, or `pending` when it had not within `ms`. */
const settledWithin = (ms: number) => `Promise.race([window.outcome, new Promise(resolve => setTimeout(() => resolve('pending'), ${ms}))])`;

/** A key pair as a password manager keeps one, the private key in PKCS #8. */
function keyPair() {
  const { privateKey, publicKey } = generateKeyPairSync('ec', { namedCurve: 'P-256' });
  return { privateKey: privateKey.export({ format: 'der', type: 'pkcs8' }).toString('base64url'), publicKey };
}

type Signed = { id: string; clientData: string; authenticatorData: string; signature: string; userHandle: string | null };
/** Whether the assertion is signed by `publicKey` for the page's challenge. */
function signedBy(signed: Signed, publicKey: ReturnType<typeof createPublicKey>): boolean {
  const clientData = Buffer.from(signed.clientData, 'base64url');
  expect(JSON.parse(clientData.toString()).type).toBe('webauthn.get');
  const data = Buffer.concat([Buffer.from(signed.authenticatorData, 'base64url'), new Bun.CryptoHasher('sha256').update(clientData).digest()]);
  return verify('sha256', data, publicKey, Buffer.from(signed.signature, 'base64url'));
}

real('a passkey request waits for the agent or a viewer, who sign in with a given passkey, make one or refuse it; every other request is refused at once', async () => {
  const { agent, owner, threadId, evaluate } = browserFixture;
  const command = (action: Record<string, unknown>, tabId?: string) => agent.call('browser.command', { threadId, ...(tabId ? { tabId } : {}), action: action as never });
  const passkey = (decision: string, requestId?: string, passkeys?: BrowserPasskey[]) => command({ kind: 'passkey', decision, ...(requestId ? { requestId } : {}), ...(passkeys ? { passkeys } : {}) });
  const requests = async () => ((await passkey('status')).value as { requests: BrowserPasskeyRequest[] }).requests;
  /** The request a page just made, once the core heard it. */
  const waiting = async (): Promise<BrowserPasskeyRequest> => {
    for (let i = 0; i < 100; i++) { const [request] = await requests(); if (request) return request; await Bun.sleep(30); }
    throw new Error('no passkey request reached the core');
  };
  /** No request waits any more, within a moment. */
  const none = async () => {
    for (let i = 0; i < 100 && (await requests()).length; i++) await Bun.sleep(30);
    expect(await requests()).toEqual([]);
  };
  const opened = await command({ kind: 'open', url: at('localhost') });
  const tabId = opened.tabId!;
  await evaluate(HELPERS, tabId);

  // A sign-in that names a security key: it waits, the tab and the agent see what it asks.
  const key = keyPair();
  const mine: BrowserPasskey = { credentialId: Buffer.from('credential-of-ada').toString('base64url'), rpId: 'localhost', privateKey: key.privateKey, userHandle: Buffer.from('user-7').toString('base64url') };
  await evaluate(`signIn(${JSON.stringify(mine.credentialId)})`, tabId);
  const signIn = await waiting();
  expect(signIn).toMatchObject({ tabId, kind: 'get', rpId: 'localhost', origin: at('localhost').slice(0, -1), allowed: [mine.credentialId] });
  expect(((await command({ kind: 'status' })).value as { tabs: Array<{ passkey?: BrowserPasskeyRequest }> }).tabs[0]!.passkey?.id).toBe(signIn.id);
  expect(await evaluate(settledWithin(500), tabId)).toBe('pending');
  // A second request while one waits is refused at once, as Chrome refuses it.
  expect(await evaluate(`navigator.credentials.get({ publicKey: { challenge: new Uint8Array(32) } }).then(() => 'resolved', error => error.name)`, tabId)).toBe('NotAllowedError');
  // A passkey of another site, or of another credential, is refused and the request still waits.
  const other = keyPair();
  expect(await thrown(passkey('use', signIn.id, [{ ...mine, rpId: 'example.com' }, { ...mine, credentialId: 'b3RoZXI', privateKey: other.privateKey }]))).toThrow(/none of the 2 passkeys given is for localhost/);
  expect(await thrown(passkey('create', signIn.id))).toThrow(/signs in: answer it with use or cancel/);
  expect((await requests()).map(request => request.id)).toEqual([signIn.id]);
  const used = await passkey('use', signIn.id, [{ ...mine, rpId: 'example.com' }, mine]);
  expect(used.value).toEqual({ ok: true, credentialId: mine.credentialId, rpId: 'localhost' });
  const signed = await evaluate('window.outcome', tabId) as Signed;
  expect(signed.id).toBe(mine.credentialId);
  expect(signed.userHandle).toBe(mine.userHandle!);
  expect(signedBy(signed, key.publicKey)).toBe(true);
  expect(signedBy(signed, other.publicKey)).toBe(false);
  expect(await requests()).toEqual([]);
  expect(await thrown(passkey('cancel', signIn.id))).toThrow(/no passkey request pk-[a-f0-9]{12} waits in this conversation/);

  // The lent passkey went with its answer: a frame's request, which never waits, finds no passkey again.
  const fromFrame = (allowed: string) => evaluate(`document.getElementById('frame').contentWindow.navigator.credentials.get({ publicKey: { challenge: new Uint8Array(32), allowCredentials: [{ type: 'public-key', id: Uint8Array.from(atob(${JSON.stringify(Buffer.from(allowed, 'base64url').toString('base64'))}), c => c.charCodeAt(0)), transports: ['usb'] }] } }).then(() => 'resolved', error => error.name)`, tabId);
  expect(await fromFrame(mine.credentialId)).toBe('NotAllowedError');
  // Autofill requests are refused at once too: nothing would ever show them.
  expect(await evaluate(`navigator.credentials.get({ mediation: 'conditional', publicKey: { challenge: new Uint8Array(32) } }).then(() => 'resolved', error => error.name)`, tabId)).toBe('NotAllowedError');

  // A registration: the agent gets the new passkey with its private key, then signs in with it where the site names no credential.
  await evaluate('register()', tabId);
  const registration = await waiting();
  expect(registration).toMatchObject({ kind: 'create', rpId: 'localhost', rpName: 'Shop', user: { name: 'ada@example.com', displayName: 'Ada' } });
  const made = (await passkey('create', registration.id)).value as { ok: true; passkey: BrowserMadePasskey };
  const registered = await evaluate('window.outcome', tabId) as { id: string; publicKey: string };
  expect(made.passkey).toMatchObject({ credentialId: registered.id, rpId: 'localhost', userHandle: Buffer.from('user-42').toString('base64url'), discoverable: true, rpName: 'Shop', userName: 'ada@example.com', userDisplayName: 'Ada' });
  const madePublic = createPublicKey(createPrivateKey({ key: Buffer.from(made.passkey.privateKey, 'base64url'), format: 'der', type: 'pkcs8' }));
  expect(madePublic.export({ format: 'der', type: 'spki' }).toString('base64url')).toBe(registered.publicKey);
  // The site listed Ed25519 first, yet the key is the ES256 one a password manager keeps.
  expect(madePublic.asymmetricKeyDetails).toEqual({ namedCurve: 'prime256v1' });
  await evaluate('signIn(null)', tabId);
  const discoverable = await waiting();
  expect(discoverable.allowed).toEqual([]);
  expect(await thrown(passkey('use', discoverable.id, [{ ...made.passkey, userHandle: undefined }]))).toThrow(/with the userHandle a sign-in that names no credential needs/);
  // A file that writes the site's name in capitals still signs: Chrome gets the request's own.
  expect((await passkey('use', discoverable.id, [{ ...made.passkey, rpId: 'LocalHost' }])).value).toMatchObject({ rpId: 'localhost' });
  const again = await evaluate('window.outcome', tabId) as Signed;
  expect(again.userHandle).toBe(made.passkey.userHandle!);
  expect(signedBy(again, madePublic)).toBe(true);

  // Cancelled by the agent, or by a viewer as closing Chrome's dialog would: the page hears the person's refusal.
  await evaluate('register()', tabId);
  await passkey('cancel', (await waiting()).id);
  expect(await evaluate('window.outcome', tabId)).toEqual({ error: 'NotAllowedError' });
  await evaluate(`signIn(${JSON.stringify(mine.credentialId)})`, tabId);
  const watched = await waiting();
  expect(await thrown(owner.call('browser.remotePasskeyCancel', { threadId, requestId: watched.id }))).toThrow(/subscribe to the active conversation/);
  await owner.call('threads.subscribe', { threadId });
  const changed = owner.next('browser.remoteChanged', event => event.threadId === threadId && !event.tabs[0]?.passkey, 10_000);
  await owner.call('browser.remotePasskeyCancel', { threadId, requestId: watched.id });
  await changed;
  expect(await evaluate('window.outcome', tabId)).toEqual({ error: 'NotAllowedError' });

  // The page giving up, or leaving, drops its request; nobody answering refuses it after the wait.
  await evaluate(`window.stopper = new AbortController(); signIn(${JSON.stringify(mine.credentialId)}, { signal: stopper.signal }); 1`, tabId);
  await waiting();
  await evaluate('stopper.abort()', tabId);
  expect(await evaluate('window.outcome', tabId)).toEqual({ error: 'AbortError' });
  await none();
  passkeyTimes.waitMs = 1500;
  try {
    await evaluate('register()', tabId);
    await waiting();
    expect(await evaluate(settledWithin(5000), tabId)).toEqual({ error: 'NotAllowedError' });
    expect(await requests()).toEqual([]);
  } finally { passkeyTimes.waitMs = 120_000; }
  await evaluate('register()', tabId);
  await waiting();
  // The new document can answer before Chrome reports it on the tab's own session.
  await command({ kind: 'navigate', url: at('127.0.0.1') }, tabId);
  await none();

  // Chrome ends a page's authenticators when any of its sessions detaches: a viewer's picture opens one, which ends once
  // nobody has looked for a while (`remote-drive.ts`). Requests still wait for an answer after, and frames are still refused.
  const detached: unknown[] = [];
  const send = Cdp.prototype.send;
  Cdp.prototype.send = function (this: Cdp, method: string, params?: Record<string, unknown>, sessionId?: string, timeoutMs?: number) {
    const sent = send.call(this, method, params, sessionId, timeoutMs);
    if (method === 'Target.detachFromTarget') void sent.then(() => detached.push(params?.sessionId), () => {});
    return sent;
  } as typeof send;
  try {
    await owner.call('browser.remoteFrame', { threadId, tabId, maxWidth: 300, quality: 40 });
    for (let waited = 0; !detached.length && waited < 30_000; waited += 100) await Bun.sleep(100);
  } finally { Cdp.prototype.send = send; }
  expect(detached).toHaveLength(1);
  await command({ kind: 'navigate', url: at('localhost', '/?back') }, tabId);
  await evaluate(HELPERS, tabId);
  expect(await fromFrame(mine.credentialId)).toBe('NotAllowedError');
  await evaluate(`signIn(${JSON.stringify(mine.credentialId)})`, tabId);
  await passkey('use', (await waiting()).id, [mine]);
  expect(signedBy(await evaluate('window.outcome', tabId) as Signed, key.publicKey)).toBe(true);

  // A sign-in window the page opens joins the conversation as a tab. A request of its first document waits when the core
  // adopted the window before that document began, and is refused at once otherwise; the next one waits and signs in like any other.
  await command({ kind: 'click', selector: '#pop' }, tabId);
  let popup: { tabId: string; url: string } | undefined;
  for (let i = 0; i < 100 && !popup; i++) {
    popup = ((await command({ kind: 'status' })).value as { tabs: Array<{ tabId: string; url: string }> }).tabs.find(tab => tab.url === at('localhost', '/popup'));
    if (!popup) await Bun.sleep(50);
  }
  expect(popup).toBeDefined();
  // Headless Chrome cuts the WebAuthn connection of some new windows: each of their requests then fails with NotSupportedError (`passkeys.ts`).
  const early = `Promise.race([window.early, new Promise(resolve => setTimeout(() => resolve('pending'), 3000))])`;
  const first = await evaluate(early, popup!.tabId) as string;
  expect(['NotAllowedError', 'NotSupportedError', 'pending']).toContain(first);
  if (first === 'pending') {
    const request = await waiting();
    expect(request.tabId).toBe(popup!.tabId);
    await passkey('cancel', request.id);
    expect(await evaluate(early, popup!.tabId)).toBe('NotAllowedError');
  }
  await evaluate(HELPERS, popup!.tabId);
  await evaluate(`signIn(${JSON.stringify(mine.credentialId)})`, popup!.tabId);
  const inWindow = await waiting();
  expect(inWindow.tabId).toBe(popup!.tabId);
  const answered = await passkey('use', inWindow.id, [mine]).then(() => 'used', (error: Error) => error.message);
  const outcome = await evaluate('window.outcome', popup!.tabId) as Signed | { error: string };
  if (answered === 'used') expect(signedBy(outcome as Signed, key.publicKey)).toBe(true);
  else expect(answered).toMatch(/failed with NotSupportedError/);
  await evaluate('window.close()', popup!.tabId);
  await command({ kind: 'close' }, tabId);
}, 120_000);

real('an action that leads to a passkey request ends with it waiting, a wait stops at a new one, and a key Chrome refuses refuses the request', async () => {
  const { agent, threadId, evaluate } = browserFixture;
  const command = (action: Record<string, unknown>, tabId?: string) => agent.call('browser.command', { threadId, ...(tabId ? { tabId } : {}), action: action as never });
  const requests = async () => ((await command({ kind: 'passkey', decision: 'status' })).value as { requests: BrowserPasskeyRequest[] }).requests;
  const tabId = (await command({ kind: 'open', url: at('localhost') })).tabId!;
  await evaluate(HELPERS, tabId);
  for (let run = 0; run < 3; run++) {
    // The click's own wait covers the server's answer and what the page does with it in the next 100 ms, decoding
    // included. A busy machine can fire the page's 40 ms timer later than that: the page's clock must show it, and
    // the click is made again.
    let request: BrowserPasskeyRequest | undefined;
    for (let click = 0; click < 5 && !request; click++) {
      await command({ kind: 'click', selector: '#fetching' }, tabId);
      [request] = await requests();
      if (request) break;
      let late: BrowserPasskeyRequest | undefined;
      for (let i = 0; i < 100 && !late; i++) { await Bun.sleep(30); [late] = await requests(); }
      expect(late?.kind).toBe('get');
      expect(await evaluate('window.decoding', tabId)).toBeGreaterThan(90);
      await command({ kind: 'passkey', decision: 'cancel', requestId: late!.id });
    }
    expect(request?.kind).toBe('get');
    await command({ kind: 'passkey', decision: 'cancel', requestId: request!.id });
    expect(await evaluate('window.outcome', tabId)).toEqual({ error: 'NotAllowedError' });
  }

  // A request the page makes during a wait ends it at once and names it.
  await evaluate('setTimeout(() => signIn(), 300); 1', tabId);
  const started = Date.now();
  expect(await thrown(command({ kind: 'wait', text: 'never shown', timeoutMs: 15_000 }, tabId))).toThrow(/stopped waiting: passkey request pk-[a-f0-9]{12} of the page waits for an answer/);
  expect(Date.now() - started).toBeLessThan(5000);
  // One that already waited holds back neither a wait nor what an action set off.
  expect(await thrown(command({ kind: 'wait', text: 'never shown', timeoutMs: 1500 }, tabId))).toThrow('wait timed out after 1500 ms');
  await command({ kind: 'click', selector: '#slow' }, tabId);
  expect(await evaluate('document.title', tabId)).toBe('loaded');

  // A key Chrome cannot take refuses the request rather than leave the page waiting with nobody to answer it.
  const [old] = await requests();
  await command({ kind: 'passkey', decision: 'cancel', requestId: old!.id });
  await evaluate('signIn("AAEC")', tabId);
  let broken: BrowserPasskeyRequest | undefined;
  for (let i = 0; i < 100 && !broken; i++) { [broken] = await requests(); if (!broken) await Bun.sleep(30); }
  expect(await thrown(command({ kind: 'passkey', decision: 'use', requestId: broken!.id, passkeys: [{ credentialId: 'AAEC', rpId: 'localhost', privateKey: 'AAAA' }] }))).toThrow(/Chrome refused the passkey given .*so passkey request pk-[a-f0-9]{12} was refused/);
  expect(await requests()).toEqual([]);
  expect(await evaluate('window.outcome', tabId)).toEqual({ error: 'NotAllowedError' });
  await command({ kind: 'close' }, tabId);
});

real('a page whose channel the core never took sees its requests refused by Chrome, as before', async () => {
  const { agent, threadId, evaluate } = browserFixture;
  const command = (action: Record<string, unknown>, tabId?: string) => agent.call('browser.command', { threadId, ...(tabId ? { tabId } : {}), action: action as never });
  // An inline script can lose the race with the core's channel claim on frameNavigated.
  // Install the page's wrapper at document start, after the core's script, on both loads.
  const url = at('localhost', '/wrapped');
  const send = Cdp.prototype.send;
  Cdp.prototype.send = async function (this: Cdp, method: string, params?: Record<string, unknown>, sessionId?: string, timeoutMs?: number) {
    if (method === 'Page.navigate' && params?.url === url) {
      await send.call(this, 'Page.addScriptToEvaluateOnNewDocument', { source: `(() => {
        const own = CredentialsContainer.prototype.get;
        CredentialsContainer.prototype.get = function (options) { return own.call(this, options); };
      })()` }, sessionId);
    }
    return send.call(this, method, params, sessionId, timeoutMs);
  } as typeof send;
  let tabId: string;
  try { tabId = (await command({ kind: 'open', url })).tabId!; }
  finally { Cdp.prototype.send = send; }
  for (let run = 0; run < 2; run++) {
    if (run) await command({ kind: 'history', direction: 'reload' }, tabId);
    await evaluate(HELPERS, tabId);
    await evaluate('signIn()', tabId);
    expect(await evaluate(settledWithin(9000), tabId)).toEqual({ error: 'NotAllowedError' });
    expect(((await command({ kind: 'passkey', decision: 'status' })).value as { requests: unknown[] }).requests).toEqual([]);
  }
  await command({ kind: 'close' }, tabId);
}, 60_000);

test('a request counts only for the origin Chrome gives its page, and is refused by the page\'s own timeout when that comes sooner', () => {
  const heard = { n: 1, kind: 'get', origin: 'https://accounts.example', rpId: 'example', allowed: [], timeoutMs: 0 };
  // A page that took the channel's key can say it is any site: its word is checked against its real origin.
  expect(passkeyRequestOf(heard, 'https://shop.test', 'browser:a')).toBeNull();
  expect(passkeyRequestOf({ ...heard, rpId: 'other.example' }, 'https://accounts.example', 'browser:a')).toBeNull();
  expect(passkeyRequestOf(heard, 'https://accounts.example', 'browser:a', 1000)).toMatchObject({ kind: 'get', rpId: 'example', origin: 'https://accounts.example', since: 1000, until: 1000 + passkeyTimes.waitMs });
  expect(passkeyRequestOf({ ...heard, timeoutMs: 30_000 }, 'https://accounts.example', 'browser:a', 1000)?.until).toBe(31_000);
});
