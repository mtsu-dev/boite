import { expect, spyOn, test } from 'bun:test';
import { generateKeyPairSync } from 'node:crypto';
import { existsSync, mkdirSync, readFileSync, statSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { AGENT_ENV, browserActionError, type BrowserPasskey, type BrowserPasskeyRequest } from '@boite/contracts';
import { runCli } from '../src/cli.ts';
import { passkeysIn, requestLines, vaultPasskey } from '../src/browser-passkey-cli.ts';
import { echoThread, startTestCore } from './harness.ts';

const pkcs8 = () => generateKeyPairSync('ec', { namedCurve: 'P-256' }).privateKey.export({ format: 'der', type: 'pkcs8' }).toString('base64url');
const GUID = '6f2b1a3c-0d4e-4f5a-8b6c-7d8e9fa0b1c2';

/** A vault item as `bw get item` prints it: one passkey Bitwarden made (a GUID id), one it imported (`b64.`). */
const item = (key: string) => ({
  object: 'item', name: 'Shop', login: { username: 'ada@example.com', fido2Credentials: [
    { credentialId: GUID, keyType: 'public-key', keyAlgorithm: 'ECDSA', keyCurve: 'P-256', keyValue: key, rpId: 'shop.example', userHandle: 'dXNlci03', counter: '4', discoverable: 'true', creationDate: '2026-12-01T00:00:00.000Z' },
    { credentialId: 'b64.AAECAwQFBgcICQ', keyType: 'public-key', keyAlgorithm: 'ECDSA', keyCurve: 'P-256', keyValue: key, rpId: 'other.example', counter: '0', discoverable: 'false', creationDate: '2026-12-01T00:00:00.000Z' },
  ] },
});

test('passkeys are read from a vault item, an export or a list, and a made one is written in the vault\'s shape that reads back the same', () => {
  const key = pkcs8();
  const fromItem = passkeysIn(item(key));
  expect(fromItem).toEqual([
    { credentialId: Buffer.from(GUID.replace(/-/g, ''), 'hex').toString('base64url'), rpId: 'shop.example', privateKey: key, userHandle: 'dXNlci03', signCount: 4 },
    { credentialId: 'AAECAwQFBgcICQ', rpId: 'other.example', privateKey: key },
  ]);
  expect(passkeysIn({ encrypted: false, items: [item(key)] })).toEqual(fromItem);
  expect(passkeysIn([item(key)])).toEqual(fromItem);
  expect(passkeysIn(item(key).login.fido2Credentials)).toEqual(fromItem);
  expect(passkeysIn({ name: 'no passkey', login: { username: 'ada' } })).toEqual([]);

  const made = vaultPasskey({ credentialId: Buffer.alloc(32, 1).toString('base64url'), rpId: 'shop.example', privateKey: key, userHandle: 'dXNlci00Mg', signCount: 1, discoverable: true, rpName: 'Shop', userName: 'ada@example.com', userDisplayName: 'Ada' }, new Date('2026-12-18T10:00:00Z'));
  expect(made).toEqual({
    credentialId: `b64.${Buffer.alloc(32, 1).toString('base64url')}`, keyType: 'public-key', keyAlgorithm: 'ECDSA', keyCurve: 'P-256', keyValue: key, rpId: 'shop.example',
    rpName: 'Shop', userHandle: 'dXNlci00Mg', userName: 'ada@example.com', userDisplayName: 'Ada', counter: '1', discoverable: 'true', creationDate: '2026-12-18T10:00:00.000Z',
  });
  expect(passkeysIn(made)).toEqual([{ credentialId: Buffer.alloc(32, 1).toString('base64url'), rpId: 'shop.example', privateKey: key, userHandle: 'dXNlci00Mg', signCount: 1 }]);
  // Sixteen bytes are a GUID, as the vault's own passkeys have.
  expect(vaultPasskey({ credentialId: Buffer.from(GUID.replace(/-/g, ''), 'hex').toString('base64url'), rpId: 'a.example', privateKey: key, discoverable: false }).credentialId).toBe(GUID);
});

test('browser passkey lists what waits, signs in with the site\'s passkeys of a file, writes a made one only to a new private file and never prints a key', async () => {
  const harness = await startTestCore();
  const owner = await harness.connect();
  try {
    const { threadId } = await echoThread(harness, owner);
    const key = pkcs8();
    const signIn: BrowserPasskeyRequest = { id: 'pk-0123456789ab', tabId: 'browser:test', kind: 'get', rpId: 'shop.example', origin: 'https://shop.example', since: Date.now(), until: Date.now() + 120_000, allowed: ['AAEC'] };
    const register: BrowserPasskeyRequest = { id: 'pk-ba9876543210', tabId: 'browser:test', kind: 'create', rpId: 'shop.example', origin: 'https://shop.example', since: Date.now(), until: Date.now() + 120_000, user: { name: 'ada@example.com', displayName: 'Ada' }, rpName: 'Shop' };
    let requests = [signIn, register];
    const sent: Array<{ decision: string; requestId?: string; passkeys?: BrowserPasskey[] }> = [];
    // The CLI's own work: the core's answer is tested with a real browser in browser-passkeys.test.ts.
    spyOn(harness.core.browser, 'command').mockImplementation(async request => {
      const action = request.action as { kind: string; decision: string; requestId?: string; passkeys?: BrowserPasskey[] };
      if (action.kind === 'snapshot') return { tabId: 'browser:test', value: { text: '- button "Sign in" [ref=e1]' } };
      if (action.kind === 'click') return { tabId: 'browser:test', value: { ok: true } };
      if (action.kind !== 'passkey') throw new Error(`unexpected ${action.kind}`);
      if (action.decision === 'status') return { value: { requests } };
      sent.push(action);
      if (action.decision === 'use') return { tabId: 'browser:test', value: { ok: true, credentialId: action.passkeys![0]!.credentialId, rpId: 'shop.example' } };
      if (action.decision === 'create' && action.requestId === 'pk-0000000000ff') throw new Error('passkey request pk-0000000000ff no longer waits');
      if (action.decision === 'create') return { tabId: 'browser:test', value: { ok: true, passkey: { credentialId: 'AAECAwQFBgcICQoLDA0ODxAREhM', rpId: 'shop.example', privateKey: key, userHandle: 'dXNlci00Mg', signCount: 0, discoverable: true, rpName: 'Shop', userName: 'ada@example.com', userDisplayName: 'Ada' } } };
      return { tabId: 'browser:test', value: { ok: true, cancelled: true } };
    });
    const cwd = join(harness.dataDir, 'work'); mkdirSync(cwd);
    const run = async (args: string[], json = false) => {
      let out = '', error = '';
      const code = await runCli(['browser', ...args, ...(json ? ['--json'] : [])], { cwd,
        env: { [AGENT_ENV.threadId]: threadId, [AGENT_ENV.coreUrl]: harness.url, [AGENT_ENV.token]: harness.core.agents.tokenFor(threadId) },
        out: text => out += text, err: text => error += text });
      return { code, out, error };
    };

    const status = await run(['passkey']);
    expect(status.code).toBe(0);
    expect(status.out).toContain('pk-0123456789ab  sign-in to shop.example naming 1 passkey: AAEC');
    expect(status.out).toContain('boite browser passkey use pk-0123456789ab <vault item json|->, or boite browser passkey cancel pk-0123456789ab');
    expect(status.out).toContain('pk-ba9876543210  new passkey for ada@example.com at Shop (shop.example)');
    // An action that led the page to ask names the request, even with -q.
    const clicked = await run(['click', '-q', '@e1']);
    expect(clicked.out).toContain('the page asks for a passkey; nobody sees a dialog, so it waits for you:');
    expect(clicked.out).toContain('boite browser passkey create pk-ba9876543210 <new file>');
    // And so does a step of a script.
    writeFileSync(join(cwd, 'steps.js'), "await page.click('@e1');");
    expect((await run(['run', 'steps.js'])).out).toContain('boite browser passkey create pk-ba9876543210 <new file>');

    writeFileSync(join(cwd, 'item.json'), JSON.stringify(item(key)));
    const used = await run(['passkey', 'use', 'pk-0123456789ab', 'item.json']);
    expect(used.code).toBe(0);
    expect(used.out).toContain('✓ Signed in to shop.example with passkey');
    // Only the passkeys of the request's site leave the CLI.
    expect(sent.at(-1)!.passkeys!.map(passkey => passkey.rpId)).toEqual(['shop.example']);
    expect(used.out).not.toContain(key);
    writeFileSync(join(cwd, 'elsewhere.json'), JSON.stringify(item(key).login.fido2Credentials.slice(1)));
    const elsewhere = await run(['passkey', 'use', 'pk-0123456789ab', 'elsewhere.json']);
    expect(elsewhere.code).not.toBe(0);
    expect(elsewhere.error).toContain('none of the 1 passkeys in elsewhere.json is for shop.example (they are for other.example)');
    expect(elsewhere.error).not.toContain(key);

    expect((await run(['passkey', 'create', 'pk-ba9876543210', '-'])).code).not.toBe(0);
    const made = await run(['passkey', 'create', 'pk-ba9876543210', 'new.json'], true);
    expect(made.code).toBe(0);
    expect(made.out).not.toContain(key);
    const path = join(cwd, 'new.json');
    expect(JSON.parse(made.out)).toMatchObject({ ok: true, path, passkey: { credentialId: 'b64.AAECAwQFBgcICQoLDA0ODxAREhM', rpId: 'shop.example', userName: 'ada@example.com' } });
    expect(JSON.parse(readFileSync(path, 'utf8')).keyValue).toBe(key);
    // Windows has no mode bits: the file takes its folder's access rules there.
    if (process.platform !== 'win32') expect(statSync(path).mode & 0o777).toBe(0o600);
    // A file that cannot be made refuses before the site makes a passkey whose key it would lose.
    const creates = sent.length;
    const again = await run(['passkey', 'create', 'pk-ba9876543210', 'new.json']);
    expect(again.code).not.toBe(0);
    expect(again.error).toContain('(EEXIST); passkey request pk-ba9876543210 still waits');
    expect(JSON.parse(readFileSync(path, 'utf8')).keyValue).toBe(key);
    expect((await run(['passkey', 'create', 'pk-ba9876543210', 'missing/new.json'])).error).toContain('(ENOENT)');
    expect(sent.length).toBe(creates);
    // An answer that failed leaves no file behind.
    expect((await run(['passkey', 'create', 'pk-0000000000ff', 'failed.json'])).code).not.toBe(0);
    expect(existsSync(join(cwd, 'failed.json'))).toBe(false);

    expect((await run(['passkey', 'cancel', 'pk-ba9876543210'])).out).toContain('✓ Refused pk-ba9876543210');
    expect(sent.at(-1)).toEqual({ kind: 'passkey', decision: 'cancel', requestId: 'pk-ba9876543210' } as never);
    expect((await run(['passkey', 'cancel', 'nope'])).code).not.toBe(0);
    requests = [];
    expect((await run(['passkey', 'status'])).out).toContain('no passkey request waits in this conversation');
    expect((await run(['help'])).out).toContain('passkey use <id> <file|->');
  } finally { owner.close(); await harness.stop(); }
});

test('a waiting request says how long it has left, until the page\'s own timeout when that comes first', () => {
  const since = Date.parse('2026-12-18T10:00:00Z');
  const request: BrowserPasskeyRequest = { id: 'pk-0123456789ab', tabId: 'browser:a', kind: 'get', rpId: 'shop.example', origin: 'https://shop.example', since, until: since + 120_000, allowed: [] };
  expect(requestLines({ ...request, until: since + 60_000 }, since + 30_000)[1]).toBe('  from https://shop.example in browser:a; refused in 30 s without an answer');
  expect(requestLines(request, since + 30_000)).toEqual([
    'pk-0123456789ab  sign-in to shop.example with any of its passkeys',
    '  from https://shop.example in browser:a; refused in 90 s without an answer',
    '  boite browser passkey use pk-0123456789ab <vault item json|->, or boite browser passkey cancel pk-0123456789ab',
  ]);
});

test('a passkey action names a request of status, and gives passkeys only to use, each with a site and a key in base64url', () => {
  const passkey = { credentialId: 'AAEC', rpId: 'shop.example', privateKey: 'MIGH' };
  expect(browserActionError({ kind: 'passkey', decision: 'status' })).toBeNull();
  expect(browserActionError({ kind: 'passkey', decision: 'status', requestId: 'pk-0123456789ab' })).toBe('browser passkey status takes no request');
  expect(browserActionError({ kind: 'passkey', decision: 'cancel', requestId: 'pk-0123456789ab' })).toBeNull();
  expect(browserActionError({ kind: 'passkey', decision: 'cancel', requestId: '../x' })).toBe('requestId must come from browser passkey status');
  expect(browserActionError({ kind: 'passkey', decision: 'create', requestId: 'pk-0123456789ab', passkeys: [passkey] })).toBe('passkeys go with browser passkey use');
  expect(browserActionError({ kind: 'passkey', decision: 'use', requestId: 'pk-0123456789ab', passkeys: [passkey] })).toBeNull();
  expect(browserActionError({ kind: 'passkey', decision: 'use', requestId: 'pk-0123456789ab', passkeys: [] })).toBe('browser passkey use needs 1 to 20 passkeys');
  expect(browserActionError({ kind: 'passkey', decision: 'use', requestId: 'pk-0123456789ab', passkeys: [{ ...passkey, privateKey: 'not base64!' }] })).toBe('a passkey privateKey must be its PKCS #8 key in base64url');
  expect(browserActionError({ kind: 'passkey', decision: 'use', requestId: 'pk-0123456789ab', passkeys: [{ ...passkey, rpId: '' }] })).toBe('a passkey needs the rpId of its site');
  expect(browserActionError({ kind: 'passkey', decision: 'use', requestId: 'pk-0123456789ab', passkeys: [{ ...passkey, signCount: -1 }] })).toBe('a passkey signCount must be an integer from 0 to 4294967295');
  expect(browserActionError({ kind: 'passkey', decision: 'open' as 'use', requestId: 'pk-0123456789ab' })).toBe('browser passkey must be status, cancel, use or create');
});
