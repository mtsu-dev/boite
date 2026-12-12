/**
 * Announcements (docs/internals/announcements.md): the shared validator, the
 * filter for a build, and the core's lazy fetch, cache, read marks and policy.
 * The file is served by a local server; every core has its own data directory.
 */
import { afterEach, expect, test } from 'bun:test';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import {
  ANNOUNCEMENT_LIMITS, announcementApplies, announcementUrl, checkAnnouncements, compareAnnouncementVersions, RpcErrorCode,
  type Announcement, type AnnouncementsState,
} from '@boite/contracts';
import { echoDriver } from '../src/drivers/echo.ts';
import { setDriver } from '../src/drivers/index.ts';
import { titleInput } from '../src/titles.ts';
import { thrown } from './settle.ts';
import { connect } from '../src/client.ts';
import { AnnouncementsService } from '../src/announcements/service.ts';
import { ServerConnection } from '../src/server/connection.ts';
import { startTestCore, waitFor, type TestCore } from './harness.ts';

const cleanups: (() => unknown)[] = [];
afterEach(async () => {
  for (const cleanup of cleanups.splice(0).reverse()) await cleanup();
  delete process.env.BOITE_ANNOUNCEMENTS_URL;
});

/** The harness runs a build where experiments exist: a Nightly, so the list is this channel's. */
const NIGHTLY = '2.1.0-nightly.20261204.1';

const item = (id: string, extra: Partial<Announcement> = {}): Announcement => ({
  id, at: '2026-12-01T09:00:00Z', text: { en: { title: `Title ${id}`, body: `Body ${id}\nsecond line` } }, ...extra,
});

/** A local stand-in for the raw file on GitHub: answers `body` (or a status), counting the requests. */
function serveFile(initial: unknown) {
  let body: string = typeof initial === 'string' ? initial : JSON.stringify(initial);
  let status = 200;
  let requests = 0;
  const server = Bun.serve({ port: 0, hostname: '127.0.0.1', fetch: () => { requests += 1; return new Response(status === 200 ? body : 'nope', { status }); } });
  cleanups.push(() => server.stop(true));
  const url = `http://127.0.0.1:${server.port}/announcements.json`;
  return {
    url,
    get requests() { return requests; },
    set(next: unknown) { body = typeof next === 'string' ? next : JSON.stringify(next); },
    fail(next: number) { status = next; },
  };
}

async function core(options: { dataDir?: string; version?: string; policyFile?: string } = {}): Promise<TestCore> {
  const harness = await startTestCore(options);
  cleanups.push(() => harness.stop());
  return harness;
}

function dataDir(): string {
  const dir = mkdtempSync(join(tmpdir(), 'boite-announcements-'));
  cleanups.push(() => rmSync(dir, { recursive: true, force: true }));
  return dir;
}

test('the phone translates only installed notes with the title model, once per language and version', async () => {
  const dir = dataDir();
  const en = [{ heading: 'Activity', changes: ['Dismiss messages.'] }];
  const fr = [{ heading: 'Activité', changes: ['Masquez les nouvelles.'] }];
  const note = { version: NIGHTLY, at: '2026-12-04', text: { en }, read: false };
  writeFileSync(join(dir, 'announcements.json'), JSON.stringify({ versions: [note] }));
  const harness = await core({ dataDir: dir, version: NIGHTLY });
  const owner = await harness.connect();
  const { grant } = await owner.call('pairing.grant', {});
  const phone = await connect(harness.url, harness.core.sessions.exchange(grant, { name: 'phone', version: 'test' }).token);
  cleanups.push(() => phone.close());
  await owner.call('settings.set', { titleModel: { providerId: 'echo', model: 'echo-small' } });
  const requests: string[] = [];
  cleanups.push(setDriver('echo', { ...echoDriver, title: async ctx => {
    requests.push(ctx.model + ':' + titleInput(ctx));
    await Bun.sleep(30);
    return JSON.stringify(requests.length === 1 ? [{ ...fr[0], changes: ['a', 'b'] }] : fr);
  } }));
  const params = { version: NIGHTLY, locale: 'fr' } as const;
  const translate = () => phone.call('announcements.translate', params);
  expect(await thrown(phone.call('announcements.translate', { ...params, version: 'my prompt' }))).toThrow('installed note');
  expect(await thrown(phone.call('announcements.translate', { ...params, locale: 'en' as 'fr' }))).toThrow('locale');
  expect(requests).toEqual([]);
  expect(await thrown(translate())).toThrow('could not translate');
  expect(await Promise.all([translate(), owner.call('announcements.translate', params)])).toEqual([fr, fr]);
  expect(requests).toHaveLength(2);
  expect(requests[0]).toStartWith('echo-small:Translate');
  expect(requests[0]).toContain(JSON.stringify(en));
  expect(requests[0]).not.toContain('needsRefinement');
  const reopened = new AnnouncementsService(harness.core);
  cleanups.push(() => reopened.close());
  expect(await reopened.translate(NIGHTLY, 'fr')).toEqual(fr);
  expect(requests).toHaveLength(2);
  expect(reopened.state().versions).toEqual([{ ...note, current: true }]);
});

test('a bundled note works offline, survives news refreshes and becomes history on upgrade', async () => {
  const { core: host } = await core();
  const file = serveFile({ version: 1, items: [item('notice')] });
  const note = { version: NIGHTLY, at: '2026-12-04', text: {
    en: [{ heading: 'Activity', changes: ['Dismiss messages.'] }],
  } };
  const open = (version: string) => {
    const service = new AnnouncementsService(host, { url: file.url, build: { version, kind: 'nightly' }, note: { ...note, version } });
    cleanups.push(() => service.close());
    return service;
  };
  const service = open(NIGHTLY);
  const id = `version:${NIGHTLY}`;
  expect(service.state().versions).toEqual([{ ...note, current: true, read: false }]);
  expect(file.requests).toBe(0);
  await service.refresh();
  service.markRead([id, 'notice']);
  await service.refresh();
  service.close();
  const reopened = open(NIGHTLY);
  expect(reopened.state().versions?.[0]?.read).toBe(true);
  const restored = reopened.markRead([id, 'notice'], true);
  expect(restored.versions?.[0]?.read).toBe(false);
  expect(restored.items[0]?.read).toBe(true);
  reopened.close();
  const next = open('2.1.0-nightly.20261205.1');
  expect(next.state().versions?.map(v => [v.current, v.read])).toEqual([[true, false], [false, true]]);
});

test('the validator drops a bad item alone and names its field and the value expected', () => {
  const file = {
    version: 1,
    items: [
      item('good'),
      { ...item('long-title'), text: { en: { title: 'x'.repeat(ANNOUNCEMENT_LIMITS.title + 1), body: 'b' } } },
      { ...item('long-body'), text: { en: { title: 't', body: 'x'.repeat(ANNOUNCEMENT_LIMITS.body + 1) } } },
      { ...item('no-english'), text: { fr: { title: 'Titre', body: 'Corps' } } },
      item('Bad Id'),
      item('http-link', { url: 'http://example.com' }),
      item('bad-channel', { channels: ['beta' as 'stable'] }),
      item('bad-date', { at: 'yesterday' }),
      item('bad-bounds', { minVersion: '2.2.0', maxVersion: '2.1.0' }),
      item('good'),
    ],
  };
  const checked = checkAnnouncements(JSON.stringify(file));
  expect(checked.fatal).toBe(false);
  expect(checked.items.map(entry => entry.id)).toEqual(['good']);
  expect(checked.problems).toEqual([
    `announcements.json: items[1].text.en.title is ${ANNOUNCEMENT_LIMITS.title + 1} characters; expected one line of 1 to 120 characters`,
    `announcements.json: items[2].text.en.body is ${ANNOUNCEMENT_LIMITS.body + 1} characters; expected plain text of 1 to 4000 characters`,
    'announcements.json: items[3].text.en is missing; expected { "title": "...", "body": "..." } in English',
    'announcements.json: items[4].id is "Bad Id"; expected lowercase letters, digits and inner dashes, at most 80 characters',
    'announcements.json: items[5].url is "http://example.com"; expected an https:// address of at most 2000 characters',
    'announcements.json: items[6].channels is an array; expected a non-empty list of distinct values among "stable", "nightly", or no field for both',
    'announcements.json: items[7].at is "yesterday"; expected an ISO date such as "2026-12-04" or "2026-12-04T09:00:00Z"',
    'announcements.json: items[8].maxVersion is "2.1.0"; expected a version at or after minVersion 2.2.0',
    'announcements.json: items[9].id is "good"; expected an id no earlier item has',
  ]);
  // The file itself: too large, too many items, another version, not JSON. Nothing is kept.
  expect(checkAnnouncements('x'.repeat(ANNOUNCEMENT_LIMITS.fileBytes + 1)).problems).toEqual([`announcements.json: the file is ${ANNOUNCEMENT_LIMITS.fileBytes + 1} bytes; expected at most 262144`]);
  expect(checkAnnouncements({ version: 1, items: Array.from({ length: 101 }, (_, index) => item(`i${index}`)) })).toMatchObject({ fatal: true, items: [], problems: ['announcements.json: items holds 101 entries; expected at most 100'] });
  expect(checkAnnouncements({ version: 2, items: [] }).problems).toEqual(['announcements.json: version is 2; expected 1']);
  expect(checkAnnouncements('{').fatal).toBe(true);
  // A field this build does not know never reaches a client.
  expect(checkAnnouncements({ version: 1, items: [{ ...item('extra'), html: '<b>x</b>' }] }).items[0]).not.toHaveProperty('html');
  // The actual string also has to work with the system opener's https:// scope.
  expect(announcementUrl('https:example.com')).toBe(false);
  expect(announcementUrl(' https://example.com')).toBe(false);
});

test('an item applies to a build by channel, version bounds and expiry', () => {
  const now = Date.parse('2026-12-04T12:00:00Z');
  const release = { kind: 'release' as const, version: '2.1.0', now };
  const nightly = { kind: 'nightly' as const, version: '2.2.0-nightly.20261204.1', now };
  expect(announcementApplies(item('both'), release)).toBe(true);
  expect(announcementApplies(item('n', { channels: ['nightly'] }), release)).toBe(false);
  expect(announcementApplies(item('n', { channels: ['nightly'] }), nightly)).toBe(true);
  expect(announcementApplies(item('s', { channels: ['stable'] }), nightly)).toBe(false);
  // A Dev build reads both channels.
  expect(announcementApplies(item('n', { channels: ['nightly'] }), { kind: 'dev', version: '2.1.0-beta.1', now })).toBe(true);
  expect(announcementApplies(item('min', { minVersion: '2.1.1' }), release)).toBe(false);
  expect(announcementApplies(item('max', { maxVersion: '2.0.9' }), release)).toBe(false);
  expect(announcementApplies(item('in', { minVersion: '2.1.0', maxVersion: '2.1.0' }), release)).toBe(true);
  // A nightly of 2.2.0 comes before 2.2.0 itself.
  expect(announcementApplies(item('max', { maxVersion: '2.1.9' }), nightly)).toBe(false);
  expect(compareAnnouncementVersions('2.2.0-nightly.1', '2.2.0')).toBe(-1);
  expect(compareAnnouncementVersions('2.2.0-nightly.9007199254740993', '2.2.0-nightly.9007199254740992')).toBe(1);
  expect(compareAnnouncementVersions('2.2.0-nightly.01', '2.2.0')).toBeNull();
  expect(compareAnnouncementVersions('2.2.0-nightly..1', '2.2.0')).toBeNull();
  expect(announcementApplies(item('old', { expires: '2026-12-04T11:59:59Z' }), release)).toBe(false);
  expect(announcementApplies(item('soon', { expires: '2026-12-05' }), release)).toBe(true);
});

test('normalized calendar days are refused instead of moving a publication or expiration date', () => {
  const checked = checkAnnouncements({ version: 1, items: [
    item('valid', { at: '2028-02-29T01:00:00+02:00' }),
    item('overflow', { at: '2026-02-29' }),
    item('overflow-expiry', { expires: '2028-04-31T12:00:00Z' }),
  ] });
  expect(checked.items.map(entry => entry.id)).toEqual(['valid']);
});

test('nothing is fetched until a client asks; the list is this build\'s, newest first, and the read marks survive a restart', async () => {
  const file = serveFile({ version: 1, items: [
    item('older', { at: '2026-11-01' }),
    item('newer', { at: '2026-12-02', url: 'https://example.com/news' }),
    item('release-only', { channels: ['stable'] }),
    item('nightly-only', { at: '2026-11-15', channels: ['nightly'] }),
    item('expired', { expires: '2026-01-01' }),
    item('too-new', { minVersion: '9.0.0' }),
  ] });
  process.env.BOITE_ANNOUNCEMENTS_URL = file.url;
  const dir = dataDir();
  const first = await core({ dataDir: dir, version: NIGHTLY });
  const owner = await first.connect();
  await Bun.sleep(100);
  expect(file.requests).toBe(0);
  expect(existsSync(join(dir, 'announcements.json'))).toBe(false);

  const changes: AnnouncementsState[] = [];
  owner.on('announcements.changed', state => changes.push(state));
  const before = await owner.call('announcements.list', {});
  expect(before).toMatchObject({ items: [], fetchedAt: null, error: null, blocked: null });
  await waitFor(() => changes.length > 0);
  expect(file.requests).toBe(1);
  const fetched = changes.at(-1)!;
  expect(fetched.items.map(entry => [entry.id, entry.read])).toEqual([['newer', false], ['nightly-only', false], ['older', false]]);
  expect(fetched.items[0]!.url).toBe('https://example.com/news');
  expect(fetched.fetchedAt).toBeNumber();

  // A paired phone reads the same list and clears its own dot; an unknown id changes nothing.
  const { grant } = await owner.call('pairing.grant', {});
  const session = first.core.sessions.exchange(grant, { name: 'phone', version: 'test' });
  const phone = await connect(first.url, session.token);
  cleanups.push(() => phone.close());
  expect((await phone.call('announcements.list', {})).items).toHaveLength(3);
  const marked = await phone.call('announcements.markRead', { ids: ['newer', 'unknown'] });
  expect(marked.items.map(entry => [entry.id, entry.read])).toEqual([['newer', true], ['nightly-only', false], ['older', false]]);
  await waitFor(() => changes.at(-1)!.items[0]!.read);
  // A bad id is refused with its field before the handler.
  expect(await phone.call('announcements.markRead', { ids: [42 as unknown as string] }).catch(error => error)).toMatchObject({ rpc: { code: RpcErrorCode.InvalidParams, data: { field: 'ids[0]' } } });
  phone.close();
  owner.close();
  await first.stop();

  // Offline after a restart: the last list and its read marks are there before any fetch, and none is due yet.
  const second = await core({ dataDir: dir, version: NIGHTLY });
  const again = await (await second.connect()).call('announcements.list', {});
  expect(again.items.map(entry => [entry.id, entry.read])).toEqual([['newer', true], ['nightly-only', false], ['older', false]]);
  expect(again.fetchedAt).toBe(fetched.fetchedAt);
  await Bun.sleep(100);
  expect(file.requests).toBe(1);
});

test('a failed or oversized fetch keeps the cached list and says why', async () => {
  const harness = await core();
  const file = serveFile({ version: 1, items: [item('kept')] });
  let clock = Date.parse('2026-12-04T12:00:00Z');
  const service = new AnnouncementsService(harness.core, { url: file.url, now: () => clock, build: { kind: 'release', version: '2.1.0' } });
  cleanups.push(() => service.close());
  await service.refresh();
  expect(service.state()).toMatchObject({ items: [{ id: 'kept', read: false }], error: null });
  const fetchedAt = service.state().fetchedAt;

  clock += 7 * 60 * 60_000;
  file.fail(500);
  await service.refresh();
  expect(service.state()).toMatchObject({ items: [{ id: 'kept' }], fetchedAt, error: `Could not fetch ${file.url}: HTTP 500` });

  file.fail(200);
  file.set({ version: 1, items: [item('big', { text: { en: { title: 't', body: 'b' } } })], padding: 'x'.repeat(ANNOUNCEMENT_LIMITS.fileBytes) });
  await service.refresh();
  expect(service.state().items.map(entry => entry.id)).toEqual(['kept']);
  expect(service.state().error).toContain('expected at most 262144');

  file.set({ version: 3, items: [] });
  await service.refresh();
  expect(service.state().items.map(entry => entry.id)).toEqual(['kept']);
  expect(service.state().error).toBe(`Could not fetch ${file.url}: ${file.url}: version is 3; expected 1`);

  // A file that works again replaces the list and clears the error; a bad item is left out alone.
  file.set({ version: 1, items: [item('fresh'), item('Bad')] });
  await service.refresh();
  expect(service.state()).toMatchObject({ items: [{ id: 'fresh' }], error: null });
  const saved = JSON.parse(readFileSync(join(harness.dataDir, 'announcements.json'), 'utf8')) as { items: Announcement[] };
  expect(saved.items.map(entry => entry.id)).toEqual(['fresh']);
});

test('an admin policy that turns update checks off stops the fetch, and the list says so', async () => {
  const dir = dataDir();
  const policy = join(dir, 'policy.json');
  writeFileSync(policy, JSON.stringify({ updates: { app: 'off' } }));
  const file = serveFile({ version: 1, items: [item('hidden')] });
  process.env.BOITE_ANNOUNCEMENTS_URL = file.url;
  const harness = await core({ policyFile: policy });
  const client = await harness.connect();
  const state = await client.call('announcements.list', {});
  expect(state.items).toEqual([]);
  expect(state.blocked?.policy).toBe('updates.app');
  expect(state.blocked?.message).toContain('blocked by your organization\'s policy, key updates.app in ');
  await Bun.sleep(150);
  expect(file.requests).toBe(0);

  // The administrator allows it again: the client still here gets the list.
  const changes: AnnouncementsState[] = [];
  client.on('announcements.changed', next => changes.push(next));
  writeFileSync(`${policy}.tmp`, JSON.stringify({ updates: { app: 'check' } }));
  renameSync(`${policy}.tmp`, policy);
  harness.core.policy.reload();
  await waitFor(() => changes.some(next => next.items.length === 1));
  expect(changes.at(-1)!.blocked).toBeNull();
  expect(file.requests).toBe(1);
});

test('a policy reload cancels an active fetch and keeps its result out of the cache', async () => {
  const dir = dataDir();
  const policyFile = join(dir, 'policy.json');
  const harness = await core({ policyFile });
  const pending = Promise.withResolvers<Response>();
  const started = Promise.withResolvers<AbortSignal>();
  const fetchFile = Object.assign((_url: unknown, init?: RequestInit) => {
    started.resolve(init!.signal!);
    return pending.promise;
  }, { preconnect: fetch.preconnect });
  const service = new AnnouncementsService(harness.core, { fetch: fetchFile });
  cleanups.push(() => service.close());
  const refreshing = service.refresh();
  const signal = await started.promise;
  writeFileSync(policyFile, JSON.stringify({ updates: { server: 'off' } }));
  harness.core.policy.reload();
  pending.resolve(Response.json({ version: 1, items: [item('late')] }));
  await refreshing;
  expect(signal.aborted).toBe(true);
  expect(service.state()).toMatchObject({ items: [], fetchedAt: null, error: null, blocked: { policy: 'updates.server' } });
  expect(existsSync(join(dir, 'announcements.json'))).toBe(false);
});

test('a failed cache write leaves the news and read marks available in memory', async () => {
  const harness = await core();
  const file = serveFile({ version: 1, items: [item('news')] });
  const service = new AnnouncementsService(harness.core, { url: file.url });
  cleanups.push(() => service.close());
  mkdirSync(join(harness.dataDir, `announcements.json.${process.pid}.partial`));
  await service.refresh();
  expect(service.markRead(['news']).items).toMatchObject([{ id: 'news', read: true }]);
});

test('a connection that closes before the lazy list is answered cannot start periodic fetches', async () => {
  const harness = await core();
  const file = serveFile({ version: 1, items: [item('news')] });
  const service = new AnnouncementsService(harness.core, { url: file.url });
  cleanups.push(() => service.close());
  const connection = new ServerConnection(harness.core);
  connection.close(1001, 'socket left while loading');
  service.list(connection);
  await Bun.sleep(100);
  expect(file.requests).toBe(0);
});

test('a connected app loses an expired cached announcement even when the policy blocks refreshes', async () => {
  const dir = dataDir();
  const policyFile = join(dir, 'policy.json');
  writeFileSync(policyFile, JSON.stringify({ updates: { app: 'off' } }));
  const harness = await core({ dataDir: dir, policyFile });
  const client = await harness.connect();
  const now = Date.now();
  const expired = Promise.withResolvers<AnnouncementsState>();
  client.on('announcements.changed', state => expired.resolve(state));
  writeFileSync(join(dir, 'announcements.json'), JSON.stringify({
    items: [item('expiring', { expires: new Date(now + 500).toISOString() })],
    read: [], fetchedAt: now, attemptedAt: now, error: null,
  }));
  expect((await client.call('announcements.list', {})).items.map(entry => entry.id)).toEqual(['expiring']);
  const state = await Promise.race([expired.promise, Bun.sleep(2000).then(() => null)]);
  expect(state).toMatchObject({ items: [], blocked: { policy: 'updates.app' } });
});
