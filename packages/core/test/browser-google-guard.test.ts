import { expect, spyOn, test } from 'bun:test';
import { generateKeyPairSync, sign } from 'node:crypto';
import type { BrowserAction } from '@boite/contracts';
import { Cdp } from '../src/browser/cdp.ts';
import { refuseConsolePicture, throwWithoutGoogleClient, withoutGoogleClient } from '../src/browser/google-guard.ts';
import { createBrowserFixture } from './browser/fixture.ts';
import { thrown } from './settle.ts';

const browserFixture = createBrowserFixture();

/** Made up, in the shape Google's console shows a Desktop client. */
const ID = '123456789012-guardtest0000001.apps.googleusercontent.com';
const SECRET = 'GOCSPX-guard-test-only-000001';

test('a browser reply reaches the agent without a Google client ID or secret, wherever the page put them', () => {
  const reply = {
    ok: true,
    text: `Client ID ${ID}\nClient secret ${SECRET}`,
    tabs: [{ title: 'Credentials', url: `https://console.cloud.google.com/auth/clients/${ID}` }],
    nested: { lines: ['nothing here', SECRET], count: 2, empty: null },
  };
  const shown = withoutGoogleClient(reply);
  const text = JSON.stringify(shown);
  expect(text).not.toContain(SECRET);
  expect(text).not.toContain(ID);
  expect(shown.text).toBe('Client ID [redacted client ID]\nClient secret [redacted client secret]');
  expect(shown.nested).toEqual({ lines: ['nothing here', '[redacted client secret]'], count: 2, empty: null });
  // A reply without one is the same reply.
  expect(withoutGoogleClient({ text: 'Gmail API enabled' })).toEqual({ text: 'Gmail API enabled' });
});

test('a failed command names no client secret, and a picture of the console is refused', async () => {
  let caught: unknown = null;
  try { throwWithoutGoogleClient(new Error(`no element shows ${SECRET}`)); } catch (error) { caught = error; }
  expect((caught as Error).message).toBe('no element shows [redacted client secret]');
  expect(await thrown(Promise.resolve().then(() => refuseConsolePicture('https://console.cloud.google.com/auth/clients')))).toThrow('Google Cloud console');
  expect(await thrown(Promise.resolve().then(() => refuseConsolePicture('https://console.developers.google.com/')))).toThrow('browser snapshot');
  expect(() => refuseConsolePicture('https://mail.google.com/')).not.toThrow();
  expect(() => refuseConsolePicture('not a url')).not.toThrow();
});

/**
 * A self-signed certificate made here, so no key is kept in the repository:
 * google.com is on Chromium's HSTS preload list, so the console's pages are
 * reached over HTTPS only, and the test browser ignores certificate errors.
 */
function selfSignedTls(): { key: string; cert: string } {
  const der = (tag: number, ...parts: Uint8Array[]) => {
    const body = Buffer.concat(parts);
    const length = body.length < 128 ? [body.length] : body.length < 256 ? [0x81, body.length] : [0x82, body.length >> 8, body.length & 255];
    return Buffer.concat([Buffer.from([tag, ...length]), body]);
  };
  const oid = (...bytes: number[]) => der(0x06, Buffer.from(bytes));
  const name = der(0x30, der(0x31, der(0x30, oid(0x55, 0x04, 0x03), der(0x0c, Buffer.from('boite test')))));
  const time = (at: Date) => der(0x17, Buffer.from(`${at.toISOString().slice(2, 19).replace(/[-:T]/g, '')}Z`));
  // ecdsa-with-SHA256
  const algorithm = der(0x30, oid(0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x02));
  const { privateKey, publicKey } = generateKeyPairSync('ec', { namedCurve: 'prime256v1' });
  const tbs = der(0x30,
    der(0xa0, der(0x02, Buffer.from([2]))),
    der(0x02, Buffer.from([1])),
    algorithm, name,
    der(0x30, time(new Date(Date.now() - 86_400_000)), time(new Date(Date.now() + 86_400_000))),
    name, publicKey.export({ type: 'spki', format: 'der' }));
  const signature = sign('sha256', tbs, privateKey);
  const cert = der(0x30, tbs, algorithm, der(0x03, Buffer.from([0]), signature));
  const pem = (label: string, bytes: Buffer) => `-----BEGIN ${label}-----\n${bytes.toString('base64').match(/.{1,64}/g)!.join('\n')}\n-----END ${label}-----\n`;
  return { key: privateKey.export({ type: 'pkcs8', format: 'pem' }) as string, cert: pem('CERTIFICATE', cert) };
}

const TICKING = '<title>Ticking</title><div id=box style="width:80px;height:80px;background:red;position:absolute"></div><script>let x=0;setInterval(()=>{x=(x+7)%600;box.style.left=x+"px"},100)</script>';

// The console's hosts are mapped to a local HTTPS site: the agent's tab runs in a stand-in for the desktop app's webview.
browserFixture.real('no picture of a Google Cloud console page reaches the agent: no screenshot, no take started there, none that passed through one', async () => {
  const site = Bun.serve({ hostname: '127.0.0.1', port: 0, tls: selfSignedTls(), fetch: () => new Response(TICKING, { headers: { 'content-type': 'text/html' } }) });
  const host = await browserFixture.fakeHost('shell', ['--host-resolver-rules=MAP console.cloud.google.com 127.0.0.1, MAP console.developers.google.com 127.0.0.1', '--ignore-certificate-errors']);
  // While `late` is a list, pictures wait in it: a busy encoder sends those of a page once the tab has left it.
  let late: (() => void)[] | null = null;
  const on = Cdp.prototype.on;
  const pictures = spyOn(Cdp.prototype, 'on').mockImplementation(function (this: Cdp, method, listener) {
    return on.call(this, method, method !== 'Page.screencastFrame' ? listener : (...picture) => {
      if (late) late.push(() => listener(...picture)); else listener(...picture);
    });
  });
  try {
    await host.app.call('browser.hostAttach', {});
    const { agent, threadId } = browserFixture;
    const command = (action: BrowserAction) => agent.call('browser.command', { threadId, action });
    const page = browserFixture.url('/ticking?hz=10');
    const cloud = `https://console.cloud.google.com:${site.port}/auth/clients`;
    const developers = `https://console.developers.google.com:${site.port}/`;
    await command({ kind: 'open', url: page, reuse: true });
    expect((await command({ kind: 'screenshot' })).screenshot?.mime).toBe('image/png');
    for (const consolePage of [cloud, developers]) {
      await command({ kind: 'navigate', url: consolePage });
      expect(await thrown(command({ kind: 'screenshot' }))).toThrow('Google Cloud console');
      expect(await thrown(command({ kind: 'recording-start' }))).toThrow('Google Cloud console');
    }
    // A take started elsewhere that went through the console, back on the first page when it stops.
    await command({ kind: 'navigate', url: page });
    await command({ kind: 'recording-start' });
    await Bun.sleep(500);
    await command({ kind: 'navigate', url: cloud });
    await Bun.sleep(1000);
    await command({ kind: 'navigate', url: page });
    await Bun.sleep(500);
    expect(await thrown(command({ kind: 'recording-stop' }))).toThrow('Google Cloud console');
    expect(await thrown(command({ kind: 'recording-stop' }))).toThrow('no browser recording has started');
    // The same when every picture of the console comes after the tab left it.
    await command({ kind: 'recording-start' });
    late = [];
    await command({ kind: 'navigate', url: cloud });
    await Bun.sleep(1000);
    await command({ kind: 'navigate', url: page });
    const delayed = late; late = null;
    for (const deliver of delayed) deliver();
    await Bun.sleep(500);
    expect(await thrown(command({ kind: 'recording-stop' }))).toThrow('Google Cloud console');
    // One that stops on the console.
    await command({ kind: 'recording-start' });
    await Bun.sleep(500);
    await command({ kind: 'navigate', url: developers });
    expect(await thrown(command({ kind: 'recording-stop' }))).toThrow('Google Cloud console');
    // One the agent never stopped: the next start says it was thrown away, once.
    await command({ kind: 'navigate', url: page });
    await command({ kind: 'recording-start' });
    await command({ kind: 'navigate', url: cloud });
    await Bun.sleep(1000);
    await command({ kind: 'navigate', url: page });
    expect(await thrown(command({ kind: 'recording-start' }))).toThrow('the recording was thrown away');
    // A take that never shows the console is kept, as before.
    await command({ kind: 'navigate', url: page });
    await command({ kind: 'recording-start' });
    await Bun.sleep(1000);
    const { recording, tabId } = await command({ kind: 'recording-stop' });
    expect(recording!.frames).toBeGreaterThan(0);
    // Finished, it outlives a visit to the console.
    await command({ kind: 'navigate', url: cloud });
    expect((await agent.call('browser.command', { threadId, tabId, action: { kind: 'recording-read', recordingId: recording!.id, offset: 0, maxBytes: 1024 } })).value).toMatchObject({ nextOffset: 1024 });
    await agent.call('browser.command', { threadId, tabId, action: { kind: 'recording-discard', recordingId: recording!.id } });
  } finally { pictures.mockRestore(); await host.close(); site.stop(true); }
}, 150_000);

browserFixture.real('the client file Google\'s console downloads is sealed: no agent reads it or its name, and only the core takes it, once', async () => {
  const file = JSON.stringify({ web: { client_id: ID, client_secret: SECRET, redirect_uris: ['http://127.0.0.1:49152/callback'] } });
  const site = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch: () => new Response(file, { headers: { 'content-type': 'application/json', 'content-disposition': `attachment; filename="client_secret_${ID}.json"` } }) });
  try {
    const { harness, agent, threadId } = browserFixture;
    const command = (action: BrowserAction) => agent.call('browser.command', { threadId, action });
    const opened = await command({ kind: 'open', url: `http://127.0.0.1:${site.port}/client.json` });
    const id = opened.downloads![0]!.id;
    const done = await command({ kind: 'download-wait', downloadId: id });
    expect(done.value).toMatchObject({ state: 'done', name: 'client_secret_[redacted client ID].json' });
    expect(JSON.stringify([opened, done, await command({ kind: 'downloads' })])).not.toContain(ID);
    expect(await thrown(command({ kind: 'download-read', downloadId: id, offset: 0 }))).toThrow('holds a Google OAuth client, which no agent reads');
    const taken = harness.core.browser.takeDownload(threadId, id, 64 * 1024);
    expect(new TextDecoder().decode(taken)).toBe(file);
    expect(await thrown(command({ kind: 'download-read', downloadId: id, offset: 0 }))).toThrow('no download');
    expect(() => harness.core.browser.takeDownload(threadId, id, 64 * 1024)).toThrow('no download');
  } finally { site.stop(true); }
}, 60_000);
