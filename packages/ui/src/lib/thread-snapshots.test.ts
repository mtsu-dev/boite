import { afterEach, expect, onTestFinished, test, vi } from 'vitest';
import type { Message, Thread } from '@boite/contracts';
import { MemorySnapshotDb, SNAPSHOT_BYTES, SNAPSHOT_THREADS, SNAPSHOT_TOTAL, STARTUP_LIST_BYTES, ThreadSnapshots, deviceScope, setThreadSnapshots, threadSnapshots, tokenScope, transcriptKey } from './thread-snapshots';
import { snapshotPayload } from './store/snapshot-payload';
import { readEnvironments, removeEnvironment, revokeDeviceKey, revokeEnvironment, upsertEnvironment } from './endpoint-env';
import { deviceKey } from './device-key';
import { storeEndpoint } from './endpoint-storage';

afterEach(() => { setThreadSnapshots(undefined); localStorage.clear(); });

function message(id: string, text: string, extra: Partial<Message> = {}): Message {
  return { id, threadId: 't', turnId: `turn-${id}`, role: 'assistant', createdAt: 1, parts: [{ type: 'text', text }], ...extra } as Message;
}

function thread(id: string, text = 'hello from the machine', extra: Partial<Thread> = {}): Thread {
  return { id, projectId: 'p', title: id, status: 'idle', createdAt: 1, messages: [message(`${id}-m1`, text)], turns: [], commands: [], messagesBefore: null, ...extra } as unknown as Thread;
}

/** Waits for the purges and writes queued so far: a purge of a machine that has nothing runs behind them. */
const settled = (snapshots: ThreadSnapshots) => snapshots.purgeMachine('none');

function setup(clock = { now: 1000 }) {
  const db = new MemorySnapshotDb();
  const snapshots = new ThreadSnapshots({ db, subtle: crypto.subtle, now: () => clock.now++ });
  return { db, snapshots, clock };
}

test('a written thread reads back whole, and is stored encrypted under a key that cannot be exported', async () => {
  const { db, snapshots } = setup();
  expect(await snapshots.write('core-a', 'https://a.example', thread('t1', 'a secret-free but private line'), 't1-m1' as never)).toBe(true);
  const read = await snapshots.read('core-a', 't1');
  expect(read?.thread.messages[0]?.parts[0]).toEqual({ type: 'text', text: 'a secret-free but private line' });
  expect(read?.after).toBe('t1-m1');
  const record = [...db.records.values()][0]!;
  expect(record.iv.byteLength).toBe(12);
  expect(new TextDecoder().decode(record.data)).not.toContain('private line');
  const { key } = (await db.machine('core-a'))!;
  expect((key as CryptoKey).extractable).toBe(false);
  await expect(crypto.subtle.exportKey('raw', key as CryptoKey)).rejects.toThrow();
  // Each record has its own IV.
  await snapshots.write('core-a', null, thread('t2'), null);
  const ivs = [...db.records.values()].map(entry => [...entry.iv].join(','));
  expect(new Set(ivs).size).toBe(2);
});

test('in the Mac app the key is stored as bytes, and a page that starts again reads with it', async () => {
  const db = Object.assign(new MemorySnapshotDb(), { keyBytes: true }), options = { db, subtle: crypto.subtle };
  const snapshots = new ThreadSnapshots(options);
  await snapshots.write('core-a', null, thread('t1', 'a private line'), 't1-m1' as never);
  // A CryptoKey in the database, and WebKit asks the keychain for its password before it reads it.
  const { key } = (await db.machine('core-a'))!;
  expect(key).toBeInstanceOf(Uint8Array);
  expect((key as Uint8Array).byteLength).toBe(32);
  expect(new TextDecoder().decode([...db.records.values()][0]!.data)).not.toContain('private line');
  const restarted = new ThreadSnapshots(options);
  expect((await restarted.read('core-a', 't1'))?.after).toBe('t1-m1');
  await restarted.write('core-a', null, thread('t2'), 't2-m1' as never);
  expect((await snapshots.read('core-a', 't2'))?.after).toBe('t2-m1');
});

test('the Mac app opens the database one version later, which drops the keys of earlier builds without reading them', () => {
  const asked: unknown[] = [];
  vi.stubEnv('MODE', 'production');
  vi.stubGlobal('indexedDB', { open: (...open: unknown[]) => { asked.push(open[1]); return {}; } });
  const opensAs = (system: string): void => {
    vi.stubGlobal('navigator', { userAgent: `Mozilla/5.0 (${system}) AppleWebKit/605.1.15 (KHTML, like Gecko)` });
    setThreadSnapshots(undefined);
    threadSnapshots()!.warm();
  };
  opensAs('Macintosh; Intel Mac OS X 10_15_7');
  vi.stubGlobal('__TAURI_INTERNALS__', {});
  opensAs('X11; Linux x86_64');
  opensAs('Macintosh; Intel Mac OS X 10_15_7');
  vi.unstubAllGlobals();
  vi.unstubAllEnvs();
  expect(asked).toEqual([2, 2, 3]);
});

test('a startup list belongs to its credential and core, and forgetting the active endpoint purges it and its transcript', async () => {
  const { db, snapshots } = setup();
  setThreadSnapshots(snapshots);
  const url = 'https://a.example';
  storeEndpoint({ url, token: 'device-a', paired: true });
  const scope = await tokenScope(url, 'device-a');
  const list = { principal: 'session' as const, projects: [], threads: [thread('t1')], collapsed: [], open: 't1' };
  expect(await snapshots.writeList('core-a', scope, snapshots.markList('core-a', scope, url), list, () => true)).toBe(true);
  const key = transcriptKey('t1', scope);
  await snapshots.writePrepared('core-a', key,
    snapshots.mark('core-a', key, url), new TextEncoder().encode(JSON.stringify({ thread: thread('t1'), after: null })), () => true);
  expect((await snapshots.readList(scope, 'core-a'))?.list).toEqual(list);
  expect(await snapshots.readList(scope, 'core-b')).toBeUndefined();
  expect(await snapshots.readList('device-b')).toBeUndefined();
  expect(await snapshots.read('core-a', 't1', 'device-b')).toBeUndefined();
  expect(await snapshots.read('core-a', 't1', scope)).toBeDefined();
  for (const record of db.records.values()) expect(new TextDecoder().decode(record.data)).not.toContain('hello from the machine');

  removeEnvironment(url, 'different-key');
  await settled(snapshots);
  expect(await snapshots.readList(scope)).toBeDefined();
  const pending = snapshots.markList('core-a', scope, url);
  removeEnvironment(url, 'device-a');
  await vi.waitFor(async () => expect(await snapshots.readList(scope)).toBeUndefined());
  expect(await snapshots.writeList('core-a', scope, pending, list, () => true)).toBe(false);
  expect(await snapshots.read('core-a', 't1', scope)).toBeUndefined();
});

test('a list of thousands of rows is kept whole in a tenth of its text, and one kept as text still reads', async () => {
  const { db, snapshots } = setup();
  // Every row says the same fields, and its own ids and words.
  const threads = Array.from({ length: 4000 }, () => thread(crypto.randomUUID(), 'the same words'));
  const list = { principal: 'owner' as const, projects: [], threads, collapsed: [], open: null };
  const kept = async (scope: string) => {
    expect(await snapshots.writeList('core-a', scope, snapshots.markList('core-a', scope, 'https://a.example'), list, () => true)).toBe(true);
    return (await db.metas()).find(meta => meta.threadId.endsWith(scope))!.bytes;
  };
  const packed = await kept('new');
  vi.stubGlobal('CompressionStream', undefined);
  const text = await kept('old');
  vi.unstubAllGlobals();
  expect(text).toBeGreaterThan(JSON.stringify(list).length);
  expect(packed).toBeLessThan(text / 3);
  expect((await snapshots.readList('new'))?.list).toEqual(list);
  expect((await snapshots.readList('old'))?.list).toEqual(list);
});

test('a very long list kept as text leaves the lists of the other machines', async () => {
  const { snapshots } = setup();
  vi.stubGlobal('CompressionStream', undefined);
  onTestFinished(() => { vi.unstubAllGlobals(); });
  const list = (words: string) => ({ principal: 'owner' as const, projects: [], threads: [thread('t', words)], collapsed: [], open: null });
  const keep = (core: string, words: string) => snapshots.writeList(core, core, snapshots.markList(core, core, `https://${core}.example`), list(words), () => true);
  expect(await keep('a', 'short')).toBe(true);
  expect(await keep('b', 'x'.repeat(STARTUP_LIST_BYTES - 4096))).toBe(true);
  expect((await snapshots.readList('a'))?.machine).toBe('a');
});

test.each([
  { active: 'https://a.example', token: 'old-key', listed: true },
  { active: 'https://a.example', listed: true },
  { active: 'https://b.example', token: 'old-key', listed: true },
  // Its entry already gone, say by another window: the old token named still takes its copies.
  { active: 'https://a.example', token: 'old-key', listed: false },
])('forgetting an old token keeps a newer cache at the same address ($active, $token, listed: $listed)', async ({ active, token, listed }) => {
  const { snapshots } = setup();
  setThreadSnapshots(snapshots);
  const url = 'https://a.example', core = 'core-a';
  const [old, fresh] = await Promise.all([tokenScope(url, 'old-key'), tokenScope(url, 'new-key')]);
  const list = { principal: 'session' as const, projects: [], threads: [thread('t1')], collapsed: [], open: 't1' };
  for (const at of [old, fresh]) expect(await snapshots.writeList(core, at, snapshots.markList(core, at, url), list, () => true)).toBe(true);
  // The list still names the old key; another window paired the machine anew and opens on the new one.
  if (listed) upsertEnvironment({ url, token: 'old-key', paired: true, coreId: core });
  storeEndpoint({ url: active, token: 'new-key', paired: true });
  removeEnvironment(url, token);
  await vi.waitFor(async () => expect(await snapshots.readList(old, core)).toBeUndefined(), { timeout: 1000 });
  expect((await snapshots.readList(fresh, core))?.list).toEqual(list);
  // Never written to the list, the active entry is read as its only one, and keeps its key.
  expect(readEnvironments().map(env => env.token)).toEqual(listed ? [] : ['new-key']);
});

test('revoking a credential keeps another account at the same address and blocks pending writes', async () => {
  const { db, snapshots } = setup();
  const otherWindow = new ThreadSnapshots({ db, subtle: crypto.subtle });
  const core = 'core-a';
  const url = 'https://a.example';
  const list = { principal: 'session' as const, projects: [], threads: [thread('t1')], collapsed: [], open: 't1' };
  const revoked = 'device:revoked';
  const allowed = 'device:allowed';
  for (const scope of [revoked, allowed]) {
    await snapshots.writeList(core, scope, snapshots.markList(core, scope, url), list, () => true);
    const key = transcriptKey('t1', scope);
    await snapshots.writePrepared(core, key, snapshots.mark(core, key, url),
      new TextEncoder().encode(JSON.stringify({ thread: thread('t1'), after: null })), () => true);
  }
  // Written before copies had a credential: read by none of them now, it goes with the machine's revoked one.
  for (const machine of [core, 'core-b']) await snapshots.write(machine, url, thread('old'), null);
  const pending = otherWindow.markList(core, revoked, url);
  const pendingLegacy = otherWindow.mark(core, 'old', url);
  await Promise.all([pending, pendingLegacy]);
  await snapshots.purgeScope(revoked);
  const legacyPage = new TextEncoder().encode(JSON.stringify({ thread: thread('old'), after: null }));
  expect(await otherWindow.writePrepared(core, 'old', pendingLegacy, legacyPage, () => true)).toBe(false);
  expect(await snapshots.read(core, 'old')).toBeUndefined();
  expect(await snapshots.read('core-b', 'old')).toBeDefined();
  expect(await otherWindow.writeList(core, revoked, pending, list, () => true)).toBe(false);
  expect(await snapshots.readList(revoked)).toBeUndefined();
  expect(await snapshots.read(core, 't1', revoked)).toBeUndefined();
  expect((await snapshots.readList(allowed))?.list).toEqual(list);
  expect(await snapshots.read(core, 't1', allowed)).toBeDefined();
});

test('a refused key or device key takes only its own copies: another key of the same machine keeps its list', async () => {
  const { snapshots } = setup();
  setThreadSnapshots(snapshots);
  const core = 'a'.repeat(64), url = 'https://a.example', aliases = ['https://lan.example', 'https://tail.example'];
  const list = { principal: 'session' as const, projects: [], threads: [thread('t1')], collapsed: [], open: 't1' };
  const key = await deviceKey();
  upsertEnvironment({ url, token: 'refused', paired: true });
  for (const alias of aliases) upsertEnvironment({ url: alias, token: '', paired: true, signs: core });
  const signed = aliases.map(alias => deviceScope(alias, core, key.id));
  for (const [scope, at] of [['token:valid', url], [signed[0]!, aliases[0]!], [signed[1]!, aliases[1]!]] as const) {
    expect(await snapshots.writeList(core, scope, snapshots.markList(core, scope, at), list, () => true)).toBe(true);
  }
  // The refused token's own list is the connection's to purge: its entry goes, the machine's copies stay.
  revokeEnvironment(url, 'refused');
  revokeDeviceKey(key.id);
  await settled(snapshots);
  expect(readEnvironments().map(env => env.url)).toEqual(aliases);
  for (const scope of signed) expect(await snapshots.readList(scope, core)).toBeUndefined();
  expect((await snapshots.readList('token:valid', core))?.list).toEqual(list);
});

test('a machine keeps its 8 most recently opened threads, and the oldest goes first', async () => {
  const { db, snapshots } = setup();
  for (let index = 0; index < SNAPSHOT_THREADS + 2; index++) await snapshots.write('core-a', null, thread(`t${index}`), null);
  // Opened again, t2 is recent once more.
  await snapshots.write('core-a', null, thread('t2'), null);
  await snapshots.write('core-a', null, thread('t10'), null);
  await snapshots.write('core-b', null, thread('other'), null);
  const kept = (await db.metas()).filter(meta => meta.machine === 'core-a').map(meta => meta.threadId).sort();
  expect(kept).toHaveLength(SNAPSHOT_THREADS);
  expect(kept).toEqual(['t10', 't2', 't5', 't6', 't7', 't8', 't9', 't4'].sort());
  expect(await snapshots.read('core-a', 't0')).toBeUndefined();
  expect(await snapshots.read('core-b', 'other')).toBeDefined();
});

test('a thread over 512 KiB is not kept, and the device holds at most 4 MiB, least recent going first', async () => {
  const { db, snapshots } = setup();
  expect(await snapshots.write('core-a', null, thread('huge', 'x'.repeat(SNAPSHOT_BYTES)), null)).toBe(false);
  expect(db.records.size).toBe(0);
  // About 450 KiB each, 370 once packed, since no letter follows from another: 12 fit in no machine's 8, so they go to two machines.
  const big = Array.from({ length: 450 * 1024 }, () => String.fromCharCode(35 + Math.random() * 90)).join('');
  for (let index = 0; index < 6; index++) await snapshots.write('core-a', null, thread(`a${index}`, big), null);
  for (let index = 0; index < 6; index++) await snapshots.write('core-b', null, thread(`b${index}`, big), null);
  const metas = await db.metas();
  expect(metas.reduce((sum, meta) => sum + meta.bytes, 0)).toBeLessThanOrEqual(SNAPSHOT_TOTAL);
  expect(metas.map(meta => meta.threadId)).not.toContain('a0');
  expect(metas.map(meta => meta.threadId)).toContain('b5');
});

test('an incognito thread or one with a secret card is never stored, and loses a record it had', async () => {
  const { db, snapshots } = setup();
  expect(await snapshots.write('core-a', null, thread('ghost', 'hidden', { incognito: true }), null)).toBe(false);
  expect(db.records.size).toBe(0);
  await snapshots.write('core-a', null, thread('t1'), null);
  const secret = thread('t1');
  secret.messages.push(message('t1-m2', '', { parts: [{ type: 'secret_request', requestId: 'r1', name: 'API_KEY', reason: 'deploy', status: 'pending' }] } as never));
  expect(await snapshots.write('core-a', null, secret, null)).toBe(false);
  expect(db.records.size).toBe(0);
  expect(await snapshots.read('core-a', 't1')).toBeUndefined();
  // Below an incognito conversation: neither written, nor built for the idle write, nor read back from an earlier build's record.
  const child = thread('child', 'hidden', { incognitoParent: true });
  expect(await snapshots.write('core-a', null, child, null)).toBe(false);
  expect(await snapshotPayload(child, undefined, async () => true)).toBeNull();
  expect(db.records.size).toBe(0);
  await snapshots.writePrepared('core-a', 'child', snapshots.mark('core-a', 'child'), new TextEncoder().encode(JSON.stringify({ thread: child, after: null })), () => true);
  expect(await snapshots.read('core-a', 'child')).toBeUndefined();
  expect(db.records.size).toBe(0);
});

test('a rejected page built before a purge cannot delete a newer snapshot', async () => {
  const { snapshots } = setup();
  const mark = snapshots.mark('core-a', 't1');
  await snapshots.purgeMachine('core-a');
  expect(await snapshots.write('core-a', null, thread('t1', 'Fresh page'), null)).toBe(true);
  expect(await snapshots.writePrepared('core-a', 't1', mark, null, () => true)).toBe(false);
  expect((await snapshots.read('core-a', 't1'))?.thread.messages[0]?.parts[0]).toEqual({ type: 'text', text: 'Fresh page' });
});

test('a record that does not decrypt is dropped, and so is one moved to another thread', async () => {
  const { db, snapshots } = setup();
  await snapshots.write('core-a', null, thread('t1'), null);
  await snapshots.write('core-a', null, thread('t2'), null);
  const [first] = [...db.records.values()];
  const flipped = new Uint8Array(first!.data.slice(0));
  flipped[0]! ^= 1;
  const keyId = (await db.machine('core-a'))!.id;
  await db.put((await db.metas()).find(meta => meta.threadId === 't1')!, { iv: first!.iv, data: flipped.buffer }, await db.mark('core-a', 't1', null), keyId);
  expect(await snapshots.read('core-a', 't1')).toBeUndefined();
  expect((await db.metas()).map(meta => meta.threadId)).toEqual(['t2']);
  // t2's bytes under t3's name: the additional data says which thread it was written for.
  const t2 = (await db.data('core-a', 't2'))!;
  await db.put({ machine: 'core-a', threadId: 't3', bytes: 1, openedAt: 1 }, t2, await db.mark('core-a', 't3', null), keyId);
  const fresh = new ThreadSnapshots({ db, subtle: crypto.subtle });
  expect(await fresh.read('core-a', 't3')).toBeUndefined();
  expect(await db.data('core-a', 't3')).toBeUndefined();
  expect(await fresh.read('core-a', 't2')).toBeDefined();
});

test('removing a machine purges its records and key', async () => {
  const { db, snapshots } = setup();
  setThreadSnapshots(snapshots);
  upsertEnvironment({ url: 'https://a.example', token: 'key-a', paired: true });
  upsertEnvironment({ url: 'https://b.example', token: 'key-b', paired: true });
  await snapshots.write('core-a', 'https://a.example', thread('t1'), null);
  await snapshots.write('core-b', 'https://b.example', thread('t2'), null);
  // Another key for the same address is not this one: nothing goes.
  removeEnvironment('https://a.example', 'someone-else');
  await settled(snapshots);
  expect(await db.machine('core-a')).toBeDefined();
  removeEnvironment('https://a.example');
  await settled(snapshots);
  expect(await db.machine('core-a')).toBeUndefined();
  expect((await db.metas()).map(meta => meta.machine)).toEqual(['core-b']);
  expect(await snapshots.read('core-b', 't2')).toBeDefined();
  // Written again, the machine gets a new key.
  await snapshots.write('core-a', 'https://a.example', thread('t1'), null);
  expect(await snapshots.read('core-a', 't1')).toBeDefined();
  await snapshots.purgeAll();
  expect(db.records.size + db.keys.size).toBe(0);
});

test('a drop asked while the first write of its thread is still pending removes what that write stored', async () => {
  const { snapshots } = setup();
  // The index is read and holds nothing yet: the write below has not noted its record.
  expect(await snapshots.read('core-a', 't1')).toBeUndefined();
  const writing = snapshots.write('core-a', null, thread('t1'), null);
  const dropping = snapshots.drop('core-a', 't1');
  expect(await writing).toBe(true);
  await dropping;
  expect(await snapshots.read('core-a', 't1')).toBeUndefined();
  expect(snapshots.mayHold('core-a', 't1')).toBe(false);
});

test('two windows writing a machine\'s first threads at once share one key, and each reads the other\'s', async () => {
  const db = new MemorySnapshotDb();
  const one = new ThreadSnapshots({ db, subtle: crypto.subtle });
  const two = new ThreadSnapshots({ db, subtle: crypto.subtle });
  expect(await Promise.all([one.write('core-a', 'https://a.example', thread('t1'), null), two.write('core-a', null, thread('t2'), null)])).toEqual([true, true]);
  expect(db.keys.size).toBe(1);
  // After a reload, both records decrypt under the one key kept.
  const reloaded = new ThreadSnapshots({ db, subtle: crypto.subtle });
  expect((await reloaded.read('core-a', 't1'))?.thread.id).toBe('t1');
  expect((await reloaded.read('core-a', 't2'))?.thread.id).toBe('t2');
  expect((await db.machine('core-a'))?.urls).toEqual(['https://a.example']);
});

test('a write asked in one window before another window purged the machine is not kept, and the next one uses the new key', async () => {
  const db = new MemorySnapshotDb();
  const one = new ThreadSnapshots({ db, subtle: crypto.subtle, channel: null });
  const two = new ThreadSnapshots({ db, subtle: crypto.subtle, channel: null });
  // Window two holds the machine's key, and schedules a write.
  expect(await two.write('core-a', null, thread('t1'), null)).toBe(true);
  const waiting = two.mark('core-a', 't2');
  // Window one forgets the machine (removed, or the device revoked there): key and records go.
  await one.purgeMachine('core-a');
  expect([db.keys.size, db.records.size]).toEqual([0, 0]);
  // Window two, not told, still holds the old key.
  expect(await two.write('core-a', null, thread('t2'), null, waiting)).toBe(false);
  expect([db.keys.size, db.records.size]).toEqual([0, 0]);
  // Window one writes again under a new key; window two's next write uses it, not the one it held.
  expect(await one.write('core-a', null, thread('t3'), null)).toBe(true);
  expect(await two.write('core-a', null, thread('t2'), null)).toBe(true);
  const reloaded = new ThreadSnapshots({ db, subtle: crypto.subtle, channel: null });
  expect((await reloaded.read('core-a', 't3'))?.thread.id).toBe('t3');
  expect((await reloaded.read('core-a', 't2'))?.thread.id).toBe('t2');
});

/** WebCrypto whose key making or encryption waits for the returned release, once. */
function heldCrypto(step: 'generateKey' | 'encrypt'): { subtle: SubtleCrypto; started: Promise<void>; release: () => void } {
  let release!: () => void;
  const gate = new Promise<void>(resolve => { release = resolve; });
  let start!: () => void;
  const started = new Promise<void>(resolve => { start = resolve; });
  let held = false;
  const real = crypto.subtle;
  const subtle = {
    generateKey: (...args: Parameters<SubtleCrypto['generateKey']>) => real.generateKey(...args),
    encrypt: (...args: Parameters<SubtleCrypto['encrypt']>) => real.encrypt(...args),
    decrypt: (...args: Parameters<SubtleCrypto['decrypt']>) => real.decrypt(...args),
  } as unknown as Record<string, (...args: unknown[]) => Promise<unknown>>;
  const plain = subtle[step]!;
  subtle[step] = async (...args: unknown[]) => {
    if (!held) { held = true; start(); await gate; }
    return plain(...args);
  };
  return { subtle: subtle as unknown as SubtleCrypto, started, release };
}

test('a key being made in one window while another purges the machine does not come back, nor does a write asked before the purge', async () => {
  const db = new MemorySnapshotDb();
  const one = new ThreadSnapshots({ db, subtle: crypto.subtle, channel: null });
  const held = heldCrypto('generateKey');
  const two = new ThreadSnapshots({ db, subtle: held.subtle, channel: null });
  // Window two starts the machine's first write and is making its key when window one purges.
  const writing = two.write('core-a', null, thread('t1'), null);
  await held.started;
  await one.purgeMachine('core-a');
  held.release();
  expect(await writing).toBe(false);
  expect([db.keys.size, db.records.size]).toEqual([0, 0]);
  // A write asked while the machine had no key, then made one in window one, which then purged.
  const waiting = two.mark('core-a', 't2');
  expect(await one.write('core-a', null, thread('t3'), null)).toBe(true);
  await one.purgeMachine('core-a');
  expect(await two.write('core-a', null, thread('t2'), null, waiting)).toBe(false);
  expect([db.keys.size, db.records.size]).toEqual([0, 0]);
});

test('a drop in one window wins over a write of that thread another window is encrypting', async () => {
  const db = new MemorySnapshotDb();
  const held = heldCrypto('encrypt');
  const one = new ThreadSnapshots({ db, subtle: held.subtle, channel: null });
  const two = new ThreadSnapshots({ db, subtle: crypto.subtle, channel: null });
  expect(await two.write('core-a', null, thread('t0'), null)).toBe(true);
  // Window one is encrypting t1 under the machine's key when window two drops t1 (a rewind there).
  const writing = one.write('core-a', null, thread('t1'), null);
  await held.started;
  await two.drop('core-a', 't1');
  held.release();
  expect(await writing).toBe(false);
  expect(await db.data('core-a', 't1')).toBeUndefined();
  expect(await db.data('core-a', 't0')).toBeDefined();
});

test('a purge in one window is told to the others, which let their waiting writes go', async () => {
  if (typeof BroadcastChannel === 'undefined') return;
  const db = new MemorySnapshotDb();
  const one = new ThreadSnapshots({ db, subtle: crypto.subtle, channel: new BroadcastChannel('snapshots-test') });
  const two = new ThreadSnapshots({ db, subtle: crypto.subtle, channel: new BroadcastChannel('snapshots-test') });
  const heard: unknown[] = [];
  const unlisten = two.onPurge(notice => heard.push(notice));
  await one.write('core-a', 'https://a.example', thread('t1'), null);
  await one.purgeUrl('https://a.example');
  await vi.waitFor(() => expect(heard).toEqual([{ machines: ['core-a'], urls: ['https://a.example'], all: false }]));
  unlisten(); one.close(); two.close();
});

test('a drop deletes a record another window wrote after this window read its index', async () => {
  const db = new MemorySnapshotDb();
  const one = new ThreadSnapshots({ db, subtle: crypto.subtle, channel: null });
  const two = new ThreadSnapshots({ db, subtle: crypto.subtle, channel: null });
  expect(await two.read('core-a', 't1')).toBeUndefined();
  expect(await one.write('core-a', null, thread('t1'), null)).toBe(true);
  // Window two's index says nothing of t1; the thread was rewound there.
  await two.drop('core-a', 't1');
  expect(await db.data('core-a', 't1')).toBeUndefined();
  expect(await one.read('core-a', 't1')).toBeUndefined();
});

test('a purge by address while a machine\'s first key is being made there keeps the key and the write out', async () => {
  const db = new MemorySnapshotDb();
  const one = new ThreadSnapshots({ db, subtle: crypto.subtle, channel: null });
  const held = heldCrypto('generateKey');
  const two = new ThreadSnapshots({ db, subtle: held.subtle, channel: null });
  // Window two makes the machine's first key, reached at a.example; nothing maps that address to it yet.
  const writing = two.write('core-a', 'https://a.example', thread('t1'), null);
  await held.started;
  // The device forgets a.example in window one meanwhile.
  await one.purgeUrl('https://a.example');
  held.release();
  expect(await writing).toBe(false);
  expect([db.keys.size, db.records.size]).toEqual([0, 0]);
  expect(await new ThreadSnapshots({ db, subtle: crypto.subtle, channel: null }).read('core-a', 't1')).toBeUndefined();
});

test('a window that loses the race to store a machine\'s first key writes under the winner\'s', async () => {
  // As the database answers when another window's add lands first: the add fails, the other key is stored.
  class Raced extends MemorySnapshotDb {
    winner: string | null = null;
    override async addMachine(...[entry, mark, threadId]: Parameters<MemorySnapshotDb['addMachine']>): ReturnType<MemorySnapshotDb['addMachine']> {
      const key = await crypto.subtle.generateKey({ name: 'AES-GCM', length: 256 }, false, ['encrypt', 'decrypt']);
      this.winner = (await super.addMachine({ ...entry, id: 'the-other-window', key }, mark, threadId))!.id;
      throw new DOMException('Key already exists in the object store.', 'ConstraintError');
    }
  }
  const db = new Raced();
  const snapshots = new ThreadSnapshots({ db, subtle: crypto.subtle, channel: null });
  expect(await snapshots.write('core-a', null, thread('t1'), null)).toBe(true);
  expect(db.winner).toBe('the-other-window');
  expect((await new ThreadSnapshots({ db, subtle: crypto.subtle, channel: null }).read('core-a', 't1'))?.thread.id).toBe('t1');
});

test('the record just written stays, even when the clock stepped back before it', async () => {
  const clock = { now: 1000 };
  const db = new MemorySnapshotDb();
  const snapshots = new ThreadSnapshots({ db, subtle: crypto.subtle, now: () => clock.now-- });
  for (let index = 0; index <= SNAPSHOT_THREADS; index++) await snapshots.write('core-a', null, thread(`t${index}`), null);
  const kept = (await db.metas()).map(meta => meta.threadId);
  expect(kept).toHaveLength(SNAPSHOT_THREADS);
  expect(kept).toContain(`t${SNAPSHOT_THREADS}`);
});

test('a record another window wrote under a new key reads back here, where the old key was still held', async () => {
  const db = new MemorySnapshotDb();
  const one = new ThreadSnapshots({ db, subtle: crypto.subtle, channel: null });
  const two = new ThreadSnapshots({ db, subtle: crypto.subtle, channel: null });
  expect(await one.write('core-a', null, thread('t1', 'under the first key'), null)).toBe(true);
  // Window two purges the machine and writes t1 again, under a new key; no notice reaches window one.
  await two.purgeMachine('core-a');
  expect(await two.write('core-a', null, thread('t1', 'under the second key'), null)).toBe(true);
  const read = await one.read('core-a', 't1');
  expect(read?.thread.messages[0]?.parts[0]).toEqual({ type: 'text', text: 'under the second key' });
  expect(await db.data('core-a', 't1')).toBeDefined();
});

test('a deferred write of a revoked credential makes no key and adds no address, and another credential keeps its own', async () => {
  const core = 'core-a', url = 'https://a.example', alias = 'https://lan.example';
  const list = { principal: 'session' as const, projects: [], threads: [thread('t1')], collapsed: [], open: 't1' };
  // A machine with no key yet: the revoked credential's write is making its first one when the revocation lands.
  const db = new MemorySnapshotDb();
  const one = new ThreadSnapshots({ db, subtle: crypto.subtle, channel: null });
  const held = heldCrypto('generateKey');
  const two = new ThreadSnapshots({ db, subtle: held.subtle, channel: null });
  const writing = two.writeList(core, 'device:revoked', two.markList(core, 'device:revoked', url), list, () => true);
  await held.started;
  await one.purgeScope('device:revoked');
  held.release();
  expect(await writing).toBe(false);
  expect(db.keys.size).toBe(0);

  // A machine with a key: the revoked write, asked at another address, leaves that address off it.
  expect(await one.writeList(core, 'device:allowed', one.markList(core, 'device:allowed', url), list, () => true)).toBe(true);
  const pending = two.markList(core, 'device:revoked', alias);
  await pending;
  await one.purgeScope('device:revoked');
  expect(await two.writeList(core, 'device:revoked', pending, list, () => true)).toBe(false);
  expect(db.keys.get(core)?.urls).toEqual([url]);
  // So forgetting that address takes nothing of the machine, and the other credential still reads its copy.
  await one.purgeUrl(alias);
  expect((await one.readList('device:allowed', core))?.list).toEqual(list);
  // The address a write that lands reached the machine at is recorded with it.
  expect(await one.writeList(core, 'device:allowed', one.markList(core, 'device:allowed', alias), list, () => true)).toBe(true);
  expect(db.keys.get(core)?.urls).toEqual([url, alias]);
});

test('a purge reaches this window at once and the other windows once the database let the records go', async () => {
  if (typeof BroadcastChannel === 'undefined') return;
  let release!: () => void;
  const gate = new Promise<void>(resolve => { release = resolve; });
  class Held extends MemorySnapshotDb {
    override async deleteScope(scope: string) { await gate; return super.deleteScope(scope); }
    override async deleteMachine(machine: string) { await gate; return super.deleteMachine(machine); }
    override async clear() { await gate; return super.clear(); }
  }
  const db = new Held();
  const one = new ThreadSnapshots({ db, subtle: crypto.subtle, channel: new BroadcastChannel('snapshots-commit') });
  const two = new ThreadSnapshots({ db, subtle: crypto.subtle, channel: new BroadcastChannel('snapshots-commit') });
  const here: unknown[] = [], there: unknown[] = [];
  const unlisten = [one.onPurge(notice => here.push(notice)), two.onPurge(notice => there.push(notice))];
  const purges = [one.purgeScope('device:revoked'), one.purgeMachine('core-a'), one.purgeAll()];
  expect(here).toEqual([
    { machines: [], urls: [], all: false, scope: 'device:revoked' },
    { machines: ['core-a'], urls: [], all: false },
    { machines: [], urls: [], all: true },
  ]);
  await new Promise(resolve => setTimeout(resolve, 50));
  expect(there).toEqual([]);
  release();
  await Promise.all(purges);
  await vi.waitFor(() => expect(there).toEqual(here));
  for (const off of unlisten) off();
  one.close(); two.close();
});

test('a key made for an address whose write never lands leaves that address off it: forgetting it spares what another address wrote', async () => {
  const core = 'core-a', a = 'https://a.example', b = 'https://b.example';
  const list = { principal: 'session' as const, projects: [], threads: [thread('t1')], collapsed: [], open: 't1' };
  const db = new MemorySnapshotDb();
  const one = new ThreadSnapshots({ db, subtle: crypto.subtle, channel: null });
  const held = heldCrypto('encrypt');
  const two = new ThreadSnapshots({ db, subtle: held.subtle, channel: null });
  // The first write makes the machine's key from address A, then its credential is revoked while it encrypts.
  const writing = two.writeList(core, 'device:a', two.markList(core, 'device:a', a), list, () => true);
  await held.started;
  await one.purgeScope('device:a');
  held.release();
  expect(await writing).toBe(false);
  expect(await one.writeList(core, 'device:b', one.markList(core, 'device:b', b), list, () => true)).toBe(true);
  expect(db.keys.get(core)?.urls).toEqual([b]);
  await one.purgeUrl(a);
  expect((await one.readList('device:b', core))?.list).toEqual(list);
});
