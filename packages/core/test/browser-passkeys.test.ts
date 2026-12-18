import { afterAll, beforeAll, expect } from 'bun:test';
import { Cdp } from '../src/browser/cdp.ts';
import { createBrowserFixture } from './browser/fixture.ts';

const browserFixture = createBrowserFixture();
const { real } = browserFixture;

/**
 * A sign-in page that asks for a passkey, as Microsoft's does after the email:
 * a credential it knows the id of, on a phone or this computer, with a wait of
 * ten minutes. `localhost` is a secure context and a valid relying party.
 */
const SIGN_IN = `<!doctype html><title>Passkey</title>
<button id="pop" onclick="window.open('/popup', 'signin', 'width=400,height=300')">Sign in in a window</button>`;

/** A sign-in window that asks for a passkey from its first script, before the core could have adopted it as a tab. */
const POPUP = `<!doctype html><title>Popup</title><script>
window.early = navigator.credentials.get({ publicKey: { challenge: new Uint8Array(32), timeout: 600000, rpId: location.hostname,
  allowCredentials: [{ type: 'public-key', id: new Uint8Array(16), transports: ['internal', 'hybrid'] }] } }).then(() => 'resolved', error => error.name);
</script>`;

let site: ReturnType<typeof Bun.serve>;
beforeAll(() => {
  site = Bun.serve({ port: 0, hostname: '127.0.0.1', fetch: request => {
    const path = new URL(request.url).pathname;
    if (path === '/') return new Response(SIGN_IN, { headers: { 'content-type': 'text/html' } });
    if (path === '/popup') return new Response(POPUP, { headers: { 'content-type': 'text/html' } });
    return new Response('missing', { status: 404 });
  } });
});
afterAll(() => site.stop(true));
const at = (host: string, path = '/') => `http://${host}:${site.port}${path}`;

/** What each WebAuthn call of a page settled with, or `pending` when it had not within 5 s. */
const PROBE = `(async () => {
  const challenge = new Uint8Array(32), timeout = 600000, rpId = location.hostname;
  const user = { id: new Uint8Array(8), name: 'ada@example.com', displayName: 'Ada' };
  const pubKeyCredParams = [{ type: 'public-key', alg: -7 }, { type: 'public-key', alg: -257 }];
  const calls = {
    known: () => navigator.credentials.get({ publicKey: { challenge, timeout, rpId, allowCredentials: [{ type: 'public-key', id: new Uint8Array(16), transports: ['internal', 'hybrid'] }] } }),
    securityKey: () => navigator.credentials.get({ publicKey: { challenge, timeout, rpId, allowCredentials: [{ type: 'public-key', id: new Uint8Array(16), transports: ['usb', 'nfc', 'ble'] }], userVerification: 'discouraged' } }),
    discoverable: () => navigator.credentials.get({ publicKey: { challenge, timeout, rpId, userVerification: 'required' } }),
    create: () => navigator.credentials.create({ publicKey: { challenge, timeout, rp: { id: rpId, name: 'Shop' }, user, pubKeyCredParams } }),
    createKey: () => navigator.credentials.create({ publicKey: { challenge, timeout, rp: { id: rpId, name: 'Shop' }, user, pubKeyCredParams,
      authenticatorSelection: { authenticatorAttachment: 'cross-platform', residentKey: 'discouraged', userVerification: 'discouraged' } } }),
  };
  const settled = {};
  for (const [name, call] of Object.entries(calls)) {
    const started = performance.now();
    const outcome = await Promise.race([call().then(credential => 'resolved ' + credential?.type, error => error.name), new Promise(resolve => setTimeout(() => resolve('pending'), 5000))]);
    settled[name] = { outcome, ms: Math.round(performance.now() - started) };
  }
  return settled;
})()`;

type Settled = Record<string, { outcome: string; ms: number }>;
const refused = (settled: Settled, answers = ['NotAllowedError']) => {
  for (const { outcome, ms } of Object.values(settled)) {
    expect(answers).toContain(outcome);
    expect(ms).toBeLessThan(2000);
  }
  expect(Object.keys(settled)).toHaveLength(5);
};

real('a passkey request fails at once with NotAllowedError, so a sign-in offers its other ways, and no credential is ever made', async () => {
  const { agent, owner, threadId, evaluate, harness } = browserFixture;
  const unrefused: string[] = [];
  const record = harness.core.logs.record.bind(harness.core.logs);
  harness.core.logs.record = (level, message, context = {}, at) => { if (context.event === 'browser.passkeys-unrefused') unrefused.push(message); record(level, message, context, at); };
  const command = (action: Record<string, unknown>, tabId?: string) =>
    agent.call('browser.command', { threadId, ...(tabId ? { tabId } : {}), action: action as never });
  const opened = await command({ kind: 'open', url: at('localhost') });
  refused(await evaluate(PROBE, opened.tabId) as Settled);
  // Chrome ends the refusal when any session of the page detaches: a viewer's picture opens one, which ends once nobody
  // has looked for a while (`remote-drive.ts`). The probe runs once Chrome answered that session's detach.
  const detached: unknown[] = [];
  const send = Cdp.prototype.send;
  Cdp.prototype.send = function (this: Cdp, method: string, params?: Record<string, unknown>, sessionId?: string, timeoutMs?: number) {
    const sent = send.call(this, method, params, sessionId, timeoutMs);
    if (method === 'Target.detachFromTarget') void sent.then(() => detached.push(params?.sessionId), () => {});
    return sent;
  } as typeof send;
  try {
    await owner.call('threads.subscribe', { threadId });
    await owner.call('browser.remoteFrame', { threadId, tabId: opened.tabId, maxWidth: 300, quality: 40 });
    for (let waited = 0; !detached.length && waited < 30_000; waited += 100) await Bun.sleep(100);
  } finally { Cdp.prototype.send = send; }
  expect(detached).toHaveLength(1);
  refused(await evaluate(PROBE, opened.tabId) as Settled);
  // Another site runs in another renderer process: the page it moves to is refused too.
  await command({ kind: 'open', url: at('127.0.0.1') }, opened.tabId);
  await command({ kind: 'open', url: at('localhost', '/?back') }, opened.tabId);
  refused(await evaluate(PROBE, opened.tabId) as Settled);
  // A sign-in window the page opens joins the conversation as a tab, held before its first request: refused from its start.
  await command({ kind: 'click', selector: '#pop' }, opened.tabId);
  let popup: { tabId: string; url: string } | undefined;
  for (let i = 0; i < 100 && !popup; i++) {
    popup = ((await command({ kind: 'status' })).value as { tabs: Array<{ tabId: string; url: string }> }).tabs.find(tab => tab.url === at('localhost', '/popup'));
    if (!popup) await Bun.sleep(50);
  }
  expect(popup).toBeDefined();
  // Headless Chrome cuts the WebAuthn connection of some new windows, with or without the refusal: each of their requests
  // then fails with NotSupportedError, as fast (`passkeys.ts`). Nothing waits either way.
  const answers = ['NotAllowedError', 'NotSupportedError'];
  expect(answers).toContain(await evaluate(`Promise.race([window.early, new Promise(resolve => setTimeout(() => resolve('pending'), 5000))])`, popup!.tabId) as string);
  refused(await evaluate(PROBE, popup!.tabId) as Settled, answers);
  // The window's page closing ends the session that held it with the tab's own: nothing is left to refuse.
  await evaluate('window.close()', popup!.tabId);
  await command({ kind: 'close' }, opened.tabId);
  await Bun.sleep(300);
  expect(unrefused).toEqual([]);
}, 120_000);
